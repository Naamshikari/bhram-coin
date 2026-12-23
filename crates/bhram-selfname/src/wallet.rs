//! Both sides of a tap, with the storage rules of docs/SELFNAME.md
//! section 6.
//!
//! * The payer writes the payee's request to its journal, durably, before
//!   any byte of an opening exists, and never opens a note for a second
//!   request.
//! * Hardware that an older copy of the disk does not bring back makes
//!   that request the only one ([`Lock`]). Either it holds the journal's
//!   running hash ([`Guard`]; if the two disagree, no armed note is ever
//!   opened again), or it counts its own uses ([`Counted`], the same
//!   rule), or it has a key per note that works once ([`OneUse`]).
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
use bhram_core::{Amount, CoreError, OwnerCommit};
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
    /// Replace `from` by `to` in one step, or refuse if the head is not
    /// `from`: two copies of the app on one machine cannot both go on.
    fn advance(&mut self, from: &Digest, to: Digest) -> Result<()>;
}

/// Makes one request the only one a note can ever be opened for, whatever
/// happens to the disk.
pub trait Lock<D: Durable> {
    /// A note is being made on this disk.
    fn mint(&mut self, journal: &mut D, note: &Digest) -> Result<()>;
    /// `Ok` only if `req` is on file for `note` and no other request ever
    /// got or will get `Ok`, from this copy of the disk or another.
    fn fix(&mut self, journal: &mut D, note: &Digest, req: &Request) -> Result<()>;
    /// The note was never armed, or is given up.
    fn forget(&mut self, note: &Digest) -> Result<()>;
    /// Every armed note was given up; make the journal usable again, for
    /// notes made from now on only.
    fn renew(&mut self, journal: &mut D) -> Result<()>;
}

impl<D: Durable, G: Guard> Lock<D> for G {
    fn mint(&mut self, journal: &mut D, note: &Digest) -> Result<()> {
        born(journal, note)
    }
    fn fix(&mut self, journal: &mut D, note: &Digest, req: &Request) -> Result<()> {
        let prev = settle_journal(self, journal)?;
        of_this_journal(journal, note)?;
        let k = key(b'j', note);
        match journal.get(&k) {
            Some(old) if old != req.to_bytes() => Err(Error::Reserved),
            Some(_) => Ok(()),
            None => {
                let step = Step {
                    prev,
                    entry: Some((*note, req.clone())),
                };
                journal.put(STEP, &step.to_bytes())?;
                journal.put(&k, &req.to_bytes())?;
                self.advance(&prev, step.head())
            }
        }
    }
    fn forget(&mut self, _: &Digest) -> Result<()> {
        Ok(())
    }
    fn renew(&mut self, journal: &mut D) -> Result<()> {
        // A new head for the new journal, so that its name is new too.
        let old = self.head();
        let head = tagged_hash("selfname new journal", &[&old]);
        self.advance(&old, head)?;
        journal.put(LINE, &head)?;
        let step = Step {
            prev: head,
            entry: None,
        };
        journal.put(STEP, &step.to_bytes())
    }
}

/// Name of the journal, new with every fresh start. A journal that started
/// again does not know what the lost one or a parallel one opened, so it
/// answers only for notes made under its own name. This also covers a
/// restore of the notes' file without the journal's.
const LINE: &[u8] = b"line";
fn born<D: Durable>(journal: &mut D, note: &Digest) -> Result<()> {
    let line = journal.get(LINE).unwrap_or_default();
    journal.put(&key(b'b', note), &line)
}
fn of_this_journal<D: Durable>(journal: &D, note: &Digest) -> Result<()> {
    match journal.get(&key(b'b', note)) {
        Some(line) if line == journal.get(LINE).unwrap_or_default() => Ok(()),
        _ => Err(Error::Spent),
    }
}

/// Bring journal and hardware to the same step, or find out that this
/// storage is an old copy.
fn settle_journal<D: Durable, G: Guard>(guard: &mut G, journal: &mut D) -> Result<Digest> {
    let hard = guard.head();
    let step = match journal.get(STEP) {
        Some(b) => Step::from_bytes(&b).map_err(|_| Error::Storage)?,
        None => Step {
            prev: [0; 32],
            entry: None,
        },
    };
    let head = step.head();
    if head != hard && (step.entry.is_none() || step.prev != hard) {
        return Err(Error::RolledBack);
    }
    // The last request keeps its note. It may be missing here although the
    // hardware knows it: a copy of the disk made between the two writes,
    // whose original then went on.
    if let Some((id, req)) = &step.entry {
        journal.put(&key(b'j', id), &req.to_bytes())?;
    }
    if head != hard {
        // Written down but interrupted before the hardware knew.
        guard.advance(&hard, head)?;
    }
    Ok(head)
}

/// Hardware keys that work once. On Android a Keystore key made with
/// `setMaxUsageCount(1)`; only where the system says that hardware
/// enforces it (`FEATURE_KEYSTORE_SINGLE_USE_KEY`), never in software.
pub trait OneUseKeys {
    /// Make a key under this name.
    fn make(&mut self, name: &Digest) -> Result<()>;
    /// Use it, after which it is gone. [`Error::Spent`] if there is none.
    /// `Ok` at most once per name, over all time and all copies of the
    /// disk; after any other error it may or may not be gone.
    fn use_up(&mut self, name: &Digest) -> Result<()>;
}

/// A [`Lock`] from one-use keys, one per note.
///
/// Why it holds: a request is written down only after the key's one
/// successful use, so it is written at most once, on whichever copy of the
/// disk that was, and only a written request is ever opened. A crash
/// between the two costs the note its use: its value comes back after the
/// claim time.
#[derive(Default, Clone)]
pub struct OneUse<K>(pub K);
impl<D: Durable, K: OneUseKeys> Lock<D> for OneUse<K> {
    fn mint(&mut self, _: &mut D, note: &Digest) -> Result<()> {
        self.0.make(note)
    }
    fn fix(&mut self, journal: &mut D, note: &Digest, req: &Request) -> Result<()> {
        let k = key(b'j', note);
        match journal.get(&k) {
            Some(old) if old != req.to_bytes() => Err(Error::Reserved),
            Some(_) => Ok(()),
            None => {
                self.0.use_up(note)?;
                journal.put(&k, &req.to_bytes())
            }
        }
    }
    fn forget(&mut self, note: &Digest) -> Result<()> {
        match self.0.use_up(note) {
            Err(Error::Spent) => Ok(()),
            r => r,
        }
    }
    fn renew(&mut self, _: &mut D) -> Result<()> {
        Ok(())
    }
}

/// A hardware key that counts how often it was used, and puts the count
/// into what it signs. On iPhones an App Attest key: Apple's `counter` is
/// "the number of times your app has used the attested key to sign an
/// assertion", and the key does not survive a restore from a backup.
pub trait CountingKey {
    /// Use the key; the count, this use included: 1 for a new key, one more
    /// each time, over all copies of the disk. After an error it may or
    /// may not have counted.
    fn count(&mut self) -> Result<u64>;
}

/// A [`Lock`] from one counting key.
///
/// Why it holds: a request is written down only by a disk that has every
/// use of the key on file up to the one just made. Two copies of a disk
/// have the same count on file, and the key gives the next number to one
/// of them only. So the disks that ever wrote something down are one line
/// of descent, and each has all earlier requests. A crash between the use
/// and the writing breaks the line: every armed note is given up, as with
/// an old disk, and its value comes back after the claim time.
#[derive(Default, Clone)]
pub struct Counted<K>(pub K);
/// The last use on file, and what it was for.
struct Used {
    count: u64,
    entry: Option<(Digest, Request)>,
}
impl Encode for Used {
    fn encode(&self, o: &mut Vec<u8>) {
        self.count.encode(o);
        put_entry(o, self.entry.as_ref());
    }
}
impl Decode for Used {
    const MAX_BYTES: usize = 8 + 1 + 32 + Request::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            count: r.u64()?,
            entry: entry(r)?,
        })
    }
}
const USED: &[u8] = b"used";
impl<D: Durable, K: CountingKey> Lock<D> for Counted<K> {
    fn mint(&mut self, journal: &mut D, note: &Digest) -> Result<()> {
        born(journal, note)
    }
    fn fix(&mut self, journal: &mut D, note: &Digest, req: &Request) -> Result<()> {
        let last = match journal.get(USED) {
            Some(b) => Used::from_bytes(&b).map_err(|_| Error::Storage)?,
            None => Used {
                count: 0,
                entry: None,
            },
        };
        // The second write of the last payment, if a crash cut it off.
        if let Some((id, old)) = &last.entry {
            journal.put(&key(b'j', id), &old.to_bytes())?;
        }
        of_this_journal(journal, note)?;
        let k = key(b'j', note);
        match journal.get(&k) {
            Some(old) if old != req.to_bytes() => Err(Error::Reserved),
            Some(_) => Ok(()),
            None => {
                let count = self.0.count()?;
                if Some(count) != last.count.checked_add(1) {
                    return Err(Error::RolledBack);
                }
                let used = Used {
                    count,
                    entry: Some((*note, req.clone())),
                };
                journal.put(USED, &used.to_bytes())?;
                journal.put(&k, &req.to_bytes())
            }
        }
    }
    fn forget(&mut self, _: &Digest) -> Result<()> {
        Ok(())
    }
    fn renew(&mut self, journal: &mut D) -> Result<()> {
        let count = self.0.count()?;
        let mut line = [0; 32];
        for (to, from) in line.iter_mut().zip(count.to_le_bytes()) {
            *to = from;
        }
        journal.put(LINE, &line)?;
        let used = Used { count, entry: None };
        journal.put(USED, &used.to_bytes())
    }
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
        put_entry(o, self.entry.as_ref());
    }
}
impl Decode for Step {
    const MAX_BYTES: usize = 32 + 1 + 32 + Request::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            prev: r.array()?,
            entry: entry(r)?,
        })
    }
}
const STEP: &[u8] = b"step";

fn put_entry(o: &mut Vec<u8>, entry: Option<&(Digest, Request)>) {
    match entry {
        None => o.push(0),
        Some((id, req)) => {
            o.push(1);
            o.extend_from_slice(id);
            req.encode(o);
        }
    }
}
fn entry(r: &mut Reader<'_>) -> core::result::Result<Option<(Digest, Request)>, CoreError> {
    Ok(if r.bool()? {
        Some((r.array()?, Decode::decode(r)?))
    } else {
        None
    })
}

/// Everything random about a new note, fresh from the operating system.
pub struct Fresh {
    pub x0: Vec<Digest>,
    /// A key pair for this note alone, of the wallet kind.
    pub tap_key: Arc<KeyPair>,
    /// Owner part of a pool address used for nothing else.
    pub refund_owner: Digest,
}

pub struct Payer<D: Durable, G: Lock<D>> {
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
        o.extend_from_slice(&self.data());
        o.extend_from_slice(&self.proof.0);
    }
}
impl Decode for Arming {
    const MAX_BYTES: usize = NoteRecord::MAX_BYTES + 32 + proof::MAX_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            record: Decode::decode(r)?,
            bond_root: r.array()?,
            proof: Proof(r.take(r.remaining())?.to_vec()),
        })
    }
}
impl Arming {
    /// Everything but the proof.
    fn data(&self) -> Vec<u8> {
        [self.record.to_bytes().as_slice(), &self.bond_root].concat()
    }
    /// What [`bhram_private::PoolWallet::forward`] needs: one transaction
    /// then takes the note's value out of the pool and arms it. The proof
    /// of the pool is made for this record, and this proof too, so neither
    /// can be used with another.
    pub fn from_pool(self) -> Result<bhram_private::ToModule> {
        Ok(bhram_private::ToModule {
            to: bhram_ledger::ModuleId::SelfName as u8,
            amount: Amount::from_micro(self.record.value)?,
            data: self.data(),
            proof: self.proof.0,
        })
    }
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

impl<D: Durable, G: Lock<D>> Payer<D, G> {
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
    pub fn prepare(
        &mut self,
        value: u64,
        (epoch, slot): (u32, u32),
        fresh: Fresh,
    ) -> Result<NoteRecord> {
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
        self.guard.mint(&mut self.journal, &record.id())?;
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

    /// Answer a payee. A note already written down for another request is
    /// refused; the same request gets the same opening again.
    pub fn pay(&mut self, note: &Digest, req: &Request) -> Result<Tap> {
        let held = self.vault.0.get(note).ok_or(Error::Unknown)?;
        self.guard.fix(&mut self.journal, note, req)?;
        Tap::make(&held.record, &held.armed, &held.tap_key, req)
    }
    /// Remove a note that was not armed after all, or that
    /// [`Error::Spent`] ended.
    pub fn forget(&mut self, note: &Digest) -> Result<()> {
        self.vault.0.remove(note);
        self.guard.forget(note)
    }
    /// After [`Error::RolledBack`]: give up every armed note (their value
    /// comes back after the claim deadline) and start a new journal.
    pub fn abandon_armed(&mut self) -> Result<()> {
        for note in std::mem::take(&mut self.vault.0).keys() {
            self.guard.forget(note)?;
        }
        self.guard.renew(&mut self.journal)
    }
}

/// Shows an offline payee that a note record is final on chain, and since
/// when. The real one is [`bhram_offline::ledger::KnownValidators`], see
/// [`crate::module`]. Without this check a payer could hand out notes that
/// were never armed.
pub trait Anchor {
    fn issued_ms(&self, record: &NoteRecord, certificate: &[u8]) -> Result<u64>;
}

pub struct Payee<D: Durable> {
    /// Named in requests and signs the claims. A new one for every note:
    /// it is public with the claim.
    pub key: OwnerCommit,
    /// Owner part of the pool address that is paid, as new as the key.
    pub into: Digest,
    pub store: D,
    pub synced_ms: u64,
    /// Bond secrets of flagged wallets, as carried phone to phone.
    pub flags: Vec<Digest>,
    pub params: Params,
}

impl<D: Durable> Payee<D> {
    /// The request for this note; after a crash the same one again.
    pub fn request(
        &mut self,
        record: &NoteRecord,
        now_ms: u64,
        nonce: [u8; 32],
    ) -> Result<Request> {
        let id = record.id();
        if self.store.get(&key(b'a', &id)).is_some() {
            return Err(Error::Rule("this note was accepted here already"));
        }
        if let Some(b) = self.store.get(&key(b'n', &id)) {
            return Request::from_bytes(&b).map_err(Error::from);
        }
        let req = Request {
            payee: self.key,
            into: self.into,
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
