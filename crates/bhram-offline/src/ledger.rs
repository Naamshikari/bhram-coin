//! Plugs [`Offline`] into bhram-ledger, and lets a phone check without
//! internet that a bond lock is final.

use crate::error::{ensure, Error, Result};
use crate::module::{held, lot_key, Call, Host, Offline, KINDS, REDEEM, VERSION, WITHDRAW};
use crate::types::{Anchor, Fate, Promise, ProvenLot};
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{
    Amount, BlockHeader, Commit, CoreError, Decode, Encode, GenesisHash, Hash32, OwnerCommit,
    Reader, Tx,
};
use bhram_ledger::module::{Cx, Module, ModuleId, Quote, Store, View};
use bhram_ledger::{Error as LedgerError, ModuleProof, ValidatorSet};

fn up(e: Error) -> LedgerError {
    match e {
        Error::Core(e) => LedgerError::Core(e),
        e => LedgerError::Module(e.to_string()),
    }
}
fn down(e: LedgerError) -> Error {
    match e {
        LedgerError::Core(e) => Error::Core(e),
        e => Error::Host(e.to_string()),
    }
}

struct CxHost<'a, 'b>(&'a mut Cx<'b>);
impl Host for CxHost<'_, '_> {
    fn height(&self) -> u64 {
        self.0.height()
    }
    fn time_ms(&self) -> u64 {
        self.0.time_ms()
    }
    fn epoch(&self) -> u64 {
        self.0.epoch()
    }
    fn genesis(&self) -> GenesisHash {
        self.0.genesis_hash()
    }
    fn signed_by(&self, who: &OwnerCommit) -> bool {
        // This very key. The ledger's own `signed_by` would accept an
        // heir too, and the rules ask about heirs where they mean it.
        self.0.signers().contains(who)
    }
    fn get(&self, k: &Hash32) -> Option<Vec<u8>> {
        self.0.store().get(k).map(<[u8]>::to_vec)
    }
    fn put(&mut self, k: Hash32, v: Vec<u8>) -> Result<()> {
        self.0.store_mut().put(k, v).map_err(down)
    }
    fn delete(&mut self, k: &Hash32) {
        self.0.store_mut().delete(k);
    }
    fn pay(&mut self, to: OwnerCommit, a: Amount) -> Result<()> {
        self.0.pay(to, a).map(|_| ()).map_err(down)
    }
    fn burn(&mut self, a: Amount) -> Result<()> {
        self.0.burn(a).map_err(down)
    }
    fn to_insurance(&mut self, a: Amount) -> Result<()> {
        self.0.to_insurance(a).map_err(down)
    }
    fn insurance(&self) -> u64 {
        self.0.insurance()
    }
    fn heir(&self, who: &OwnerCommit) -> OwnerCommit {
        self.0.heir(who)
    }
    fn locked(&self) -> bool {
        self.0.view().locked_since().is_some()
    }
    /// The blocks of this branch know no payments by votes. On the base of
    /// `votenode`: `Records::fate` of bhram-vote, and its `None` is
    /// [`Fate::Early`] if the last epoch is not over yet, else
    /// [`Fate::Gone`]. tests/instead.rs has these lines.
    fn fate(&self, _: &Promise) -> Option<Fate> {
        None
    }
}

impl Module for Offline {
    fn id(&self) -> ModuleId {
        ModuleId::Offline
    }
    fn version(&self) -> u16 {
        VERSION
    }
    /// The chip settings; every node must have the same.
    fn params(&self) -> Vec<u8> {
        self.settings.clone()
    }
    fn kinds(&self) -> &[u8] {
        &KINDS
    }
    /// A note is shown under the lock on the strength of its ladder, a
    /// secret under a hash; who breaks signatures does not have it.
    fn survives_lock(&self, kind: u8) -> bool {
        kind == WITHDRAW || kind == REDEEM
    }
    fn quote(&self, v: &View<'_>, _: &Tx, kind: u8, body: &[u8]) -> bhram_ledger::Result<Quote> {
        let call = Call::parse(kind, body).map_err(up)?;
        // Junk about unknown notes is refused before any work.
        let note = match &call {
            Call::Redeem { note, .. } => Some(*note),
            _ => None,
        };
        if note.is_some_and(|n| !v.store().contains(&lot_key(&n))) {
            return Err(LedgerError::UnknownRecord);
        }
        let (deposit, release, verify_units) = call.quote();
        Ok(Quote {
            verify_units,
            deposit,
            release,
            // Under the lock nobody can pay a fee out of plain notes.
            evidence: match call {
                Call::CopyProof { .. } => true,
                Call::Redeem { .. } => v.locked_since().is_some(),
                _ => false,
            },
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> bhram_ledger::Result<()> {
        let call = Call::parse(kind, body).map_err(up)?;
        if let (Call::Withdraw { owner, .. }, Some(_)) = (&call, cx.view().locked_since()) {
            let home = matches!(tx.outputs.as_slice(),
                [o] if o.owner == cx.heir(owner) && o.lock.is_none());
            ensure(
                home && tx.fee.micro() == MIN_FEE_MICRO,
                "under the lock a deposit goes to its owner, less the smallest fee",
            )
            .map_err(up)?;
        }
        Offline::apply(self, &mut CxHost(cx), &call).map_err(up)
    }
    fn on_block(&self, cx: &mut Cx<'_>) -> bhram_ledger::Result<()> {
        Offline::on_block(self, &mut CxHost(cx)).map_err(up)
    }
    fn held(&self, store: &Store) -> bhram_ledger::Result<u128> {
        held(store.iter().map(|(_, v)| v)).map_err(up)
    }
}

/// What travels as [`ProvenLot::proof`]: a final block header and the
/// place of the lot in the state it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    pub header: BlockHeader,
    pub commit: Commit,
    pub record: ModuleProof,
}
impl Encode for Certificate {
    fn encode(&self, o: &mut Vec<u8>) {
        self.header.encode(o);
        self.commit.encode(o);
        self.record.encode(o);
    }
}
impl Decode for Certificate {
    const MAX_BYTES: usize = crate::params::MAX_LOT_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            header: Decode::decode(r)?,
            commit: Decode::decode(r)?,
            record: Decode::decode(r)?,
        })
    }
}

/// Shows an offline phone the next validator set: the old set signed the
/// header that names it. The giver sends it when the set changed since
/// the receiver's last sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handover {
    pub header: BlockHeader,
    pub commit: Commit,
    pub next: ValidatorSet,
}
impl Encode for Handover {
    fn encode(&self, o: &mut Vec<u8>) {
        self.header.encode(o);
        self.commit.encode(o);
        self.next.encode(o);
    }
}
impl Decode for Handover {
    const MAX_BYTES: usize = 2 * crate::params::MAX_LOT_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            header: Decode::decode(r)?,
            commit: Decode::decode(r)?,
            next: Decode::decode(r)?,
        })
    }
}

/// Most validator sets a phone keeps. A new one can come every day, and a
/// note is claimed up to 78 hours after its proof was made; with four sets
/// the one that signed it could be forgotten by then.
pub const MAX_SETS: usize = 8;

/// Checks certificates against the validator sets the phone learned at
/// its last sync, and those handed over since.
pub struct KnownValidators {
    pub genesis: GenesisHash,
    pub sets: Vec<ValidatorSet>,
}
impl KnownValidators {
    /// Take the next set from another phone.
    pub fn learn(&mut self, h: &Handover) -> Result<()> {
        ensure(
            h.header.next_validators == h.next.hash(),
            "the header names another validator set",
        )?;
        self.check_final(&h.header, &h.commit)?;
        if !self.sets.contains(&h.next) {
            if self.sets.len() >= MAX_SETS {
                self.sets.remove(0);
            }
            self.sets.push(h.next.clone());
        }
        Ok(())
    }
    fn check_final(&self, header: &BlockHeader, commit: &Commit) -> Result<()> {
        ensure(
            header.genesis == self.genesis
                && commit.block == header.hash()
                && commit.height == header.height,
            "the certificate does not fit together",
        )?;
        ensure(
            self.sets
                .iter()
                .any(|s| s.verify_commit(&self.genesis, commit).is_ok()),
            "not signed by the validators this phone knows",
        )
    }
}
impl KnownValidators {
    /// A record of a module, as a final block has it: the value under
    /// `key`. `certificate` is a [`Certificate`].
    pub fn record(&self, certificate: &[u8], module: ModuleId, key: &Hash32) -> Result<Vec<u8>> {
        let c = Certificate::from_bytes(certificate)?;
        ensure(
            c.record.module == module && c.record.key == *key,
            "the certificate is about something else",
        )?;
        c.record.verify(&c.header.state_root).map_err(down)?;
        self.check_final(&c.header, &c.commit)?;
        Ok(c.record.value)
    }
}
impl Anchor for KnownValidators {
    fn check(&self, p: &ProvenLot) -> Result<()> {
        let value = self.record(&p.proof, ModuleId::Offline, &lot_key(&p.lot.id))?;
        ensure(
            value == p.lot.to_bytes(),
            "the certificate is about another bond",
        )
    }
}
