//! A node's part in zones, without disk, network or clock: it passes on
//! payments for zones, keeps the books of the zones it cares about, and
//! says when a step is due and what is in it.
//!
//! It is told only two things by the node, whatever engine that runs:
//! every final block ([`Desk::block`]), and the state the next block will
//! find ([`View`]).
use crate::book::{step_of, touches};
use crate::rules::Fault;
use crate::*;
use bhram_core::hash::tagged_hash;
use bhram_core::{
    Amount, Block, CoreError, Decode, Encode, GenesisHash, Hash32, ModuleProof, NoteId,
    OwnerCommit, Payload, Tx, TxHash,
};
use bhram_ledger::module::View;
use bhram_ledger::{Error, Ledger, ModuleId, Result};
use std::collections::{BTreeMap, HashMap, VecDeque};

/// A signed payment of a zone on its way to the witnesses, with the parts
/// of the zone's tree it needs. So every node can check it before it
/// passes it on, though it knows nothing of the zone but its root.
#[derive(Debug, Clone)]
pub struct Offer {
    pub zone: Hash32,
    pub tx: Tx,
    pub tree: Tree,
}
impl Offer {
    pub fn of(book: &Book, tx: Tx) -> Self {
        Self {
            zone: book.zone,
            tree: book.tree().opened(&touches(&tx).into_iter().collect()),
            tx,
        }
    }
    /// The form it travels in: a main transaction no block takes. The tree
    /// is its proof, outside the id, so the same payment with a newer tree
    /// has the same id.
    pub fn wrap(&self, main: &GenesisHash) -> Tx {
        let ask = Ask {
            zone: self.zone,
            tx: self.tx.clone(),
        };
        let body = ask.to_bytes();
        let payload = Payload::Module { kind: OFFER, body };
        let mut tx = Tx::new(*main, payload, vec![], vec![], Amount::ZERO, 0);
        tx.proof = ModuleProof::Raw(self.tree.to_bytes());
        tx
    }
}
/// The offer in a main transaction, if it is one.
pub fn offer(tx: &Tx) -> Option<std::result::Result<Offer, CoreError>> {
    let Payload::Module { kind: OFFER, body } = &tx.payload else {
        return None;
    };
    let read = || {
        let a = Ask::from_bytes(body)?;
        let bare = tx.inputs.is_empty() && tx.outputs.is_empty() && tx.signers.is_empty();
        let ModuleProof::Raw(tree) = &tx.proof else {
            return Err(CoreError::Invalid("offer without a tree"));
        };
        if !bare || !tx.fee.is_zero() || tx.valid_until != 0 {
            return Err(CoreError::Invalid("offer with something else in it"));
        }
        Ok(Offer {
            zone: a.zone,
            tx: a.tx,
            tree: Tree::from_bytes(tree)?,
        })
    };
    Some(read())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfferError {
    /// Its tree is not one of the last few: make it again.
    Old,
    /// Another waiting payment spends the same notes.
    Conflict,
    Full,
    Bad(Error),
}
impl std::fmt::Display for OfferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Old => f.write_str("the zone has moved on; make the payment again"),
            Self::Conflict => f.write_str("another waiting payment spends the same coins"),
            Self::Full => f.write_str("too many payments wait for zones; try again later"),
            Self::Bad(e) => e.fmt(f),
        }
    }
}

/// Who makes steps from this node.
#[derive(Debug, Clone, Copy)]
pub struct Order {
    /// The key that signs.
    pub author: OwnerCommit,
    /// Who gets what is left of the fees.
    pub payee: OwnerCommit,
    /// Also for zones whose witnesses are late, not only in the own turn.
    pub help: bool,
}

/// Roots a payment may still refer to.
const ROOTS: usize = 16;
const MAX_OFFERS: usize = 2_000;
const MAX_OFFER_BYTES: usize = 16 * 1024 * 1024;
/// Helpers wait a few blocks, each another number, so that not all of
/// them make the same step.
const HELP_SPREAD: u64 = 8;

struct Waiting {
    zone: Hash32,
    tx: Tx,
    size: usize,
    seq: u64,
}

#[derive(Default)]
pub struct Desk {
    books: BTreeMap<Hash32, Book>,
    roots: BTreeMap<Hash32, VecDeque<Hash32>>,
    offers: HashMap<TxHash, Waiting>,
    spends: HashMap<(Hash32, NoteId), TxHash>,
    bytes: usize,
    seq: u64,
    /// The step this node made last in a zone, and in which block's time.
    sent: BTreeMap<Hash32, (u64, u64)>,
    /// Since when a zone is seen late, by the step it hangs at.
    late: BTreeMap<Hash32, (u64, u64)>,
}

impl Desk {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn book(&self, zone: &Hash32) -> Option<&Book> {
        self.books.get(zone)
    }
    pub fn books(&self) -> impl Iterator<Item = &Book> {
        self.books.values()
    }
    /// Keep this zone from now on. The book must fit the main network.
    pub fn keep(&mut self, v: &View<'_>, book: Book) -> Result<()> {
        if !book.fits(v)? {
            return Err(Error::Module(
                "this copy is not the zone the main network has".into(),
            ));
        }
        self.books.insert(book.zone, book);
        Ok(())
    }
    pub fn drop_book(&mut self, zone: &Hash32) {
        self.books.remove(zone);
    }
    /// Zones in which `who` is a witness and that have no book here.
    pub fn missing(&self, v: &View<'_>, who: &OwnerCommit) -> Result<Vec<Hash32>> {
        let Some(me) = v.bonded(who) else {
            return Ok(vec![]);
        };
        let zones = MainSide::zones(v.store())?;
        let mine = zones
            .into_iter()
            .filter(|(id, z)| z.witnesses.contains(&me.name) && !self.books.contains_key(id));
        Ok(mine.map(|(id, _)| id).collect())
    }

    /// A final block. Returns zones whose book went wrong; it is gone and
    /// must be made anew.
    pub fn block(&mut self, block: &Block) -> Vec<Hash32> {
        let mut broken = Vec::new();
        self.books.retain(|id, b| {
            let good = b.follow(block).is_ok();
            if !good {
                broken.push(*id);
            }
            good
        });
        for tx in &block.txs {
            let Ok(Some((s, d))) = step_of(tx) else {
                continue;
            };
            let known = self.roots.entry(s.zone).or_default();
            known.push_back(s.root);
            while known.len() > ROOTS {
                known.pop_front();
            }
            let done = d.taken.iter().filter_map(|t| match t {
                Taken::Done(tx) => Some(tx),
                _ => None,
            });
            for i in done.chain(&d.txs).flat_map(|t| &t.inputs) {
                if let Some(h) = self.spends.get(&(s.zone, i.note)).copied() {
                    self.forget(&h);
                }
            }
        }
        broken
    }

    /// Waiting payments of zones kept here, wrapped anew with the tree of
    /// now, to be said again: neighbours come and go.
    pub fn repeats(&self, main: &GenesisHash, most: usize) -> Vec<Tx> {
        let mut all: Vec<&Waiting> = self.offers.values().collect();
        all.sort_by_key(|w| w.seq);
        let kept = all.into_iter().filter_map(|w| {
            let book = self.books.get(&w.zone)?;
            Some(Offer::of(book, w.tx.clone()).wrap(main))
        });
        kept.take(most).collect()
    }
    pub fn waits(&self, h: &TxHash) -> bool {
        self.offers.contains_key(h)
    }
    fn forget(&mut self, h: &TxHash) {
        if let Some(w) = self.offers.remove(h) {
            self.bytes = self.bytes.saturating_sub(w.size);
            for i in &w.tx.inputs {
                self.spends.remove(&(w.zone, i.note));
            }
        }
    }
    /// A payment from the network or from the own wallet. `true`: it is new
    /// and good, pass it on.
    pub fn take(&mut self, v: &View<'_>, o: Offer) -> std::result::Result<bool, OfferError> {
        let hash = o.tx.hash();
        if self.offers.contains_key(&hash) {
            return Ok(false);
        }
        let bad = OfferError::Bad;
        let z = MainSide::zone(v.store(), &o.zone).map_err(bad)?;
        let root = o.tree.root();
        let known = self.roots.get(&o.zone).is_some_and(|r| r.contains(&root));
        if root != z.root && !known {
            return Err(OfferError::Old);
        }
        let spent = |i: &bhram_core::TxIn| self.spends.contains_key(&(o.zone, i.note));
        if o.tx.inputs.iter().any(spent) {
            return Err(OfferError::Conflict);
        }
        let size = o.tx.to_bytes().len();
        if self.offers.len() >= MAX_OFFERS || self.bytes.saturating_add(size) > MAX_OFFER_BYTES {
            return Err(OfferError::Full);
        }
        let heir = |who: &OwnerCommit| v.heir(who);
        let paid = Rules::at(v, o.zone, &heir).pay(&o.tree, &o.tx);
        paid.map_err(|e| bad(Fault::error(e)))?;
        o.tx.check_signatures().map_err(|e| bad(e.into()))?;
        // The whole tree here may know better than an older part of it.
        if let Some(b) = self.books.get(&o.zone) {
            b.check(v, &[], &o.tx).map_err(bad)?;
        }
        for i in &o.tx.inputs {
            self.spends.insert((o.zone, i.note), hash);
        }
        self.bytes = self.bytes.saturating_add(size);
        self.seq = self.seq.saturating_add(1);
        self.offers.insert(
            hash,
            Waiting {
                zone: o.zone,
                tx: o.tx,
                size,
                seq: self.seq,
            },
        );
        Ok(true)
    }

    /// The steps this node should make for the next block, to be signed by
    /// the author. Call it after every block and now and then between.
    pub fn due(&mut self, v: &View<'_>, by: &Order) -> Vec<Made> {
        let zones: Vec<Hash32> = self.books.keys().copied().collect();
        let mut out = Vec::new();
        for id in zones {
            match self.due_in(v, by, &id) {
                Ok(m) => out.extend(m),
                // Gone, or behind: `block` and `missing` see to it.
                Err(_) => continue,
            }
        }
        out
    }
    fn due_in(&mut self, v: &View<'_>, by: &Order, id: &Hash32) -> Result<Option<Made>> {
        let state = MainSide::status(v, id)?;
        let now = v.height();
        if !state.open_to_all {
            self.late.remove(id);
        }
        if state.turn != Some(by.author) {
            if !by.help || !state.open_to_all {
                return Ok(None);
            }
            let since = self.late.entry(*id).or_insert((state.steps, now));
            if since.0 != state.steps {
                *since = (state.steps, now);
            }
            let dice = tagged_hash(
                "zone-help",
                &[&by.author.0, &id.0, &state.steps.to_le_bytes()],
            );
            let wait = u64::from(dice[0]) % HELP_SPREAD;
            if now < since.1.saturating_add(wait) {
                return Ok(None);
            }
        }
        // One at a time: the next needs the root of this one.
        if let Some((step, at)) = self.sent.get(id) {
            if *step == state.steps && now < at.saturating_add(TURN_BLOCKS) {
                return Ok(None);
            }
        }
        let made = self.make(v, by, id)?;
        if made.is_some() {
            self.sent.insert(*id, (state.steps, now));
        }
        Ok(made)
    }
    /// The next step of a zone, whoever may make it: everything that
    /// waits. Payments that became impossible are forgotten.
    pub fn make(&mut self, v: &View<'_>, by: &Order, id: &Hash32) -> Result<Option<Made>> {
        let mut waiting: Vec<&Waiting> = self.offers.values().filter(|w| w.zone == *id).collect();
        waiting.sort_by_key(|w| w.seq);
        let txs: Vec<Tx> = waiting.iter().map(|w| w.tx.clone()).collect();
        let Some(book) = self.books.get(id) else {
            return Ok(None);
        };
        let made = book.make(v, by.author, by.payee, MAX_TAKEN, &txs)?;
        if let Some(m) = &made {
            for (h, why) in &m.left_out {
                if why.is_some() {
                    self.forget(h);
                }
            }
        }
        Ok(made)
    }
}

/// Look at the state the next block will find.
pub fn look<R>(l: &Ledger, now_ms: u64, f: impl FnOnce(&View<'_>) -> R) -> Result<R> {
    l.try_module(ModuleId::Zones, vec![], &[], Amount::ZERO, now_ms, |cx| {
        Ok(f(&cx.view()))
    })
}
