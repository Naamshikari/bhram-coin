//! What the ledger keeps: bonds and their tree, armed notes, claims, and
//! the cut of a revealed bond.
//!
//! The first claim on a note gets its value after the settlement time. A
//! second one for another request names the payer: the bond is cut at
//! once, its penalty part goes to insurance (within its cap) and burn,
//! and the rest waits until no more claims can come. Then the claim that
//! proved the copy is paid first, in full; claims made after `s` became
//! public share what is left equally, at most one note each; the
//! remainder goes the way of the penalty.
//!
//! All due work sits in one queue, a bounded number of steps per block.
//! The bond tree changes only there, so a block has one bond root, however
//! many bonds come and go in it.
//! Not wired into bhram-ledger: [`Host`] stands for it.

use crate::circuit::Shape;
use crate::error::{Error, Result};
use crate::hash::{self, Digest};
use crate::note::{extract, NoteRecord, Opening, Request, Tap};
use crate::proof::{self, Proof};
use crate::rules::{self, Params};
use crate::tree::{BondTree, EMPTY};
use crate::wallet::Arming;
use bhram_core::OwnerCommit;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub trait Host {
    fn genesis(&self) -> [u8; 32];
    /// Whether `who` signed the transaction being applied.
    fn signed_by(&self, who: &OwnerCommit) -> bool;
    /// Whether bhram-offline has a device of `owner` on record whose key
    /// is proven to live in hardware.
    fn hardware_bound(&self, owner: &OwnerCommit) -> bool;
    /// Value entering this module.
    fn take(&mut self, from: Funding, amount: u64) -> Result<()>;
    fn pay(&mut self, to: &OwnerCommit, amount: u64);
    /// bhram-private's `state::deposit_public`, plus the move of `amount`
    /// from this module's bucket to the pool's. The pool computes the
    /// note commitment itself; none is ever handed to it.
    fn refund_to_pool(&mut self, owner: &Digest, amount: u64, blinding: &[u8; 24]);
    fn burn(&mut self, amount: u64);
    fn to_insurance(&mut self, amount: u64);
    fn insurance(&self) -> u64;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Funding {
    Address(OwnerCommit),
    /// An unshield of the private pool into this module's bucket, in the
    /// same transaction. Not wired.
    Pool,
}

/// Checks arming proofs. [`RealProofs`] is the only one a node uses; tests
/// of storage and money bring their own.
pub trait ProofCheck {
    fn check(&self, statement: &crate::circuit::Statement, proof: &Proof) -> Result<()>;
}
pub struct RealProofs;
impl ProofCheck for RealProofs {
    fn check(&self, statement: &crate::circuit::Statement, proof: &Proof) -> Result<()> {
        proof::verify(Shape::V1, statement, proof)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bond {
    pub owner: OwnerCommit,
    pub amount: u64,
    pub mature_ms: u64,
    pub position: Option<u64>,
    /// Asked to leave: withdrawal is possible after this. `u64::MAX` until
    /// the bond is out of the tree.
    pub leaving_ms: Option<u64>,
    /// Counts towards the tree's places: waiting for one or on one.
    seated: bool,
    pub flag: Option<FlagState>,
}
/// A bond whose secret became known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagState {
    pub s: Digest,
    /// Money still here for harmed claimants.
    pub pool: u64,
    /// The claim that proved the copy, then those that came later.
    pub harmed: Vec<(OwnerCommit, u64)>,
    /// While paying: share of each later claim, and who is next.
    paying: Option<(u64, usize)>,
    pub closed: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub c: u128,
    pub payee: OwnerCommit,
    /// Revealed values only; that is all extraction needs.
    revealed: Vec<Digest>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteState {
    pub record: NoteRecord,
    pub issued_ms: u64,
    pub claims: Vec<Claim>,
    pub paid: bool,
}

/// Things that happened, for tests and the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Slashed { bond: Digest, note: Digest },
    Paid { note: Digest, amount: u64 },
    Refunded { note: Digest, amount: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Due {
    /// A bond that left or was cut is taken out of the tree.
    Leave,
    /// A bond is old enough for the tree.
    Mature,
    /// The first claim of a note is paid.
    Pay,
    /// The claim time of a note is over.
    Close,
    /// Harmed claimants of a cut bond.
    Harmed,
    /// No good root contains a cut bond any more.
    Cold,
}

pub struct State<P: ProofCheck> {
    pub params: Params,
    pub proofs: P,
    pub bonds: BTreeMap<Digest, Bond>,
    tree: BondTree,
    /// Places of removed bonds, to be used again.
    free: Vec<u64>,
    /// Bonds that wait for a place or have one.
    seats: usize,
    /// Cut bonds that a good root may still contain, with their secrets.
    hot: BTreeMap<Digest, Digest>,
    /// Bond roots with the time each was recorded, oldest first. A root is
    /// good until [`rules::ROOT_LIFE_MS`] after the next one came. At most
    /// one is added per block and none is dropped early, so nobody can
    /// push out the root another one's proof is made for.
    roots: VecDeque<(Digest, u64)>,
    pub notes: BTreeMap<Digest, NoteState>,
    /// Slot tags of the current epoch; others can never come again.
    tags: BTreeSet<(u32, Digest)>,
    /// `R` and refund owners of notes still on record.
    used: BTreeSet<Digest>,
    /// Cut bonds and when, newest last. The secrets are public.
    pub flagged: Vec<(u64, Digest, Digest)>,
    queue: BTreeSet<(u64, Due, Digest)>,
    /// Grows until its reader empties it.
    pub events: Vec<Event>,
    /// Money this module holds; [`Self::held`] counts it again.
    pub balance: u128,
}

impl<P: ProofCheck> State<P> {
    pub fn new(params: Params, proofs: P) -> Self {
        Self::with_depth(params, proofs, rules::BOND_DEPTH)
    }
    /// A smaller tree, for testing a full one.
    #[doc(hidden)]
    pub fn with_depth(params: Params, proofs: P, depth: usize) -> Self {
        Self {
            params,
            proofs,
            bonds: BTreeMap::new(),
            tree: BondTree::new(depth),
            free: Vec::new(),
            seats: 0,
            hot: BTreeMap::new(),
            roots: VecDeque::new(),
            notes: BTreeMap::new(),
            tags: BTreeSet::new(),
            used: BTreeSet::new(),
            flagged: Vec::new(),
            queue: BTreeSet::new(),
            events: Vec::new(),
            balance: 0,
        }
    }

    /// Put the fixed bond under the public id `B = H_bond(s)`.
    pub fn deposit(
        &mut self,
        h: &mut dyn Host,
        bond: Digest,
        owner: OwnerCommit,
        now: u64,
    ) -> Result<()> {
        if !h.signed_by(&owner) {
            return Err(Error::Rule("owner must sign"));
        }
        if !h.hardware_bound(&owner) {
            return Err(Error::Rule(
                "needs a device with a hardware key; use the bonded note",
            ));
        }
        if bond == EMPTY || self.bonds.contains_key(&bond) {
            return Err(Error::Rule("bond id taken"));
        }
        if self.seats >= self.tree.capacity() {
            return Err(Error::Rule("no place for more bonds"));
        }
        let amount = rules::bond_amount(&self.params);
        h.take(Funding::Address(owner), amount)?;
        self.balance += u128::from(amount);
        let at = now.saturating_add(self.params.wallet_age_ms);
        self.bonds.insert(
            bond,
            Bond {
                owner,
                amount,
                mature_ms: at,
                position: None,
                leaving_ms: None,
                seated: true,
                flag: None,
            },
        );
        self.seats += 1;
        self.queue.insert((at, Due::Mature, bond));
        Ok(())
    }

    /// The root this block's transactions see; the one before starts to
    /// expire.
    fn record_root(&mut self, now: u64) {
        self.roots.push_back((self.tree.root(), now));
        while self
            .roots
            .get(1)
            .is_some_and(|(_, next)| next.saturating_add(rules::ROOT_LIFE_MS) < now)
        {
            self.roots.pop_front();
        }
    }
    fn root_ok(&self, root: &Digest, now: u64) -> bool {
        self.roots.iter().enumerate().any(|(i, (r, _))| {
            r == root
                && self
                    .roots
                    .get(i + 1)
                    .is_none_or(|(_, next)| now <= next.saturating_add(rules::ROOT_LIFE_MS))
        })
    }
    /// Take a bond that leaves or was cut out of the tree. Roots with it
    /// stay good for [`rules::ROOT_LIFE_MS`] from now: so long a cut one is
    /// refused by its secret, and the money of one that leaves waits for
    /// the last note that may be armed in that time.
    fn leave(&mut self, id: &Digest, now: u64) {
        let Some(b) = self.bonds.get_mut(id) else {
            return;
        };
        if let Some(pos) = b.position.take() {
            self.tree.set(pos as usize, EMPTY);
            self.free.push(pos);
        }
        if std::mem::take(&mut b.seated) {
            self.seats -= 1;
        }
        let expired = now.saturating_add(rules::ROOT_LIFE_MS);
        if b.leaving_ms.is_some() {
            b.leaving_ms = Some(expired.saturating_add(rules::drain_ms(&self.params)));
        }
        if b.flag.is_some() {
            self.queue
                .insert((expired.saturating_add(1), Due::Cold, *id));
        }
    }

    /// Once per block, before its transactions.
    pub fn tick(&mut self, h: &mut dyn Host, now: u64) {
        let before = self.tree.root();
        for _ in 0..rules::MAX_STEPS {
            let Some(next) = self.queue.first().copied() else {
                break;
            };
            let (at, due, id) = next;
            if at > now {
                break;
            }
            let again = match due {
                Due::Leave => {
                    self.leave(&id, now);
                    None
                }
                Due::Cold => {
                    self.hot.remove(&id);
                    None
                }
                Due::Mature => {
                    self.mature(&id, now);
                    None
                }
                Due::Pay => {
                    self.pay_first(h, &id);
                    None
                }
                Due::Close => self.close(h, &id),
                Due::Harmed => self.pay_harmed(h, &id).then_some(at),
            };
            self.queue.remove(&next);
            if let Some(t) = again {
                self.queue.insert((t, due, id));
            }
        }
        if self.tree.root() != before {
            self.record_root(now);
        }
        // Old tags are harmless, only the current epoch is ever armed.
        let epoch = rules::epoch_of(now);
        for _ in 0..rules::MAX_OLD_TAGS {
            match self.tags.first().copied().filter(|t| t.0 < epoch) {
                Some(first) => self.tags.remove(&first),
                None => break,
            };
        }
    }
    fn mature(&mut self, id: &Digest, now: u64) {
        let Some(b) = self
            .bonds
            .get_mut(id)
            // The entry may be left from an earlier bond of the same id.
            .filter(|b| now >= b.mature_ms)
            .filter(|b| b.flag.is_none() && b.leaving_ms.is_none() && b.position.is_none())
        else {
            return;
        };
        let pos = match self.free.pop() {
            Some(p) => {
                self.tree.set(p as usize, *id);
                Some(p)
            }
            None => self.tree.push(*id),
        };
        b.position = pos;
    }
    fn pay_first(&mut self, h: &mut dyn Host, id: &Digest) {
        let Some(n) = self.notes.get_mut(id).filter(|n| !n.paid) else {
            return;
        };
        let Some(first) = n.claims.first() else {
            return;
        };
        h.pay(&first.payee, n.record.value);
        self.balance -= u128::from(n.record.value);
        n.paid = true;
        self.events.push(Event::Paid {
            note: *id,
            amount: n.record.value,
        });
    }
    /// Returns when to look again if the first claim is not paid yet.
    fn close(&mut self, h: &mut dyn Host, id: &Digest) -> Option<u64> {
        let n = self.notes.get(id)?;
        if !n.claims.is_empty() && !n.paid {
            // Claimed near the end: wait for its settlement.
            return Some(
                rules::deadline(&self.params, n.issued_ms)
                    .saturating_add(self.params.settle_ms + 1),
            );
        }
        if n.claims.is_empty() {
            let r = &n.record;
            h.refund_to_pool(&r.refund_owner, r.value, &r.refund_blinding());
            self.balance -= u128::from(r.value);
            self.events.push(Event::Refunded {
                note: *id,
                amount: r.value,
            });
        }
        self.used.remove(&n.record.r);
        self.used.remove(&n.record.refund_owner);
        self.notes.remove(id);
        None
    }
    /// One payment to a harmed claimant. True while there is more to do.
    fn pay_harmed(&mut self, h: &mut dyn Host, id: &Digest) -> bool {
        let cap = self.params.insurance_cap;
        let Some(f) = self
            .bonds
            .get_mut(id)
            .and_then(|b| b.flag.as_mut())
            .filter(|f| !f.closed)
        else {
            return false;
        };
        let (share, next) = f.paying.unwrap_or_else(|| {
            let first = f.harmed.first().map_or(0, |x| x.1);
            let later = f.harmed.len().saturating_sub(1).max(1) as u64;
            (f.pool.saturating_sub(first) / later, 0)
        });
        if let Some((who, value)) = f.harmed.get(next) {
            let most = if next == 0 { f.pool } else { share };
            let amount = most.min(*value).min(f.pool);
            if amount > 0 {
                h.pay(who, amount);
            }
            f.pool -= amount;
            self.balance -= u128::from(amount);
            f.paying = Some((share, next + 1));
            return true;
        }
        let left = f.pool;
        f.pool = 0;
        f.closed = true;
        self.balance -= u128::from(left);
        insurance_then_burn(h, cap, left);
        false
    }

    /// Arm a note: value from the private pool, a proof under a bond root
    /// that is current or was until recently.
    pub fn arm(&mut self, h: &mut dyn Host, a: &Arming, now: u64) -> Result<Digest> {
        let record = &a.record;
        if !rules::DENOMINATIONS.contains(&record.value) {
            return Err(Error::Rule("not a denomination"));
        }
        if record.epoch != rules::epoch_of(now) {
            return Err(Error::Rule("not the current epoch"));
        }
        if !self.root_ok(&a.bond_root, now) {
            return Err(Error::Rule("unknown or old bond root"));
        }
        let id = record.id();
        if self.tags.contains(&(record.epoch, record.tag)) {
            return Err(Error::Rule("slot used already"));
        }
        if record.r == record.refund_owner
            || self.used.contains(&record.r)
            || self.used.contains(&record.refund_owner)
        {
            return Err(Error::Rule("R or refund owner used already"));
        }
        // A cut bond is still under roots that have not expired. Its
        // secret is known, so its tags are.
        for s in self.hot.values() {
            if (0..rules::SLOTS).any(|j| hash::tag(s, record.epoch, j) == record.tag) {
                return Err(Error::Flagged);
            }
        }
        self.proofs.check(&a.statement(&h.genesis()), &a.proof)?;
        h.take(Funding::Pool, record.value)?;
        self.balance += u128::from(record.value);
        self.tags.insert((record.epoch, record.tag));
        self.used.insert(record.r);
        self.used.insert(record.refund_owner);
        let close = rules::deadline(&self.params, now).saturating_add(1);
        self.queue.insert((close, Due::Close, id));
        self.notes.insert(
            id,
            NoteState {
                record: record.clone(),
                issued_ms: now,
                claims: Vec::new(),
                paid: false,
            },
        );
        Ok(id)
    }

    /// The payee of `req` claims `note`: it signs, and only it is paid.
    pub fn claim(
        &mut self,
        h: &mut dyn Host,
        note: &Digest,
        req: &Request,
        tap: &Tap,
        now: u64,
    ) -> Result<()> {
        if !h.signed_by(&req.payee) {
            return Err(Error::Rule("the payee must sign its claim"));
        }
        let n = self.notes.get(note).ok_or(Error::Unknown)?;
        if now > rules::deadline(&self.params, n.issued_ms) {
            return Err(Error::Rule("claim time is over"));
        }
        let c = tap.check(&n.record, req)?;
        if n.claims.iter().any(|k| k.c == c) {
            return Err(Error::Rule("this payment was claimed already"));
        }
        if n.claims.len() >= rules::MAX_CLAIMS {
            return Err(Error::Rule("too many claims"));
        }
        let value = n.record.value;
        match n.claims.first() {
            None => {
                let at = now.saturating_add(self.params.settle_ms);
                self.queue.insert((at, Due::Pay, *note));
            }
            Some(first) => {
                let before = Opening {
                    revealed: first.revealed.clone(),
                    hidden: Vec::new(),
                };
                let s = extract(&before, first.c, &tap.opening, c).ok_or(Error::BadOpening)?;
                let bond = hash::bond_id(&s);
                // Only a false proof could arm a note without a bond.
                let b = self
                    .bonds
                    .get(&bond)
                    .ok_or(Error::Rule("extracted secret has no bond"))?;
                if b.flag.is_none() {
                    self.cut(h, &bond, s, now);
                    self.events.push(Event::Slashed { bond, note: *note });
                }
                let f = self
                    .bonds
                    .get_mut(&bond)
                    .and_then(|b| b.flag.as_mut())
                    .filter(|f| {
                        !f.closed && f.paying.is_none() && f.harmed.len() < rules::MAX_CLAIMS
                    })
                    .ok_or(Error::Rule("no more claims on this bond"))?;
                f.harmed.push((req.payee, value));
            }
        }
        if let Some(n) = self.notes.get_mut(note) {
            n.claims.push(Claim {
                c,
                payee: req.payee,
                revealed: tap.opening.revealed.clone(),
            });
        }
        Ok(())
    }

    fn cut(&mut self, h: &mut dyn Host, bond: &Digest, s: Digest, now: u64) {
        let Some(b) = self.bonds.get_mut(bond) else {
            return;
        };
        let penalty = rules::penalty(&self.params).min(b.amount);
        insurance_then_burn(h, self.params.insurance_cap, penalty);
        self.balance -= u128::from(penalty);
        b.flag = Some(FlagState {
            s,
            pool: b.amount - penalty,
            harmed: Vec::new(),
            paying: None,
            closed: false,
        });
        self.flagged.push((now, *bond, s));
        self.hot.insert(*bond, s);
        self.queue.insert((now, Due::Leave, *bond));
        let at = now.saturating_add(rules::drain_ms(&self.params));
        self.queue.insert((at, Due::Harmed, *bond));
    }

    /// Leave. Roots that contain the bond stay good for a while, so notes
    /// can still be armed under it; the money waits for those roots to
    /// expire and then for the last note armed under them.
    pub fn unbond(&mut self, h: &mut dyn Host, bond: &Digest, now: u64) -> Result<()> {
        let b = self.bonds.get_mut(bond).ok_or(Error::Unknown)?;
        if !h.signed_by(&b.owner) || b.flag.is_some() || b.leaving_ms.is_some() {
            return Err(Error::Rule("cannot unbond"));
        }
        b.leaving_ms = Some(u64::MAX);
        self.queue.insert((now, Due::Leave, *bond));
        Ok(())
    }
    pub fn withdraw(&mut self, h: &mut dyn Host, bond: &Digest, now: u64) -> Result<()> {
        let b = self.bonds.get(bond).ok_or(Error::Unknown)?;
        if !h.signed_by(&b.owner) || b.flag.is_some() || !b.leaving_ms.is_some_and(|t| now > t) {
            return Err(Error::Rule("cannot withdraw yet"));
        }
        h.pay(&b.owner, b.amount);
        self.balance -= u128::from(b.amount);
        self.bonds.remove(bond);
        Ok(())
    }

    /// What the records say this module must hold.
    pub fn held(&self) -> u128 {
        let bonds: u128 = self
            .bonds
            .values()
            .map(|b| u128::from(b.flag.as_ref().map_or(b.amount, |f| f.pool)))
            .sum();
        let notes: u128 = self
            .notes
            .values()
            .filter(|n| !n.paid)
            .map(|n| u128::from(n.record.value))
            .sum();
        bonds + notes
    }
    pub fn root(&self) -> Digest {
        self.tree.root()
    }
    /// A bond's place and path, for its owner's next arming.
    pub fn place(&self, bond: &Digest) -> Option<(u64, Vec<Digest>)> {
        let pos = self.bonds.get(bond)?.position?;
        Some((pos, self.tree.path(pos)))
    }
    pub fn roots_kept(&self) -> usize {
        self.roots.len()
    }
}

fn insurance_then_burn(h: &mut dyn Host, cap: u64, amount: u64) {
    let room = cap.saturating_sub(h.insurance()).min(amount);
    if room > 0 {
        h.to_insurance(room);
    }
    if amount > room {
        h.burn(amount - room);
    }
}
