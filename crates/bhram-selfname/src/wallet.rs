//! Both sides of a tap, with the storage rules of docs/SELFNAME.md
//! section 6.
//!
//! * The payer writes the payee's request to its journal, durably, before
//!   any byte of an opening exists, and never opens a note for a second
//!   request.
//! * The journal's running hash is also kept in a [`Guard`], a small
//!   store in hardware that an older copy of the disk does not bring back.
//!   If the two disagree, no armed note is ever opened again.
//! * `x` and the tap key live in a [`Vault`] bound to the device; a backup
//!   or a restore from the words never has them.
//! * The payee journals its request per note before sending it.

use crate::circuit::{Shape, Statement};
use crate::error::{Error, Result};
use crate::hash::Digest;
use crate::note::{Armed, NoteRecord, Request, Tap};
use crate::proof::{self, Proof};
use crate::rules::{self, Params};
use crate::trace::Witness;
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::keys::{KeyPair, KeyRole};
use bhram_core::{CoreError, OwnerCommit};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Storage where a successful `put` survives a crash, whole or not at all.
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

/// 32 bytes in hardware that restoring the device's storage does not
/// restore: a TPM 2.0 NV index, or whatever the phone offers. A device
/// without one must not use this note. All zero when new.
pub trait Guard {
    fn head(&self) -> Digest;
    fn set_head(&mut self, head: Digest) -> Result<()>;
}

#[derive(Clone)]
pub struct ArmedNote {
    pub record: NoteRecord,
    armed: Armed,
    /// Made at arming: a new pair takes a tenth of a second or more.
    tap_key: Arc<KeyPair>,
}
/// Armed notes of this device: encrypted under its hardware key, and
/// excluded from backups.
#[derive(Default, Clone)]
pub struct Vault(pub BTreeMap<Digest, ArmedNote>);

fn key(prefix: u8, id: &Digest) -> Vec<u8> {
    let mut k = vec![prefix];
    k.extend_from_slice(id);
    k
}

/// Last journal step: where the running hash stood, and what was added.
struct Step {
    prev: Digest,
    /// `None`: a fresh start from `prev`.
    entry: Option<(Digest, Request)>,
}
impl Step {
    fn head(&self) -> Digest {
        match &self.entry {
            None => self.prev,
            Some((id, req)) => tagged_hash("selfname journal", &[&self.prev, id, &req.to_bytes()]),
        }
    }
}
impl Encode for Step {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.prev);
        match &self.entry {
            None => o.push(0),
            Some((id, req)) => {
                o.push(1);
                o.extend_from_slice(id);
                req.encode(o);
            }
        }
    }
}
impl Decode for Step {
    const MAX_BYTES: usize = 32 + 1 + 32 + Request::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            prev: r.array()?,
            entry: if r.bool()? {
                Some((r.array()?, Decode::decode(r)?))
            } else {
                None
            },
        })
    }
}
const STEP: &[u8] = b"step";

/// Everything random about a new note, fresh from the operating system.
pub struct Fresh {
    pub x0: Vec<Digest>,
    /// A key pair for this note alone, of the wallet kind.
    pub tap_key: Arc<KeyPair>,
    /// Owner part of a pool address used for nothing else.
    pub refund_owner: Digest,
}

pub struct Payer<D: Durable, G: Guard> {
    pub s: Digest,
    pub journal: D,
    pub guard: G,
    pub vault: Vault,
}

/// What the payer submits online to arm a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arming {
    pub record: NoteRecord,
    pub bond_root: Digest,
    pub proof: Proof,
}
impl Encode for Arming {
    fn encode(&self, o: &mut Vec<u8>) {
        self.record.encode(o);
        o.extend_from_slice(&self.bond_root);
        bhram_core::encoding::put_bytes(o, &self.proof.0);
    }
}
impl Decode for Arming {
    const MAX_BYTES: usize = NoteRecord::MAX_BYTES + 32 + 4 + proof::MAX_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            record: Decode::decode(r)?,
            bond_root: r.array()?,
            proof: Proof(r.bytes(proof::MAX_PROOF_BYTES, "proof")?),
        })
    }
}
impl Arming {
    /// What the ledger checks the proof against.
    pub fn statement(&self, genesis: &[u8; 32]) -> Statement {
        Statement {
            r: self.record.r,
            bond_root: self.bond_root,
            tag: self.record.tag,
            epoch: self.record.epoch,
            context: self.record.context(genesis),
        }
    }
}

impl<D: Durable, G: Guard> Payer<D, G> {
    /// Build the note and its proof. `bond` is the bond's place in the
    /// tree and its path; `entropy` 32 more fresh bytes.
    pub fn arm(
        &mut self,
        genesis: &[u8; 32],
        value: u64,
        (epoch, slot): (u32, u32),
        bond: (u64, Vec<Digest>),
        fresh: Fresh,
        entropy: &[u8; 32],
    ) -> Result<Arming> {
        let x0 = fresh.x0.clone();
        let record = self.prepare(value, (epoch, slot), fresh)?;
        let w = Witness {
            s: self.s,
            x0,
            slot,
            epoch,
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
    /// The note without its proof: the first half of [`Self::arm`], and
    /// all that tests of storage need.
    pub fn prepare(&mut self, value: u64, (epoch, slot): (u32, u32), fresh: Fresh) -> Result<NoteRecord> {
        if fresh.tap_key.role() != KeyRole::Wallet {
            return Err(Error::Rule("not a wallet key"));
        }
        let armed = Armed::new(&self.s, fresh.x0)?;
        let record = NoteRecord {
            r: armed.r,
            value,
            epoch,
            tag: crate::hash::tag(&self.s, epoch, slot),
            tap_key: fresh.tap_key.commit(),
            refund_owner: fresh.refund_owner,
        };
        self.vault.0.insert(
            record.id(),
            ArmedNote {
                record: record.clone(),
                armed,
                tap_key: fresh.tap_key,
            },
        );
        Ok(record)
    }

    /// Bring journal and hardware to the same step, or find out that this
    /// storage is an old copy.
    fn settle_journal(&mut self) -> Result<Digest> {
        let hard = self.guard.head();
        let step = match self.journal.get(STEP) {
            Some(b) => Step::from_bytes(&b).map_err(|_| Error::Storage)?,
            None => Step {
                prev: [0; 32],
                entry: None,
            },
        };
        let head = step.head();
        if head == hard {
            return Ok(hard);
        }
        match &step.entry {
            // Written down but interrupted before the hardware knew:
            // nothing was opened, and this request keeps the note.
            Some((id, req)) if step.prev == hard => {
                self.journal.put(&key(b'j', id), &req.to_bytes())?;
                self.guard.set_head(head)?;
                Ok(head)
            }
            _ => Err(Error::RolledBack),
        }
    }

    /// Answer a payee. A note already written down for another request is
    /// refused; the same request gets the same opening again.
    pub fn pay(&mut self, note: &Digest, req: &Request) -> Result<Tap> {
        let prev = self.settle_journal()?;
        let held = self.vault.0.get(note).ok_or(Error::Unknown)?;
        let k = key(b'j', note);
        match self.journal.get(&k) {
            Some(old) if old != req.to_bytes() => return Err(Error::Reserved),
            Some(_) => {}
            None => {
                let step = Step {
                    prev,
                    entry: Some((*note, req.clone())),
                };
                self.journal.put(STEP, &step.to_bytes())?;
                self.journal.put(&k, &req.to_bytes())?;
                self.guard.set_head(step.head())?;
            }
        }
        Tap::make(&held.record, &held.armed, &held.tap_key, req)
    }
    /// After [`Error::RolledBack`]: give up every armed note (their value
    /// comes back after the claim deadline) and start a new journal.
    pub fn abandon_armed(&mut self) -> Result<()> {
        self.vault.0.clear();
        let step = Step {
            prev: self.guard.head(),
            entry: None,
        };
        self.journal.put(STEP, &step.to_bytes())
    }
}

/// Shows an offline payee that a note record is final on chain, and since
/// when. The real one is a block certificate as in bhram-offline
/// (`ledger::Certificate`); it is not wired here. Without this check a
/// payer could hand out notes that were never armed.
pub trait Anchor {
    fn issued_ms(&self, record: &NoteRecord, certificate: &[u8]) -> Result<u64>;
}

pub struct Payee<D: Durable> {
    pub key: OwnerCommit,
    pub store: D,
    pub synced_ms: u64,
    /// Bond secrets of flagged wallets, as carried phone to phone.
    pub flags: Vec<Digest>,
    pub params: Params,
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
        self.store.put(&key(b'n', &id), &req.to_bytes())?;
        Ok(req)
    }

    /// Check a payment against the request this phone made. On success it
    /// is stored and the request is returned for the claim.
    pub fn accept(
        &mut self,
        record: &NoteRecord,
        certificate: &[u8],
        tap: &Tap,
        anchor: &dyn Anchor,
        now_ms: u64,
    ) -> Result<Request> {
        let p = &self.params;
        if now_ms.saturating_sub(self.synced_ms) > p.fresh_ms {
            return Err(Error::Rule("go online first: last sync is too old"));
        }
        let issued = anchor.issued_ms(record, certificate)?;
        if !rules::DENOMINATIONS.contains(&record.value)
            || record.value > rules::value_limit(p, issued, now_ms)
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
        let c = tap.check(record, &req)?;
        if self.flags.iter().any(|s| tap.opening.made_with(c, s)) {
            return Err(Error::Flagged);
        }
        self.store.put(&key(b'a', &id), &tap.to_bytes())?;
        Ok(req)
    }
}
