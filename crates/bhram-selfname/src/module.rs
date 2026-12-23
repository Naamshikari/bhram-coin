//! Plugs the note into the ledger and the private pool, and lets a phone
//! check without internet that a note is armed.
//!
//! | Step | Transaction | Money |
//! |---|---|---|
//! | bond | [`BOND`], signed by its owner | from its inputs |
//! | arm | the pool's `FORWARD` to this module ([`Arming::from_pool`]) | from the pool, one transaction with both proofs |
//! | claim | [`CLAIM`], signed by the payee | into the pool, six hours later, without another transaction |
//! | refund | none | into the pool |
//! | leave | [`UNBOND`], later [`WITHDRAW`] | to the outputs |

use crate::error::{Error, Result};
use crate::hardware::{Evidence, Hardware, Locks, Subject};
use crate::hash::Digest;
use crate::note::{NoteRecord, Request, Tap};
use crate::records::{
    decode, held, note_key, stop_key, write, Issued, Records, RecordsMut, Stop,
};
use crate::rules::{self, Params};
use crate::second::Dispute;
use crate::state::{bond, stopped, Host, ProofCheck, RealProofs, Rules};
use crate::wallet::{Anchor, Arming};
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{Amount, CoreError, Decode, Encode, Hash32, OwnerCommit, Reader};
use bhram_core::{Payload, Tx};
use bhram_ledger::module::{Cx, Module, ModuleId, Quote, Store, View};
use bhram_ledger::Error as LedgerError;
use bhram_offline::ledger::KnownValidators;

/// Raise with every change of behaviour.
pub const VERSION: u16 = 3;
pub const BOND: u8 = 72;
pub const UNBOND: u8 = 73;
pub const WITHDRAW: u8 = 74;
pub const CLAIM: u8 = 75;
pub const DISPUTE: u8 = 76;
pub const KINDS: [u8; 5] = [BOND, UNBOND, WITHDRAW, CLAIM, DISPUTE];
/// What both verifiers of an arming proof cost, in milliseconds.
const VERIFY_UNITS: u32 = 25;

/// Transaction bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// Put up the fixed bond ([`rules::bond_amount`]) under the public id
    /// of a secret. `owner` signs; the device's hardware speaks for itself.
    Bond {
        id: Digest,
        owner: OwnerCommit,
        evidence: Evidence,
    },
    /// Ask for the bond back. The owner signs.
    Unbond { id: Digest },
    /// Take it, when its time has come. The owner signs and says where to.
    /// Under the emergency lock anybody may do this, unsigned: then the one
    /// output goes to the owner, less the smallest fee.
    Withdraw { id: Digest },
    /// The payee of `req` signs. It is paid in the pool, to the address
    /// named in `req`. Without inputs the fee, at most
    /// [`rules::MAX_CLAIM_FEE`], comes out of the note. Under the emergency
    /// lock anybody may send it, unsigned and free.
    Claim {
        note: Digest,
        req: Request,
        tap: Box<Tap>,
    },
    /// The two verifiers differ about the proof beside this transaction.
    /// Free and unsigned; from here on no note is armed.
    Dispute(Dispute),
}
impl Call {
    pub fn kind(&self) -> u8 {
        match self {
            Self::Bond { .. } => BOND,
            Self::Unbond { .. } => UNBOND,
            Self::Withdraw { .. } => WITHDRAW,
            Self::Claim { .. } => CLAIM,
            Self::Dispute(_) => DISPUTE,
        }
    }
    pub fn payload(&self) -> Payload {
        let mut body = Vec::new();
        match self {
            Self::Bond {
                id,
                owner,
                evidence,
            } => {
                body.extend_from_slice(id);
                owner.encode(&mut body);
                evidence.encode(&mut body);
            }
            Self::Dispute(d) => d.encode(&mut body),
            Self::Unbond { id } | Self::Withdraw { id } => body.extend_from_slice(id),
            Self::Claim {
                note,
                req,
                tap,
            } => {
                body.extend_from_slice(note);
                req.encode(&mut body);
                tap.encode(&mut body);
            }
        }
        Payload::Module {
            kind: self.kind(),
            body,
        }
    }
    pub fn parse(kind: u8, body: &[u8]) -> Result<Self> {
        let r = &mut Reader::new(body);
        let call = match kind {
            BOND => Self::Bond {
                id: r.array()?,
                owner: Decode::decode(r)?,
                evidence: Decode::decode(r)?,
            },
            UNBOND => Self::Unbond { id: r.array()? },
            WITHDRAW => Self::Withdraw { id: r.array()? },
            CLAIM => Self::Claim {
                note: r.array()?,
                req: Decode::decode(r)?,
                tap: Box::new(Decode::decode(r)?),
            },
            DISPUTE => Self::Dispute(Decode::decode(r)?),
            k => return Err(CoreError::UnknownTxKind(k).into()),
        };
        if r.remaining() != 0 {
            return Err(CoreError::TrailingBytes.into());
        }
        Ok(call)
    }
}

/// The module.
pub struct SelfName<P: ProofCheck = RealProofs> {
    pub rules: Rules<P>,
    locks: Box<dyn Locks>,
    settings: Vec<u8>,
}
impl Default for SelfName {
    /// No device family is switched on, so nobody can put up a bond.
    fn default() -> Self {
        Self::new(Hardware::default())
    }
}
impl SelfName {
    /// With the device families of the genesis file.
    pub fn new(hardware: Hardware) -> Self {
        let settings = if hardware == Hardware::default() {
            Vec::new()
        } else {
            hardware.to_bytes()
        };
        Self {
            rules: Rules::new(Params::V1, RealProofs),
            locks: Box::new(hardware),
            settings,
        }
    }
}
impl<P: ProofCheck> SelfName<P> {
    /// For tests, which have no hardware or no time for proofs.
    #[doc(hidden)]
    pub fn with(rules: Rules<P>, locks: Box<dyn Locks>) -> Self {
        Self {
            rules,
            locks,
            settings: Vec::new(),
        }
    }
}

/// Did the ledger refuse an arming because the verifiers disagree? A node
/// then reports it loudly and sends [`Dispute::about`] it.
pub fn is_disagreement(e: &LedgerError) -> bool {
    matches!(e, LedgerError::Module(why) if why == crate::error::DISAGREEMENT)
}

fn up(e: Error) -> LedgerError {
    match e {
        Error::Encoding(e) => LedgerError::Core(e),
        Error::Ledger(e) => e,
        // They depend on nothing but the transaction and the network.
        e @ (Error::BadProof | Error::BadOpening | Error::BadTapKey) => {
            LedgerError::Proof(e.to_string())
        }
        e => LedgerError::Module(e.to_string()),
    }
}
fn micro(n: u64) -> Result<Amount> {
    Ok(Amount::from_micro(n)?)
}

impl Records for Store {
    fn get(&self, key: &Hash32) -> Option<Vec<u8>> {
        Store::get(self, key).map(<[u8]>::to_vec)
    }
    fn next(&self, key: &Hash32) -> Option<(Hash32, Vec<u8>)> {
        self.from(key).next().map(|(k, v)| (*k, v.to_vec()))
    }
}
struct CxHost<'a, 'b>(&'a mut Cx<'b>);
impl Records for CxHost<'_, '_> {
    fn get(&self, key: &Hash32) -> Option<Vec<u8>> {
        Records::get(self.0.store(), key)
    }
    fn next(&self, key: &Hash32) -> Option<(Hash32, Vec<u8>)> {
        Records::next(self.0.store(), key)
    }
}
impl RecordsMut for CxHost<'_, '_> {
    fn put(&mut self, key: Hash32, value: Vec<u8>) -> Result<()> {
        self.0.store_mut().put(key, value).map_err(Error::Ledger)
    }
    fn delete(&mut self, key: &Hash32) {
        self.0.store_mut().delete(key);
    }
}
impl Host for CxHost<'_, '_> {
    fn genesis(&self) -> [u8; 32] {
        self.0.genesis_hash().0
    }
    fn signed_by(&self, who: &OwnerCommit) -> bool {
        self.0.signed_by(who)
    }
    fn locked_since(&self) -> Option<u64> {
        self.0.view().locked_since()
    }
    fn to_pool(&mut self, owner: &Digest, amount: u64, blinding: &[u8; 24]) -> Result<()> {
        let data = [owner.as_slice(), blinding].concat();
        self.0
            .send_to(ModuleId::PrivatePool, micro(amount)?, &data)
            .map_err(Error::Ledger)
    }
    fn burn(&mut self, amount: u64) -> Result<()> {
        self.0.burn(micro(amount)?).map_err(Error::Ledger)
    }
    fn to_insurance(&mut self, amount: u64) -> Result<()> {
        self.0.to_insurance(micro(amount)?).map_err(Error::Ledger)
    }
    fn insurance(&self) -> u64 {
        self.0.insurance()
    }
}

/// What a claim takes from the note for the transaction's fee.
fn claim_fee(tx: &Tx) -> Amount {
    if tx.inputs.is_empty() {
        tx.fee
    } else {
        Amount::ZERO
    }
}

impl<P: ProofCheck> SelfName<P> {
    fn price(&self, view: &View<'_>, tx: &Tx, call: &Call) -> Result<Quote> {
        let zero = Quote::default();
        Ok(match call {
            Call::Bond { .. } => Quote {
                deposit: micro(rules::bond_amount(&self.rules.params))?,
                verify_units: 5,
                ..zero
            },
            Call::Unbond { .. } => zero,
            Call::Dispute(_) => {
                if stopped(view.store())?.is_some() {
                    return Err(Error::Stopped);
                }
                Dispute::is_bare(tx)?;
                Quote {
                    evidence: true,
                    verify_units: VERIFY_UNITS,
                    ..zero
                }
            }
            Call::Withdraw { id } => Quote {
                release: micro(bond(view.store(), id)?.ok_or(Error::Unknown)?.amount)?,
                ..zero
            },
            Call::Claim { note, .. } => {
                // Junk is refused before any signature is checked.
                if !view.store().contains(&note_key(note)) {
                    return Err(Error::Unknown);
                }
                Quote {
                    release: claim_fee(tx),
                    evidence: view.locked_since().is_some(),
                    verify_units: 2,
                    ..zero
                }
            }
        })
    }
    fn run(&self, cx: &mut Cx<'_>, tx: &Tx, call: Call) -> Result<()> {
        let now = cx.time_ms();
        match call {
            Call::Bond {
                id,
                owner,
                evidence,
            } => {
                let about = Subject {
                    genesis: cx.genesis_hash(),
                    owner,
                    bond: id,
                    epoch: cx.epoch(),
                    now_ms: now,
                };
                self.locks.check(&about, &evidence)?;
                self.rules.deposit(&mut CxHost(cx), id, owner, now)
            }
            Call::Dispute(d) => {
                let stop = Stop {
                    version: VERSION,
                    height: cx.height(),
                    dispute: tx.hash(),
                    accepted: d.settle(tx, &self.rules.proofs)?,
                };
                write(&mut CxHost(cx), stop_key(), &stop)
            }
            Call::Unbond { id } => self.rules.unbond(&mut CxHost(cx), &id, now),
            Call::Withdraw { id } => {
                let (owner, _) = self.rules.withdraw(&mut CxHost(cx), &id, now)?;
                if cx.view().locked_since().is_none() {
                    return Ok(());
                }
                let home = matches!(tx.outputs.as_slice(),
                    [o] if o.owner == cx.heir(&owner) && o.lock.is_none());
                if home && tx.fee.micro() == MIN_FEE_MICRO {
                    Ok(())
                } else {
                    Err(Error::Rule(
                        "under the lock a bond goes to its owner, less the smallest fee",
                    ))
                }
            }
            Call::Claim {
                note,
                req,
                tap,
            } => {
                let fee = claim_fee(tx).micro();
                self.rules
                    .claim(&mut CxHost(cx), &note, &req, &tap, fee, now)
            }
        }
    }
    fn arm(&self, cx: &mut Cx<'_>, from: ModuleId, amount: Amount, data: &[u8]) -> Result<()> {
        if from != ModuleId::PrivatePool {
            return Err(Error::Rule("a note is armed with money of the private pool"));
        }
        let a = Arming::from_bytes(data)?;
        if a.record.value != amount.micro() {
            return Err(Error::Rule("not the note's value"));
        }
        let now = cx.time_ms();
        self.rules.arm(&mut CxHost(cx), &a, now).map(|_| ())
    }
}

impl<P: ProofCheck> Module for SelfName<P> {
    fn id(&self) -> ModuleId {
        ModuleId::SelfName
    }
    fn version(&self) -> u16 {
        VERSION
    }
    /// The device families; every node must have the same.
    fn params(&self) -> Vec<u8> {
        self.settings.clone()
    }
    fn kinds(&self) -> &[u8] {
        &KINDS
    }
    fn takes_proof(&self, kind: u8) -> bool {
        kind == DISPUTE
    }
    fn exits(&self) -> &[u8] {
        &[WITHDRAW, CLAIM]
    }
    fn survives_lock(&self, kind: u8) -> bool {
        kind == WITHDRAW || kind == CLAIM
    }
    fn quote(
        &self,
        view: &View<'_>,
        tx: &Tx,
        kind: u8,
        body: &[u8],
    ) -> bhram_ledger::Result<Quote> {
        Call::parse(kind, body)
            .and_then(|c| self.price(view, tx, &c))
            .map_err(up)
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> bhram_ledger::Result<()> {
        Call::parse(kind, body)
            .and_then(|c| self.run(cx, tx, c))
            .map_err(up)
    }
    /// Arms a note: `data` is an [`Arming`].
    fn receive(
        &self,
        cx: &mut Cx<'_>,
        from: ModuleId,
        amount: Amount,
        data: &[u8],
    ) -> bhram_ledger::Result<()> {
        self.arm(cx, from, amount, data).map_err(up)
    }
    fn on_block(&self, cx: &mut Cx<'_>) -> bhram_ledger::Result<()> {
        let now = cx.time_ms();
        self.rules.tick(&mut CxHost(cx), now).map_err(up)
    }
    fn held(&self, store: &Store) -> bhram_ledger::Result<u128> {
        held(store.iter().map(|(_, v)| v)).map_err(up)
    }
}

/// The certificate is a [`bhram_offline::ledger::Certificate`] about the
/// record at [`note_key`].
impl Anchor for KnownValidators {
    fn issued_ms(&self, record: &NoteRecord, certificate: &[u8]) -> Result<u64> {
        let key = note_key(&record.id());
        let value = KnownValidators::record(self, certificate, ModuleId::SelfName, &key)
            .map_err(|_| Error::Rule("no proof that this note is armed"))?;
        let issued: Issued = decode(&value)?;
        if issued.record != *record {
            return Err(Error::Rule("no proof that this note is armed"));
        }
        Ok(issued.issued_ms)
    }
}
