//! Plugs [`Islands`] into bhram-ledger, and lets a phone check without
//! internet that a lock and its keepers are final.

use crate::error::{ensure, Error, Result};
use crate::module::{
    held, lock_key, roster_key, Call, Host, Islands, Read, CLAIM, COLLECT, KINDS, LEAVE, VERSION,
};
use crate::types::{Lock, Roster, MAX_PROOF_BYTES};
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

struct ViewHost<'a>(&'a Store);
impl Read for ViewHost<'_> {
    fn get(&self, k: &Hash32) -> Option<Vec<u8>> {
        self.0.get(k).map(<[u8]>::to_vec)
    }
}
struct CxHost<'a, 'b>(&'a mut Cx<'b>);
impl Read for CxHost<'_, '_> {
    fn get(&self, k: &Hash32) -> Option<Vec<u8>> {
        self.0.store().get(k).map(<[u8]>::to_vec)
    }
}
impl Host for CxHost<'_, '_> {
    fn time_ms(&self) -> u64 {
        self.0.time_ms()
    }
    fn genesis(&self) -> GenesisHash {
        self.0.genesis_hash()
    }
    fn signed_by(&self, who: &OwnerCommit) -> bool {
        self.0.signed_by(who)
    }
    fn first_from(&self, k: &Hash32) -> Option<(Hash32, Vec<u8>)> {
        let (k, v) = self.0.store().from(k).next()?;
        Some((*k, v.to_vec()))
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
    fn locked(&self) -> bool {
        self.0.view().locked_since().is_some()
    }
}

/// A payee without any other money lets the note itself pay: no inputs,
/// no outputs, his own signature.
fn fee_from_note(tx: &Tx) -> Amount {
    if tx.inputs.is_empty() {
        tx.fee
    } else {
        Amount::ZERO
    }
}

impl Module for Islands {
    fn id(&self) -> ModuleId {
        ModuleId::Island
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn params(&self) -> Vec<u8> {
        self.p.to_bytes()
    }
    fn kinds(&self) -> &[u8] {
        &KINDS
    }
    fn exits(&self) -> &[u8] {
        &[LEAVE, COLLECT, CLAIM]
    }
    /// A claim under the lock rests on the secret under the note's seal, a
    /// hash, and not on signatures.
    fn survives_lock(&self, kind: u8) -> bool {
        kind == CLAIM
    }
    fn quote(&self, v: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> bhram_ledger::Result<Quote> {
        let call = Call::parse(kind, body).map_err(up)?;
        let fee = fee_from_note(tx);
        let (deposit, release) =
            Islands::quote(self, &ViewHost(v.store()), &call, fee).map_err(up)?;
        if !release.is_zero() && !tx.outputs.is_empty() {
            return Err(LedgerError::Module("this form has no outputs".into()));
        }
        Ok(Quote {
            verify_units: call.work(),
            deposit,
            release,
            // Under the lock nobody can pay a fee, and he is paid later.
            evidence: match call {
                Call::CopyProof(_) | Call::KeeperProof(_) => true,
                Call::Claim { .. } => v.locked_since().is_some(),
                _ => false,
            },
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> bhram_ledger::Result<()> {
        let call = Call::parse(kind, body).map_err(up)?;
        Islands::apply(self, &mut CxHost(cx), &call, fee_from_note(tx)).map_err(up)
    }
    fn on_block(&self, cx: &mut Cx<'_>) -> bhram_ledger::Result<()> {
        Islands::on_block(self, &mut CxHost(cx)).map_err(up)
    }
    fn held(&self, store: &Store) -> bhram_ledger::Result<u128> {
        held(store.iter()).map_err(up)
    }
}

/// What a payer carries to people who do not know his note yet: a final
/// block header and the places of lock and roster in the state it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockProof {
    pub header: BlockHeader,
    pub commit: Commit,
    pub lock: ModuleProof,
    pub roster: ModuleProof,
}
impl Encode for LockProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.header.encode(o);
        self.commit.encode(o);
        self.lock.encode(o);
        self.roster.encode(o);
    }
}
impl Decode for LockProof {
    const MAX_BYTES: usize = MAX_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            header: Decode::decode(r)?,
            commit: Decode::decode(r)?,
            lock: Decode::decode(r)?,
            roster: Decode::decode(r)?,
        })
    }
}
impl LockProof {
    /// `known` are the witness sets this phone learned while online.
    pub fn check(&self, genesis: &GenesisHash, known: &[ValidatorSet]) -> Result<(Lock, Roster)> {
        ensure(
            self.header.genesis == *genesis
                && self.commit.block == self.header.hash()
                && self.commit.height == self.header.height,
            "the proof does not fit together",
        )?;
        let lock = Lock::from_bytes(&self.lock.value)?;
        let roster = Roster::from_bytes(&self.roster.value)?;
        ensure(
            self.lock.module == ModuleId::Island
                && self.roster.module == ModuleId::Island
                && self.lock.key == lock_key(&lock.id)
                && self.roster.key == roster_key(&lock.island, lock.roster)
                && roster.version == lock.roster
                && roster.island == lock.island,
            "the proof is about something else",
        )?;
        self.lock.verify(&self.header.state_root).map_err(down)?;
        self.roster.verify(&self.header.state_root).map_err(down)?;
        ensure(
            known
                .iter()
                .any(|s| s.verify_commit(genesis, &self.commit).is_ok()),
            "not signed by the witnesses this phone knows",
        )?;
        Ok((lock, roster))
    }
}
