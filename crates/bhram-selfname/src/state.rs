//! What the ledger keeps: bonds, bond trees, armed notes, claims, flags,
//! and the cut of a revealed bond. Money rules follow bhram-offline: the
//! first claim on a note gets its value after the settlement time; a
//! proven copy cuts the bond at once, the penalty part goes to insurance
//! (within its cap) and burn, the rest is shared equally among harmed
//! claimants, at most one note each, and what is left goes the same way.
//!
//! Not wired into bhram-ledger: the [`Host`] stands for it.

use crate::circuit::{Shape, Statement};
use crate::error::{Error, Result};
use crate::hash::{self, Digest};
use crate::note::{challenge, extract, NoteRecord, Opening, Request};
use crate::proof::{self, Proof};
use crate::rules::{self, Params, Tier};
use crate::tree::{BondTree, EMPTY};
use bhram_core::OwnerCommit;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub trait Host {
    fn genesis(&self) -> [u8; 32];
    fn signed_by(&self, who: &OwnerCommit) -> bool;
    /// Value entering this module: a bond from `owner`, or an armed
    /// note's value from the private pool.
    fn take(&mut self, from: Funding, amount: u64) -> Result<()>;
    fn pay(&mut self, to: &OwnerCommit, amount: u64);
    /// Back into the private pool as the note `commitment`.
    fn to_pool(&mut self, commitment: &Digest, amount: u64);
    fn burn(&mut self, amount: u64);
    fn to_insurance(&mut self, amount: u64);
    fn insurance(&self) -> u64;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Funding {
    Address(OwnerCommit),
    /// A private-pool unshield to this module (verified by bhram-private;
    /// not wired).
    Pool,
}

/// Checks arming proofs. [`RealProofs`] is the only one a node uses; the
/// simulator brings its own because it tests storage, not proofs.
pub trait ProofCheck {
    fn check(&self, statement: &Statement, proof: &Proof) -> Result<()>;
}
pub struct RealProofs;
impl ProofCheck for RealProofs {
    fn check(&self, statement: &Statement, proof: &Proof) -> Result<()> {
        proof::verify(Shape::V1, statement, proof)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bond {
    pub tier: Tier,
    pub owner: OwnerCommit,
    pub amount: u64,
    pub deposited_ms: u64,
    pub position: Option<u64>,
    /// Withdrawal allowed from then on.
    pub leaving_ms: Option<u64>,
    pub flag: Option<FlagState>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagState {
    pub s: Digest,
    pub at_ms: u64,
    pub pool: u64,
    pub pay_ms: u64,
    pub harmed: Vec<(OwnerCommit, u64)>,
    pub paid: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub c: u64,
    pub payout: OwnerCommit,
    pub opening: Opening,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteState {
    pub record: NoteRecord,
    pub claims: Vec<Claim>,
    /// Settlement time of the first claim.
    pub pay_ms: Option<u64>,
    pub done: bool,
    /// Known once a copy of it, or of another note of its bond, was proven.
    pub bond: Option<Digest>,
}

/// Most claims one note keeps, so a note copied without end stays bounded.
pub const MAX_CLAIMS: usize = 1024;

/// Things that happened, for tests and the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Slashed { bond: Digest, note: Digest },
    Paid { note: Digest, amount: u64 },
    Refunded { note: Digest, amount: u64 },
    HarmedPaid { bond: Digest, each: u64, count: usize },
}

pub struct State<P: ProofCheck> {
    pub params: Params,
    pub proofs: P,
    pub bonds: BTreeMap<Digest, Bond>,
    pub trees: BTreeMap<u8, BondTree>,
    pub roots: BTreeMap<u8, VecDeque<Digest>>,
    pub notes: BTreeMap<Digest, NoteState>,
    pub tags: BTreeSet<Digest>,
    pub rs: BTreeSet<Digest>,
    /// Bond secrets of flagged wallets, public.
    pub flagged: Vec<(Digest, Digest)>,
    pub events: Vec<Event>,
    /// Money this module holds; checked against the records by [`Self::held`].
    pub balance: u128,
}

fn tier_key(t: Tier) -> u8 {
    u8::from(t == Tier::Chip)
}

impl<P: ProofCheck> State<P> {
    pub fn new(params: Params, proofs: P) -> Self {
        let mut trees = BTreeMap::new();
        let mut roots = BTreeMap::new();
        for t in [Tier::Plain, Tier::Chip] {
            let tree = BondTree::new(rules::BOND_DEPTH);
            roots.insert(tier_key(t), VecDeque::from([tree.root()]));
            trees.insert(tier_key(t), tree);
        }
        Self {
            params,
            proofs,
            bonds: BTreeMap::new(),
            trees,
            roots,
            notes: BTreeMap::new(),
            tags: BTreeSet::new(),
            rs: BTreeSet::new(),
            flagged: Vec::new(),
            events: Vec::new(),
            balance: 0,
        }
    }

    /// Put a fixed bond under the public id `B = H_bond(s)`; `owner` signs.
    pub fn deposit(&mut self, h: &mut dyn Host, bond: Digest, tier: Tier, owner: OwnerCommit, now: u64) -> Result<()> {
        if !h.signed_by(&owner) {
            return Err(Error::Rule("owner must sign"));
        }
        if bond == EMPTY || self.bonds.contains_key(&bond) {
            return Err(Error::Rule("bond id taken"));
        }
        let amount = rules::bond_amount(&self.params, tier);
        h.take(Funding::Address(owner), amount)?;
        self.balance += u128::from(amount);
        self.bonds.insert(
            bond,
            Bond {
                tier,
                owner,
                amount,
                deposited_ms: now,
                position: None,
                leaving_ms: None,
                flag: None,
            },
        );
        Ok(())
    }

    fn new_root(&mut self, t: Tier, reset: bool) {
        let Some(tree) = self.trees.get(&tier_key(t)) else {
            return;
        };
        let root = tree.root();
        let list = self.roots.entry(tier_key(t)).or_default();
        if reset {
            list.clear();
        }
        list.push_back(root);
        while list.len() > rules::ROOT_WINDOW {
            list.pop_front();
        }
    }
    fn remove_from_tree(&mut self, bond: &Digest) {
        let Some(b) = self.bonds.get_mut(bond) else {
            return;
        };
        let (tier, pos) = (b.tier, b.position.take());
        if let (Some(pos), Some(tree)) = (pos, self.trees.get_mut(&tier_key(tier))) {
            tree.set(pos as usize, EMPTY);
            self.new_root(tier, true);
        }
    }

    /// Run once per block: bonds 7 days old join their tree, due money is
    /// paid.
    pub fn tick(&mut self, h: &mut dyn Host, now: u64) {
        let age = self.params.wallet_age_ms;
        let ready: Vec<Digest> = self
            .bonds
            .iter()
            .filter(|(_, b)| {
                b.position.is_none()
                    && b.flag.is_none()
                    && b.leaving_ms.is_none()
                    && now.saturating_sub(b.deposited_ms) >= age
            })
            .map(|(k, _)| *k)
            .collect();
        for id in ready {
            let Some(tier) = self.bonds.get(&id).map(|b| b.tier) else {
                continue;
            };
            let pos = self.trees.get_mut(&tier_key(tier)).and_then(|t| t.push(id));
            if let Some(b) = self.bonds.get_mut(&id) {
                b.position = pos;
            }
            self.new_root(tier, false);
        }
        // First claims.
        let due: Vec<Digest> = self
            .notes
            .iter()
            .filter(|(_, n)| !n.done && n.pay_ms.is_some_and(|t| now >= t))
            .map(|(k, _)| *k)
            .collect();
        for id in due {
            if let Some(n) = self.notes.get_mut(&id) {
                if let Some(first) = n.claims.first() {
                    h.pay(&first.payout, n.record.value);
                    self.balance -= u128::from(n.record.value);
                    n.done = true;
                    self.events.push(Event::Paid {
                        note: id,
                        amount: n.record.value,
                    });
                }
            }
        }
        // Forget settled notes once nothing can be claimed; their R and tag
        // stay known.
        let p = self.params;
        self.notes.retain(|_, n| {
            !(n.done
                && now > rules::deadline(&p, n.record.tier, n.record.window).saturating_add(p.settle_ms))
        });
        // Refunds of notes nobody claimed.
        let unclaimed: Vec<Digest> = self
            .notes
            .iter()
            .filter(|(_, n)| {
                !n.done
                    && n.claims.is_empty()
                    && now > rules::deadline(&p, n.record.tier, n.record.window)
            })
            .map(|(k, _)| *k)
            .collect();
        for id in unclaimed {
            if let Some(n) = self.notes.get_mut(&id) {
                h.to_pool(&n.record.refund, n.record.value);
                self.balance -= u128::from(n.record.value);
                n.done = true;
                self.events.push(Event::Refunded {
                    note: id,
                    amount: n.record.value,
                });
            }
        }
        // Harmed receivers of cut bonds.
        let cap = p.insurance_cap;
        for (id, b) in self.bonds.iter_mut() {
            let Some(f) = b.flag.as_mut() else { continue };
            if f.paid || now < f.pay_ms {
                continue;
            }
            let n = f.harmed.len() as u64;
            let share = if n == 0 { 0 } else { f.pool / n };
            let mut left = f.pool;
            for (who, note_value) in &f.harmed {
                let each = share.min(*note_value);
                h.pay(who, each);
                left -= each;
            }
            to_insurance_then_burn(h, cap, left);
            self.balance -= u128::from(f.pool);
            f.paid = true;
            self.events.push(Event::HarmedPaid {
                bond: *id,
                each: share,
                count: f.harmed.len(),
            });
        }
    }

    /// Arm a note: value from the private pool, proof about a recent root.
    pub fn arm(&mut self, h: &mut dyn Host, record: &NoteRecord, bond_root: &Digest, proof: &Proof, now: u64) -> Result<Digest> {
        let p = self.params;
        let t = record.tier;
        if !rules::denominations(t).contains(&record.value) {
            return Err(Error::Rule("not a denomination of this tier"));
        }
        if u64::from(record.window) != rules::window_of(t, now) {
            return Err(Error::Rule("not the current window"));
        }
        let recent = self
            .roots
            .get(&tier_key(t))
            .is_some_and(|r| r.contains(bond_root));
        if !recent || *bond_root == BondTree::new(rules::BOND_DEPTH).root() {
            return Err(Error::Rule("unknown or old bond root"));
        }
        if self.tags.contains(&record.tag) || self.rs.contains(&record.r) {
            return Err(Error::Rule("tag or R used before"));
        }
        // Belt and braces: a flagged bond left the tree, and no older root
        // survives a removal, but its tags are refused too.
        for (_, s) in &self.flagged {
            if (0..rules::SLOTS).any(|j| hash::tag(s, record.window, j) == record.tag) {
                return Err(Error::Flagged);
            }
        }
        let st = Statement {
            r: record.r,
            bond_root: *bond_root,
            tag: record.tag,
            window: record.window,
            context: record.context(&h.genesis()),
        };
        self.proofs.check(&st, proof)?;
        h.take(Funding::Pool, record.value)?;
        self.balance += u128::from(record.value);
        let id = record.id();
        self.tags.insert(record.tag);
        self.rs.insert(record.r);
        self.notes.insert(
            id,
            NoteState {
                record: record.clone(),
                claims: Vec::new(),
                pay_ms: None,
                done: false,
                bond: None,
            },
        );
        let _ = p;
        Ok(id)
    }

    /// A payee shows its opening. The first is paid after the settlement
    /// time; the same challenge again is refused; another challenge
    /// names the payer and cuts the bond.
    pub fn claim(&mut self, h: &mut dyn Host, note: &Digest, req: &Request, opening: &Opening, payout: OwnerCommit, now: u64) -> Result<()> {
        let p = self.params;
        let n = self.notes.get(note).ok_or(Error::Unknown)?;
        if now > rules::deadline(&p, n.record.tier, n.record.window) {
            return Err(Error::Rule("claim time is over"));
        }
        if n.claims.is_empty() && n.done {
            return Err(Error::Rule("refunded"));
        }
        let c = challenge(&n.record, req);
        if opening.root(c) != Some(n.record.r) {
            return Err(Error::BadOpening);
        }
        if n.claims.iter().any(|k| k.c == c) {
            return Err(Error::Rule("this payment was claimed already"));
        }
        if n.claims.len() >= MAX_CLAIMS {
            return Err(Error::Rule("too many claims"));
        }
        // Which flagged bond, if any, this note belongs to.
        let known = n.bond.or_else(|| {
            self.flagged
                .iter()
                .find(|(_, s)| opening.made_with(c, s))
                .map(|(b, _)| *b)
        });
        let first = n.claims.first().cloned();
        let value = n.record.value;
        let tier = n.record.tier;
        // Only the revealed values are needed later, for extraction.
        let claim = Claim {
            c,
            payout,
            opening: Opening {
                revealed: opening.revealed.clone(),
                hidden: Vec::new(),
            },
        };
        match first {
            None => {
                if let Some(n) = self.notes.get_mut(note) {
                    n.claims.push(claim);
                    n.pay_ms = Some(now.saturating_add(p.settle_ms));
                    n.bond = known;
                }
            }
            Some(first) => {
                let bond = match known {
                    Some(b) => b,
                    None => {
                        let s = extract(&first.opening, first.c, opening, c).ok_or(Error::BadOpening)?;
                        let b = hash::bond_id(&s);
                        if !self.bonds.contains_key(&b) {
                            // Only a broken proof could arm a note without
                            // a bond; keep the evidence, pay nothing extra.
                            return Err(Error::Rule("extracted secret has no bond"));
                        }
                        self.slash(h, &b, s, tier, now);
                        self.events.push(Event::Slashed { bond: b, note: *note });
                        b
                    }
                };
                if let Some(f) = self.bonds.get_mut(&bond).and_then(|b| b.flag.as_mut()) {
                    if !f.paid {
                        f.harmed.push((payout, value));
                    }
                }
                if let Some(n) = self.notes.get_mut(note) {
                    n.claims.push(claim);
                    n.bond = Some(bond);
                }
            }
        }
        Ok(())
    }

    fn slash(&mut self, h: &mut dyn Host, bond: &Digest, s: Digest, tier: Tier, now: u64) {
        let p = self.params;
        self.remove_from_tree(bond);
        let Some(b) = self.bonds.get_mut(bond) else {
            return;
        };
        if b.flag.is_some() {
            return;
        }
        let penalty = rules::penalty(&p, b.tier).min(b.amount);
        to_insurance_then_burn(h, p.insurance_cap, penalty);
        self.balance -= u128::from(penalty);
        b.flag = Some(FlagState {
            s,
            at_ms: now,
            pool: b.amount - penalty,
            pay_ms: now.saturating_add(rules::drain_ms(&p, tier)),
            harmed: Vec::new(),
            paid: false,
        });
        b.leaving_ms = None;
        self.flagged.push((*bond, s));
    }

    /// Leave: the bond leaves the tree now and can be taken out once
    /// nothing armed under it can be claimed any more.
    pub fn unbond(&mut self, h: &mut dyn Host, bond: &Digest, now: u64) -> Result<()> {
        let p = self.params;
        let b = self.bonds.get(bond).ok_or(Error::Unknown)?;
        if !h.signed_by(&b.owner) || b.flag.is_some() || b.leaving_ms.is_some() {
            return Err(Error::Rule("cannot unbond"));
        }
        let at = now.saturating_add(rules::drain_ms(&p, b.tier));
        self.remove_from_tree(bond);
        if let Some(b) = self.bonds.get_mut(bond) {
            b.leaving_ms = Some(at);
        }
        Ok(())
    }
    pub fn withdraw(&mut self, h: &mut dyn Host, bond: &Digest, now: u64) -> Result<()> {
        let b = self.bonds.get(bond).ok_or(Error::Unknown)?;
        if !h.signed_by(&b.owner) || b.flag.is_some() || !b.leaving_ms.is_some_and(|t| now >= t) {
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
            .map(|b| match &b.flag {
                None => u128::from(b.amount),
                Some(f) if f.paid => 0,
                Some(f) => u128::from(f.pool),
            })
            .sum();
        let notes: u128 = self
            .notes
            .values()
            .filter(|n| !n.done)
            .map(|n| u128::from(n.record.value))
            .sum();
        bonds + notes
    }
    pub fn root(&self, t: Tier) -> Digest {
        self.trees
            .get(&tier_key(t))
            .map_or(EMPTY, BondTree::root)
    }
    pub fn path(&self, t: Tier, pos: u64) -> Vec<Digest> {
        self.trees
            .get(&tier_key(t))
            .map_or_else(Vec::new, |tr| tr.path(pos))
    }
}

fn to_insurance_then_burn(h: &mut dyn Host, cap: u64, amount: u64) {
    let room = cap.saturating_sub(h.insurance()).min(amount);
    if room > 0 {
        h.to_insurance(room);
    }
    if amount > room {
        h.burn(amount - room);
    }
}
