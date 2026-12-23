//! The step from "decided" to "stored": the only place that writes the
//! chain. A block, its certificate and every index go to disk as one
//! write, and only then does anyone see the new state.
use crate::modules;
use crate::shared::Shared;
use bhram_consensus::wal::WalStore;
use bhram_consensus::wire::Sealed;
use bhram_consensus::votes::Votes;
use bhram_consensus::{App, Stored, Tip};
use bhram_core::encoding::put_list;
use bhram_core::params::MAX_BLOCK_BYTES;
use bhram_core::*;
use std::result::Result;
use bhram_ledger::{Beside, Ledger, Parent, PayoutReason, Receipt, RecordBody, ValidatorSet};
use bhram_private::module::is_disagreement;
use bhram_store::{FinalBlock, Hash, Item};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;

/// Blocks between saved states: at most this many are run again after a
/// crash.
const CHECKPOINT_EVERY: u64 = 1_000;

pub struct NodeApp {
    pub ledger: Ledger,
    /// Payments by votes.
    pub votes: Votes,
    shared: Arc<Shared>,
    /// States after blocks already run at this height.
    ready: BTreeMap<BlockHash, (Ledger, Receipt)>,
}
impl NodeApp {
    pub fn new(shared: Arc<Shared>, votes: Votes) -> Self {
        Self {
            ledger: shared.ledger(),
            votes,
            shared,
            ready: BTreeMap::new(),
        }
    }
}

/// Everyone a note concerns, so each can find it by their own address.
fn parties(n: &Note) -> Vec<Hash> {
    let mut out = vec![n.owner.0];
    match &n.lock {
        Some(Lock::Hashlock { refund_to, .. }) => out.push(refund_to.0),
        Some(Lock::Allowance(a)) => out.push(a.spender.0),
        Some(Lock::MultiKey { members, .. }) => out.extend(members.iter().map(|m| m.0)),
        _ => {}
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Where the notes of a stored item come from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Tx,
    Reward(PayoutReason),
    /// A module paid it by itself, such as a settled offline note.
    Module,
}

/// What the store keeps about one transaction or payout, for display.
pub struct Detail {
    pub spent: Vec<Note>,
    pub created: Vec<Note>,
    pub source: Source,
}
impl Detail {
    fn to_bytes(&self) -> Vec<u8> {
        let mut o = vec![match self.source {
            Source::Tx => 0,
            Source::Reward(PayoutReason::Votes) => 1,
            Source::Reward(PayoutReason::Duty) => 2,
            Source::Module => 3,
        }];
        put_list(&mut o, &self.spent);
        put_list(&mut o, &self.created);
        o
    }
    pub fn read(b: &[u8]) -> Option<Self> {
        let mut r = Reader::new(b);
        let source = match r.u8().ok()? {
            0 => Source::Tx,
            1 => Source::Reward(PayoutReason::Votes),
            2 => Source::Reward(PayoutReason::Duty),
            3 => Source::Module,
            _ => return None,
        };
        Some(Self {
            source,
            spent: r.list(1 << 16, "notes").ok()?,
            created: r.list(1 << 16, "notes").ok()?,
        })
    }
}

/// Turn a final block and what it did into one store record.
pub fn record(
    block: &Block,
    commit: Option<&Commit>,
    receipt: &Receipt,
    before: &Ledger,
    after: &Ledger,
) -> FinalBlock {
    let h = block.header.height;
    let (old, new) = (before.validators_at(h), after.validators_at(h.saturating_add(1)));
    let mut f = FinalBlock {
        height: block.header.height,
        hash: block.hash().0,
        block: Stored::block_bytes(block, receipt.body.as_deref()),
        commit: commit.map(Encode::to_bytes),
        next_set: new.filter(|n| Some(n) != old.as_ref()).map(|n| n.to_bytes()),
        ..FinalBlock::default()
    };
    let mut push = |id: Hash, signers: &[OwnerCommit], d: Detail| {
        let i = u32::try_from(f.items.len()).unwrap_or(u32::MAX);
        // Whoever signed finds it too, also without a note in it: a new
        // owner starting a recovery pays with the old owner's note.
        let mut touched: Vec<_> = signers.iter().map(|s| (s.0, i)).collect();
        for n in &d.spent {
            for p in parties(n) {
                f.notes_spent.push((p, n.id.0));
                touched.push((p, i));
            }
        }
        for n in &d.created {
            for p in parties(n) {
                f.notes_created.push((p, n.id.0));
                touched.push((p, i));
            }
        }
        touched.sort_unstable();
        touched.dedup();
        f.touched.extend(touched);
        f.items.push(Item {
            id,
            is_tx: matches!(d.source, Source::Tx),
            detail: d.to_bytes(),
        });
    };
    for (tx, t) in block.txs.iter().zip(&receipt.txs) {
        push(
            t.hash.0,
            &tx.signer_commits(),
            Detail {
                spent: t.spent.clone(),
                created: t.created.clone(),
                source: Source::Tx,
            },
        );
    }
    // What the record booked, numbered after the block's own.
    for t in &receipt.paid {
        push(
            t.hash.0,
            &[],
            Detail {
                spent: t.spent.clone(),
                created: t.created.clone(),
                source: Source::Tx,
            },
        );
    }
    for p in receipt.epoch.iter().flat_map(|e| &e.payouts) {
        push(
            p.note.id.0,
            &[],
            Detail {
                spent: vec![],
                created: vec![p.note.clone()],
                source: Source::Reward(p.reason),
            },
        );
    }
    for n in &receipt.module_notes {
        push(
            n.id.0,
            &[],
            Detail {
                spent: vec![],
                created: vec![n.clone()],
                source: Source::Module,
            },
        );
    }
    f
}

impl App for NodeApp {
    fn genesis_hash(&self) -> GenesisHash {
        self.ledger.genesis_hash()
    }
    fn tip(&self) -> Tip {
        Tip {
            height: self.ledger.height(),
            hash: self.ledger.tip(),
            time_ms: self.ledger.time_ms(),
        }
    }
    fn validators_at(&self, height: u64) -> Option<Arc<ValidatorSet>> {
        self.ledger.validators_at(height)
    }
    fn has_work(&self) -> bool {
        self.shared.pool().has_public() || self.votes.has_work(&self.ledger)
    }
    fn leader_chain(&self, who: &OwnerCommit) -> Option<LeaderChain> {
        self.ledger.leader_chain(who)
    }
    fn propose(
        &mut self,
        proposer: OwnerCommit,
        reveal: Hash32,
        time_ms: u64,
    ) -> Result<Option<Sealed>, String> {
        let last = match self.ledger.height() {
            0 => None,
            h => match self.stored(h).ok_or("the last block is missing")?.commit {
                Some(c) => Some(c),
                // Stopped in the middle of a run from a peer; the next
                // block brings the commit.
                None => return Ok(None),
            },
        };
        let (kept, sigs) = last.map(|c| c.split()).unzip();
        let others = self.shared.pool().candidates(MAX_BLOCK_BYTES);
        let (beside, candidates) = self.votes.for_leader(&self.ledger, time_ms, others);
        let (block, refused) = self
            .ledger
            .build_block(time_ms, proposer, reveal, kept, &candidates, &beside)
            .map_err(|e| e.to_string())?;
        for (hash, why) in refused {
            // Some only did not fit this block (a per-block limit): they
            // stay. Those that fail on their own are refused for good.
            let alone = candidates.iter().find(|t| t.hash() == hash);
            if let Some(t) = alone.filter(|_| is_disagreement(&why)) {
                self.shared.dispute(t);
            }
            if alone.is_none_or(|t| self.ledger.check_tx(t).is_err()) {
                self.shared.refuse(&hash, why.to_string());
            }
        }
        Ok(block.map(|block| Sealed { block, sigs }))
    }
    fn body(&self, block: &BlockHash) -> Option<Arc<RecordBody>> {
        self.ready.get(block)?.1.body.clone()
    }
    fn check(&mut self, block: &Block, parent: Parent<'_>, body: Option<Arc<RecordBody>>) -> bool {
        let id = block.hash();
        if self.ready.contains_key(&id) {
            return true;
        }
        let known = match parent {
            Parent::Signed(_) => self.votes.beside(&self.ledger, block),
            Parent::Proven => Some(Beside {
                body,
                ..Beside::default()
            }),
        };
        let Some(beside) = known else {
            tracing::info!(height = block.header.height, "not all of what this block rests on is here");
            return false;
        };
        match self.ledger.after_block(block, parent, &beside) {
            Ok(next) => {
                while self.ready.len() >= 8 {
                    self.ready.pop_first();
                }
                self.ready.insert(id, next);
                true
            }
            Err(e) => {
                tracing::info!(height = block.header.height, error = %e, "proposed block refused");
                if is_disagreement(&e) {
                    let differs = |t: &&Tx| self.ledger.check_tx(t).is_err_and(|e| is_disagreement(&e));
                    for tx in block.txs.iter().filter(differs) {
                        self.shared.dispute(tx);
                    }
                }
                false
            }
        }
    }
    fn commit(&mut self, block: &Block, commit: Option<&Commit>) -> Result<(), String> {
        let (next, receipt) = self
            .ready
            .remove(&block.hash())
            .ok_or("a final block that was not checked")?;
        let mut f = record(block, commit, &receipt, &self.ledger, &next);
        f.index = modules::index(&self.shared.store, block, &next).map_err(|e| e.to_string())?;
        if next.height().is_multiple_of(CHECKPOINT_EVERY) {
            f.checkpoint = Some(next.snapshot());
        }
        self.shared.store.append(&f).map_err(|e| {
            self.shared.storage_failed(&e);
            e.to_string()
        })?;
        self.ledger = next;
        self.ready.clear();
        if let Some(bytes) = block.record.as_ref().and_then(|n| self.votes.left_out(n)) {
            tracing::warn!("this validator's report was left out of the record; showing it now");
            self.free(Payload::LateReport(bytes));
        }
        self.votes.on_block(&self.ledger, block.record.is_some());
        self.shared.became_final(block, &receipt, &self.ledger);
        self.shared.feed.finished(block, commit.map(|c| c.round));
        Ok(())
    }
    fn stored(&self, height: u64) -> Option<Stored> {
        let b = self.shared.store.block(height).ok()??;
        let (block, body) = Stored::read(&b.block).ok()?;
        Some(Stored {
            block: Arc::new(block),
            body,
            commit: match b.commit {
                Some(c) => Some(Commit::from_bytes(&c).ok()?),
                None => None,
            },
        })
    }
    fn evidence(&mut self, a: Vote, b: Vote) {
        let Ok(payload) = Payload::evidence(a, b) else {
            return;
        };
        if self.free(payload) {
            tracing::warn!("a validator voted twice; the proof goes into the next block");
        }
    }
}
impl NodeApp {
    /// A proof that needs no signature and no fee, for the next block.
    pub fn free(&self, payload: Payload) -> bool {
        let g = self.ledger.genesis_hash();
        let tx = Tx::new(g, payload, vec![], vec![], Amount::ZERO, 0);
        if self.ledger.check_tx(&tx).is_err() {
            return false;
        }
        let raw = tx.to_bytes();
        let _ = self.shared.pool().add(tx, false);
        let _ = self.shared.net().map(|n| n.broadcast_tx(&raw));
        true
    }
}

/// The vote log on disk.
pub struct WalFile {
    path: PathBuf,
    file: Option<std::fs::File>,
    disk: Box<dyn Disk>,
}
/// What the vote log asks about the disk it lies on.
pub trait Disk: Send {
    fn room(&self) -> bool;
    /// It is full: the node waits for space instead of giving up.
    fn full(&self);
}
impl Disk for Arc<Shared> {
    fn room(&self) -> bool {
        self.store.has_space_for_votes()
    }
    fn full(&self) {
        self.storage_failed(&bhram_store::StoreError::DiskFull);
    }
}
impl WalFile {
    pub fn new(path: PathBuf, disk: Box<dyn Disk>) -> Self {
        Self { path, file: None, disk }
    }
    /// A full disk is told apart from a broken one.
    fn told<T>(&self, r: io::Result<T>) -> io::Result<T> {
        if let Err(e) = &r {
            if matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) {
                self.disk.full();
            }
        }
        r
    }
    fn open(&mut self) -> io::Result<&mut std::fs::File> {
        if self.file.is_none() {
            let f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?;
            sync_dir(&self.path);
            self.file = Some(f);
        }
        self.file.as_mut().ok_or(io::ErrorKind::NotFound.into())
    }
}
/// Make a new or renamed file survive power loss. Windows does this by
/// itself and has no such call.
fn sync_dir(path: &std::path::Path) {
    #[cfg(unix)]
    if let Some(d) = path.parent().and_then(|d| std::fs::File::open(d).ok()) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}
impl WalStore for WalFile {
    fn read(&mut self) -> io::Result<Vec<u8>> {
        match std::fs::read(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
            r => r,
        }
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        let r = if self.disk.room() {
            self.open().and_then(|f| f.write_all(bytes))
        } else {
            Err(io::ErrorKind::StorageFull.into())
        };
        self.told(r)
    }
    fn sync(&mut self) -> io::Result<()> {
        let r = self.open().and_then(|f| f.sync_data());
        self.told(r)
    }
    fn replace(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file = None;
        self.told(bhram_net::write_atomic(&self.path, bytes))?;
        sync_dir(&self.path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_ledger::{testkit, Genesis, GenesisValidator};
    use bhram_store::{Options, Sizes, Store, COMMIT_EVERY};

    /// Blocks of `n` validators, each with `payments` ordinary payments,
    /// stored as the node stores them. Bytes per block, before and after
    /// old certificates are dropped.
    fn weigh(n: u8, payments: usize) -> (Sizes, Sizes) {
        const BLOCKS: u64 = 2 * COMMIT_EVERY + 1;
        let key = |k: u8, role| Arc::new(KeyPair::from_seed(&[k; 32], role).unwrap());
        let keys: Vec<_> = (1..=n).map(|k| key(k, KeyRole::Validator)).collect();
        let chain = keys[0].leader_chain(0, 1);
        let g = Genesis {
            time_ms: 1_800_000_000_000,
            epoch_ms: 3_600_000,
            validators: keys
                .iter()
                .map(|k| GenesisValidator {
                    keys: k.public().clone(),
                    // Only the first one leads here.
                    chain: match k.commit() == keys[0].commit() {
                        true => *chain.public(),
                        false => LeaderChain { end: Hash32(k.commit().0), ..*chain.public() },
                    },
                    owner: k.commit(),
                })
                .collect(),
            modules: modules::versions(),
        };
        let id = g.hash();
        let dir = tempfile::tempdir().unwrap();
        let opts = Options { reserve_bytes: 0, ..Options::default() };
        let store = Store::open(dir.path(), NETWORK_ID, id.0, opts).unwrap();
        let mut l = modules::new_ledger(&g).unwrap();
        let people: Vec<_> =
            (0..payments.max(1) as u8).map(|k| key(200 + k, KeyRole::Wallet)).collect();
        let mut last: Option<Commit> = None;
        let amt = |m| Amount::from_micro(m).unwrap();
        for h in 1..=BLOCKS {
            let txs: Vec<Tx> = people
                .iter()
                .take(payments)
                .map(|p| {
                    let mut tx = match l.notes_of(&p.commit()).first() {
                        None => {
                            let gift = Payload::Faucet { to: p.commit(), amount: amt(50_000_000), nonce: 0 };
                            Tx::new(id, gift, vec![], vec![], Amount::ZERO, 0)
                        }
                        // To a stranger, with change: the usual shape.
                        Some(n) => {
                            let out = |v, owner| TxOut { value: amt(v), owner, lock: None };
                            let fee = bhram_core::params::MIN_FEE_MICRO;
                            let change = n.value.micro() - 1_000 - fee;
                            let outs = vec![out(1_000, OwnerCommit([h as u8; 32])), out(change, p.commit())];
                            let input = TxIn { note: n.id, unlock: Unlock::Key };
                            Tx::new(id, Payload::Transfer, vec![input], outs, amt(fee), 0)
                        }
                    };
                    testkit::date(&l, &mut tx);
                    tx.sign(p).unwrap();
                    tx
                })
                .collect();
            let gap = if payments == 0 { bhram_core::params::HEARTBEAT_MS } else { 1_000 };
            let time = l.time_ms().max(g.time_ms) + gap;
            let kept = last.as_ref().map(|c| c.split().0);
            let reveal = chain.reveal(h).unwrap();
            let mut beside = Beside::default();
            if time >= l.epoch_ends_ms() {
                beside = testkit::close(&l, &keys, &[]);
                let (_, body) = l.plan_record(&beside).unwrap();
                beside.body = Some(Arc::new(body));
            }
            beside.counts = testkit::counts(&l, &keys, &txs);
            let (b, refused) = l.build_block(time, keys[0].commit(), reveal, kept, &txs, &beside).unwrap();
            assert!(refused.is_empty(), "{refused:?}");
            let b = b.unwrap();
            assert_eq!(b.txs.len(), payments);
            let quorum = usize::from(n) * 2 / 3 + 1;
            let votes = keys.iter().take(quorum).map(|k| {
                Vote::sign(k, &id, VoteKind::Precommit, h, 0, Some(b.hash()), None).unwrap()
            });
            let c = Commit::from_votes(h, 0, b.hash(), votes).unwrap();
            let (next, receipt) = l.after_block(&b, Parent::Proven, &beside).unwrap();
            store.append(&record(&b, Some(&c), &receipt, &l, &next)).unwrap();
            (l, last) = (next, Some(c));
        }
        let before = store.sizes().unwrap();
        store.prune_commits(BLOCKS, MAX_BLOCK_BYTES / 2).unwrap();
        (before, store.sizes().unwrap())
    }

    /// A settled offline note comes in no transaction; its owner has to
    /// find it all the same.
    #[test]
    fn what_a_module_pays_by_itself_is_listed() {
        let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
        let chain = k.leader_chain(0, 1);
        let g = Genesis {
            time_ms: 1_800_000_000_000,
            epoch_ms: 3_600_000,
            validators: vec![GenesisValidator {
                keys: k.public().clone(),
                chain: *chain.public(),
                owner: k.commit(),
            }],
            modules: modules::versions(),
        };
        let l = modules::new_ledger(&g).unwrap();
        let time = l.time_ms() + bhram_core::params::HEARTBEAT_MS;
        let reveal = chain.reveal(1).unwrap();
        let (b, _) = l.build_block(time, k.commit(), reveal, None, &[], &Beside::default()).unwrap();
        let b = b.unwrap();
        let (next, mut receipt) = l.after_block(&b, Parent::Proven, &Beside::default()).unwrap();
        let who = KeyPair::from_seed(&[9; 32], KeyRole::Wallet).unwrap().commit();
        let paid = Note {
            id: NoteId([7; 32]),
            value: Amount::from_micro(10).unwrap(),
            owner: who,
            lock: None,
        };
        receipt.module_notes = vec![paid.clone()];
        let dir = tempfile::tempdir().unwrap();
        let opts = Options { reserve_bytes: 0, ..Options::default() };
        let store = Store::open(dir.path(), NETWORK_ID, g.hash().0, opts).unwrap();
        store.append(&record(&b, None, &receipt, &l, &next)).unwrap();
        let notes = store.owned(&who.0, None, 10).unwrap();
        assert_eq!(notes, vec![paid.id.0]);
        let row = store.history(&who.0, None, 10).unwrap().remove(0);
        assert_eq!((row.height, row.id), (1, paid.id.0));
        let d = Detail::read(&store.item(1, row.index).unwrap().unwrap()).unwrap();
        assert!(d.source == Source::Module && d.created == vec![paid]);
    }

    /// The log stops while the disk still has room for the rest of the
    /// node, says why, and is whole when there is space again.
    #[test]
    fn a_full_disk_stops_the_vote_log_before_the_last_byte() {
        use std::sync::atomic::{AtomicBool, Ordering};
        #[derive(Clone, Default)]
        struct Fake(Arc<(AtomicBool, AtomicBool)>);
        impl Disk for Fake {
            fn room(&self) -> bool {
                !self.0 .0.load(Ordering::SeqCst)
            }
            fn full(&self) {
                self.0 .1.store(true, Ordering::SeqCst);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let d = Fake::default();
        let mut w = WalFile::new(dir.path().join("votes.log"), Box::new(d.clone()));
        w.replace(b"head").unwrap();
        w.append(b"one").unwrap();
        d.0 .0.store(true, Ordering::SeqCst);
        assert_eq!(w.append(b"two").unwrap_err().kind(), io::ErrorKind::StorageFull);
        assert!(d.0 .1.load(Ordering::SeqCst), "the node knows that it is the disk");
        d.0 .0.store(false, Ordering::SeqCst);
        w.append(b"three").unwrap();
        w.sync().unwrap();
        assert_eq!(w.read().unwrap(), b"headonethree");
    }

    /// `cargo test -p bhram-node size_per_day -- --nocapture`
    #[test]
    fn size_per_day() {
        const MIB: f64 = 1024.0 * 1024.0;
        for (n, payments, per_day, what) in [
            (7u8, 0usize, 1_440.0, "nobody pays, a block a minute"),
            (7, 1, 86_400.0, "one payment every second"),
            (7, 10, 86_400.0, "ten payments every second"),
            (100, 1, 86_400.0, "one payment every second"),
        ] {
            let (all, kept) = weigh(n, payments);
            let blocks = (2 * COMMIT_EVERY + 1) as f64;
            let day = |bytes: u64| bytes as f64 / blocks * per_day / MIB;
            println!(
                "{n} validators, {what}: blocks {:.0} MiB a day, lists {:.0}, certificates {:.0} \
                 at first and {:.0} once old",
                day(all.blocks), day(all.indexes), day(all.commits), day(kept.commits)
            );
            assert!(kept.commits < all.commits / 10, "{all:?} {kept:?}");
            assert_eq!(kept.blocks, all.blocks);
        }
    }
}
