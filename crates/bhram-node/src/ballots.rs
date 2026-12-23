//! The node's side of payments by votes: the vote book on disk, what the
//! API may see of the votes, and who packs a payment. The rules are in
//! `bhram_consensus::votes`.
use bhram_consensus::votes::BookEntry;
use bhram_consensus::wal::{Read, Wal, WalStore};
use bhram_core::hash::tagged_hash;
use bhram_core::{Decode, Encode, GenesisHash, Note, NoteId, OwnerCommit, Tx, TxHash};
use bhram_ledger::{only_pays, Ledger};
use bhram_vote::count::Count;
use bhram_vote::member::{Disk, LogEntry};
use bhram_vote::types::{Epoch, PaymentId};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;

/// The log counts heights; the book has one that never ends. Above 1, so
/// that an empty file is told apart from a new one.
const BOOK: u64 = 2;

/// Everything this vote key wrote down before it signed.
pub struct Book<S> {
    wal: Wal<S>,
    kept_from: Epoch,
}

fn epoch_of(e: &BookEntry, last: Epoch) -> Epoch {
    match e {
        BookEntry::Vote(LogEntry::Open { epoch, .. } | LogEntry::Echo { epoch, .. }) => *epoch,
        BookEntry::Vote(LogEntry::Packet(p)) => p.epoch,
        BookEntry::Vote(LogEntry::Report(b)) => b.vote.epoch,
        BookEntry::Vote(LogEntry::Said { .. }) => last,
        // Kept for good: this key never signs again.
        BookEntry::Vote(LogEntry::Retired) => Epoch::MAX,
        // Stands before the echo it belongs to.
        BookEntry::Payment(_) => last,
        // Until the payment is booked, see `Book::forget`.
        BookEntry::Count(..) => last,
    }
}

impl<S: WalStore> Book<S> {
    /// The book, its entries, and whether it is sure to be the newest.
    /// `sat`: this key had a seat in an epoch that is over, so it must have
    /// written something; without a book it is then given up.
    pub fn open(
        store: S,
        genesis: GenesisHash,
        sat: bool,
    ) -> io::Result<(Self, Vec<BookEntry>, Disk)> {
        let (mut wal, read) = Wal::open(store, genesis, BOOK)?;
        let (entries, disk) = match read {
            Read::Records(r) => {
                let all: Option<Vec<_>> =
                    r.iter().map(|b| BookEntry::from_bytes(b).ok()).collect();
                match all {
                    // A key that had a seat has written something.
                    Some(all) if !(sat && all.is_empty()) => (all, Disk::Newest),
                    _ => (Vec::new(), Disk::Restored),
                }
            }
            _ if sat => (Vec::new(), Disk::Restored),
            _ => (Vec::new(), Disk::Newest),
        };
        if disk == Disk::Restored {
            wal.append(&BookEntry::Vote(LogEntry::Retired).to_bytes())?;
            wal.sync()?;
        }
        Ok((Self { wal, kept_from: 0 }, entries, disk))
    }
    /// Durable when it returns.
    pub fn write(&mut self, entries: &[BookEntry]) -> io::Result<()> {
        for e in entries {
            self.wal.append(&e.to_bytes())?;
        }
        self.wal.sync()
    }
    /// Drops the epochs before this one, in one step.
    /// A count stays as long as its payment is `open`.
    pub fn forget(&mut self, before: Epoch, open: impl Fn(&PaymentId) -> bool) -> io::Result<()> {
        if before <= self.kept_from {
            return Ok(());
        }
        let mut last = 0;
        self.wal.compact(|bytes| {
            let Ok(e) = BookEntry::from_bytes(bytes) else {
                return true;
            };
            if let BookEntry::Count(tx, _) = &e {
                return open(&tx.hash().into());
            }
            let of = epoch_of(&e, last);
            if of != Epoch::MAX {
                last = of;
            }
            of >= before
        })?;
        self.kept_from = before;
        Ok(())
    }
}

/// What the rest of the node knows about payments that are voted on.
#[derive(Default)]
pub struct Ballots {
    /// Checked and waiting for the voting thread.
    pub queue: Vec<Arc<Tx>>,
    /// Final, and in no block yet.
    pub paid: Vec<Arc<Tx>>,
    /// Weight that voted for a payment, of so much.
    pub weight: HashMap<TxHash, (u64, u64)>,
    /// Outputs of `paid` and of what waits here.
    made: BTreeMap<NoteId, (PaymentId, Note)>,
    /// Notes that final payments spend, and those that wait here.
    spent: BTreeMap<NoteId, TxHash>,
    /// Final payments by who gets them.
    to: BTreeMap<OwnerCommit, BTreeSet<TxHash>>,
    /// Wallets that ask for a count, answered by the voting thread.
    asks: Vec<Ask>,
    /// Counts that wallets hand in (P4).
    pub shown: Vec<(Tx, Count)>,
}
/// The payment as it was sent, its count, and the ledger they fit.
pub type Shown = Option<(Arc<Tx>, Count, Ledger)>;
type Ask = (TxHash, SyncSender<Shown>);
/// Of either kind waiting at once; the rest ask again.
const MAX_ASKS: usize = 512;
impl Ballots {
    pub fn ask(&mut self, tx: TxHash) -> Option<Receiver<Shown>> {
        let (answer, rx) = sync_channel(1);
        let room = self.asks.len() < MAX_ASKS;
        room.then(|| self.asks.push((tx, answer))).map(|()| rx)
    }
    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }
    pub fn show(&mut self, tx: Tx, count: Count) -> bool {
        let room = self.shown.len() < MAX_ASKS;
        if room {
            self.shown.push((tx, count));
        }
        room
    }
    /// The newest are not sorted out: a wallet that gets so many asks again.
    pub fn incoming(&self, who: &OwnerCommit, most: usize) -> Vec<TxHash> {
        self.to.get(who).into_iter().flatten().take(most).copied().collect()
    }
    pub fn made(&self, id: &NoteId) -> Option<(PaymentId, Note)> {
        self.made.get(id).cloned()
    }
    pub fn is_paid(&self, h: &TxHash) -> Option<&Arc<Tx>> {
        self.paid.iter().find(|t| t.hash() == *h)
    }
    /// Another payment that is final or waits already spends one of these.
    pub fn rival(&self, tx: &Tx) -> bool {
        let me = tx.hash();
        tx.inputs.iter().any(|i| self.spent.get(&i.note).is_some_and(|t| *t != me))
    }
    pub fn add(&mut self, tx: &Tx) {
        for i in &tx.inputs {
            self.spent.entry(i.note).or_insert_with(|| tx.hash());
        }
        if only_pays(tx) {
            let id = PaymentId::from(tx.hash());
            for n in tx.output_notes() {
                self.made.insert(n.id, (id, n));
            }
        }
    }
    /// Only what is final or still waits.
    pub fn renew(&mut self, paid: Vec<Arc<Tx>>, waiting: &[Arc<Tx>]) {
        self.made.clear();
        self.to.clear();
        self.spent.clear();
        for tx in paid.iter().filter(|t| only_pays(t)) {
            for o in &tx.outputs {
                self.to.entry(o.owner).or_default().insert(tx.hash());
            }
        }
        for tx in paid.iter().chain(waiting) {
            self.add(tx);
        }
        let waits: Vec<TxHash> = waiting.iter().map(|t| t.hash()).collect();
        self.weight.retain(|h, _| waits.contains(h));
        self.paid = paid;
    }
}

/// Payments that this member may still have to pack.
#[derive(Default)]
pub struct Packing {
    due: Vec<(u64, PaymentId)>,
}
impl Packing {
    /// Two members pack a payment at once; if it is not final after a
    /// second, two others do as well, and so on. So a silent packer costs
    /// a second and nothing is packed by all. Which ones follows from the
    /// payment alone.
    pub fn when(l: &Ledger, me: &OwnerCommit, id: &PaymentId, now: u64) -> Option<u64> {
        let list = l.records().list(l.vote_epoch())?;
        let draw = |m: &OwnerCommit| tagged_hash("vote-packer", &[&id.0 .0, &m.0]);
        let mine = draw(me);
        list.has(me).then(|| {
            let before = list.members().iter().filter(|m| draw(&m.vote_key) < mine).count();
            now.saturating_add((before as u64 / 2).saturating_mul(1_000))
        })
    }
    pub fn add(&mut self, at: u64, id: PaymentId) {
        if self.due.len() < 65_536 {
            self.due.push((at, id));
        }
    }
    pub fn take_due(&mut self, now: u64) -> Vec<PaymentId> {
        let (go, wait) = std::mem::take(&mut self.due).into_iter().partition(|d| d.0 <= now);
        self.due = wait;
        let go: Vec<(u64, PaymentId)> = go;
        go.into_iter().map(|d| d.1).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_consensus::wal::MemWal;

    fn open(e: Epoch) -> BookEntry {
        BookEntry::Vote(LogEntry::Open { epoch: e, since: 1 })
    }

    #[test]
    fn a_book_comes_back_and_a_missing_one_ends_the_key() {
        let g = GenesisHash([1; 32]);
        let (mut b, all, disk) = Book::open(MemWal::default(), g, false).unwrap();
        assert!(all.is_empty() && disk == Disk::Newest);
        b.write(&[open(1), open(2), open(3)]).unwrap();
        b.forget(2, |_| false).unwrap();
        b.write(&[open(4)]).unwrap();
        let store = b.wal.into_store();
        let (_, all, disk) = Book::open(store.clone(), g, true).unwrap();
        assert_eq!((all, disk), (vec![open(2), open(3), open(4)], Disk::Newest));
        // It had a seat and has no book, or a damaged one.
        for bad in [MemWal::default(), MemWal(store.0[..30].to_vec())] {
            let (b, _, disk) = Book::open(bad, g, true).unwrap();
            assert_eq!(disk, Disk::Restored);
            // And stays so.
            let (_, all, _) = Book::open(b.wal.into_store(), g, true).unwrap();
            assert_eq!(all, vec![BookEntry::Vote(LogEntry::Retired)]);
        }
    }

    #[test]
    fn packing_comes_due_once() {
        let mut p = Packing::default();
        let id = |n| PaymentId(bhram_core::Hash32([n; 32]));
        p.add(5, id(1));
        p.add(9, id(2));
        assert_eq!(p.take_due(5), vec![id(1)]);
        assert!(p.take_due(8).is_empty());
        assert_eq!(p.take_due(9), vec![id(2)]);
    }
}
