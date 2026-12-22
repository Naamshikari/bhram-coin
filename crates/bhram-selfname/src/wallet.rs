//! Both sides of a tap, with the storage rules of docs/SELFNAME.md
//! section 6.
//!
//! * The payer writes the challenge's inputs to its journal, durably,
//!   before any byte of an opening exists, and never opens a note for a
//!   second challenge.
//! * The `x` values live in a [`Vault`] bound to the device; a backup or
//!   a restore from the words never has them.
//! * The payee journals its nonce per note before sending it.

use crate::circuit::{Shape, Statement};
use crate::error::{Error, Result};
use crate::hash::Digest;
use crate::note::{challenge, Armed, NoteRecord, Opening, Request};
use crate::proof::{self, Proof};
use crate::rules::{self, Params};
use crate::trace::Witness;
use bhram_core::encoding::{Decode, Encode};
use bhram_core::OwnerCommit;
use std::collections::BTreeMap;

/// Storage where a successful `put` survives a crash.
pub trait Durable {
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<()>;
    fn get(&self, key: &[u8]) -> Option<Vec<u8>>;
}
#[derive(Default, Clone)]
pub struct MemStore(pub BTreeMap<Vec<u8>, Vec<u8>>);
impl Durable for MemStore {
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<()> {
        self.0.insert(key.to_vec(), value.to_vec());
        Ok(())
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get(key).cloned()
    }
}

/// Armed notes of this device. On a phone: encrypted under a key that
/// cannot leave it, and excluded from backups.
#[derive(Default, Clone)]
pub struct Vault(pub BTreeMap<Digest, (NoteRecord, Armed)>);

fn key(prefix: u8, id: &Digest) -> Vec<u8> {
    let mut k = vec![prefix];
    k.extend_from_slice(id);
    k
}

pub struct Payer<D: Durable> {
    pub s: Digest,
    pub journal: D,
    pub vault: Vault,
}

/// What the payer submits online to arm a note.
pub struct Arming {
    pub record: NoteRecord,
    pub bond_root: Digest,
    pub proof: Proof,
}

impl<D: Durable> Payer<D> {
    /// Build the note and its proof. `x0` must be fresh random values.
    #[allow(clippy::too_many_arguments)]
    pub fn arm(
        &mut self,
        genesis: &[u8; 32],
        tier: rules::Tier,
        value: u64,
        window: u32,
        slot: u32,
        bond: (u64, Vec<Digest>),
        refund: Digest,
        x0: Vec<Digest>,
        entropy: &[u8; 32],
    ) -> Result<Arming> {
        let record = self.prepare(tier, value, window, slot, refund, x0.clone())?;
        let w = Witness {
            s: self.s,
            x0,
            slot,
            window,
            path: bond.1,
            position: bond.0,
        };
        let (st, proof) = proof::prove(Shape::V1, &w, record.context(genesis), entropy)?;
        if st.r != record.r || st.tag != record.tag {
            return Err(Error::Prover);
        }
        Ok(Arming {
            record,
            bond_root: st.bond_root,
            proof,
        })
    }
    /// The note without its proof (used by the simulator, which tests
    /// storage, not proofs).
    pub fn prepare(
        &mut self,
        tier: rules::Tier,
        value: u64,
        window: u32,
        slot: u32,
        refund: Digest,
        x0: Vec<Digest>,
    ) -> Result<NoteRecord> {
        let armed = Armed::new(&self.s, x0)?;
        let record = NoteRecord {
            r: armed.r,
            value,
            tier,
            window,
            tag: crate::hash::tag(&self.s, window, slot),
            refund,
        };
        self.vault.0.insert(record.id(), (record.clone(), armed));
        Ok(record)
    }

    /// Answer a payee. Journals first; a note already journaled for
    /// other payee data is refused, the same data gets the same opening.
    pub fn pay(&mut self, note: &Digest, req: &Request) -> Result<(NoteRecord, Opening)> {
        let (record, armed) = self.vault.0.get(note).ok_or(Error::Unknown)?;
        let k = key(b'j', note);
        let mine = req.to_bytes();
        match self.journal.get(&k) {
            Some(old) if old != mine => return Err(Error::Reserved),
            Some(_) => {}
            None => self.journal.put(&k, &mine).map_err(|_| Error::Storage)?,
        }
        let c = challenge(record, req);
        Ok((record.clone(), armed.open(c)))
    }
    /// The payee this note is reserved for, if any.
    pub fn reserved_for(&self, note: &Digest) -> Option<Request> {
        self.journal
            .get(&key(b'j', note))
            .and_then(|b| Request::from_bytes(&b).ok())
    }
}

/// Shows an offline payee that a note record is final on chain. The real
/// one is a block certificate as in bhram-offline (`ledger::Certificate`);
/// it is not wired here.
pub trait Anchor {
    fn check(&self, record: &NoteRecord, certificate: &[u8]) -> Result<()>;
}

pub struct Payee<D: Durable> {
    pub key: OwnerCommit,
    pub store: D,
    pub synced_ms: u64,
    /// Bond secrets of flagged wallets, as carried phone to phone.
    pub flags: Vec<Digest>,
    pub params: Params,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub record: NoteRecord,
    pub request: Request,
    pub opening: Opening,
}

impl<D: Durable> Payee<D> {
    /// The request for this note; after a crash the same one again.
    pub fn request(&mut self, record: &NoteRecord, now_ms: u64, nonce: [u8; 32]) -> Result<Request> {
        let id = record.id();
        if self.store.get(&key(b'a', &id)).is_some() {
            return Err(Error::Rule("this note was accepted here already"));
        }
        if let Some(b) = self.store.get(&key(b'n', &id)) {
            return Request::from_bytes(&b).map_err(Error::from);
        }
        let req = Request {
            payee: self.key,
            nonce,
            time_ms: now_ms,
        };
        self.store
            .put(&key(b'n', &id), &req.to_bytes())
            .map_err(|_| Error::Storage)?;
        Ok(req)
    }

    pub fn accept(
        &mut self,
        record: &NoteRecord,
        certificate: &[u8],
        opening: &Opening,
        anchor: &dyn Anchor,
        now_ms: u64,
    ) -> Result<Accepted> {
        let p = &self.params;
        if now_ms.saturating_sub(self.synced_ms) > p.fresh_ms {
            return Err(Error::Rule("go online first: last sync is too old"));
        }
        if !rules::denominations(record.tier).contains(&record.value)
            || record.value > rules::value_limit(p, record.tier, record.window, now_ms)
        {
            return Err(Error::Rule("note too old or too large"));
        }
        let id = record.id();
        if self.store.get(&key(b'a', &id)).is_some() {
            return Err(Error::Rule("this note was accepted here already"));
        }
        let req = self
            .store
            .get(&key(b'n', &id))
            .ok_or(Error::Rule("no request was made for this note"))
            .and_then(|b| Request::from_bytes(&b).map_err(Error::from))?;
        anchor.check(record, certificate)?;
        let c = challenge(record, &req);
        if opening.root(c) != Some(record.r) {
            return Err(Error::BadOpening);
        }
        if self.flags.iter().any(|s| opening.made_with(c, s)) {
            return Err(Error::Flagged);
        }
        self.store
            .put(&key(b'a', &id), &opening.to_bytes())
            .map_err(|_| Error::Storage)?;
        Ok(Accepted {
            record: record.clone(),
            request: req,
            opening: opening.clone(),
        })
    }
}

/// For the measurements: the statement the ledger checks.
pub fn statement(arming: &Arming, genesis: &[u8; 32]) -> Statement {
    Statement {
        r: arming.record.r,
        bond_root: arming.bond_root,
        tag: arming.record.tag,
        window: arming.record.window,
        context: arming.record.context(genesis),
    }
}
