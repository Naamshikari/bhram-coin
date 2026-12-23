//! What this node sees happening, for the app on the same computer: the
//! way of a payment through the network as it really was, not as an
//! animation imagines it.
//!
//! In memory only. Which payments were handed in here is exactly what
//! the quiet first leg hides from others, so it is never logged, never
//! stored and never given to anyone but a private API.
use bhram_core::{Block, BlockHash, OwnerCommit, TxHash, Vote, VoteKind};
use bhram_ledger::ValidatorSet;
use bhram_rpc::{Event, EventKind, Events, Micro};
use lru::LruCache;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::num::NonZeroUsize;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use tokio::sync::watch;

const KEEP: usize = 2_000;
const OWN: usize = 1_000;
/// Votes counted at one height. A cheater can vote in any round it
/// likes; this many are enough for ten honest ones.
const MOST_VOTES: usize = 2 * 10 * bhram_core::params::MAX_VALIDATORS;

/// A payment handed in here.
struct Own {
    since: Instant,
    /// Every peer was told, not only the first on the quiet leg.
    told: bool,
}
/// A final block, before anybody was told.
struct Done {
    height: u64,
    txs: Vec<TxHash>,
    what: EventKind,
}
struct Inner {
    /// Number of the first event since the start: the time of the start,
    /// so that numbers go on growing over restarts.
    first: u64,
    /// Number of the next event.
    next: u64,
    ring: VecDeque<Event>,
    own: LruCache<TxHash, Own>,
    /// Blocks that became final, not told yet; see `settle`.
    done: Vec<Done>,
    /// Votes of the height being decided.
    height: u64,
    round: u32,
    seen: HashSet<(u32, bool, OwnerCommit)>,
    sums: BTreeMap<(u32, bool, BlockHash), u64>,
    passed: HashSet<(u32, bool)>,
}
pub struct Feed {
    /// Off on a public node: then nothing is even remembered.
    on: bool,
    inner: Mutex<Inner>,
    /// Number of the newest event; the largest number when closing.
    last: watch::Sender<u64>,
}

fn name(prevote: bool) -> String {
    if prevote { "prevote" } else { "precommit" }.into()
}

impl Feed {
    pub fn new(on: bool) -> Self {
        let first = crate::api::now_ms().max(1);
        Self {
            on,
            inner: Mutex::new(Inner {
                first,
                next: first,
                ring: VecDeque::new(),
                own: LruCache::new(NonZeroUsize::new(OWN).unwrap_or(NonZeroUsize::MIN)),
                done: Vec::new(),
                height: 0,
                round: 0,
                seen: HashSet::new(),
                sums: BTreeMap::new(),
                passed: HashSet::new(),
            }),
            last: watch::Sender::new(0),
        }
    }
    fn lock(&self) -> Option<MutexGuard<'_, Inner>> {
        self.on
            .then(|| self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn on(&self) -> bool {
        self.on
    }
    pub fn last(&self) -> watch::Receiver<u64> {
        self.last.subscribe()
    }
    /// Let go everyone who waits.
    pub fn close(&self) {
        self.last.send_replace(u64::MAX);
    }
    fn told(&self, i: &Inner) {
        self.last.send_if_modified(|n| {
            let newest = i.next.saturating_sub(1);
            let news = newest > *n;
            *n = newest.max(*n);
            news
        });
    }

    /// Handed in through this node's API.
    pub fn own(&self, tx: TxHash) {
        if let Some(mut i) = self.lock() {
            if !i.own.contains(&tx) {
                i.own.put(tx, Own { since: Instant::now(), told: false });
            }
        }
    }
    /// `peers` of them took it into their queue just now.
    pub fn handed(&self, tx: TxHash, peers: usize, quiet: bool) {
        let Some(mut i) = self.lock() else { return };
        let Some(own) = i.own.get_mut(&tx).filter(|_| peers > 0) else {
            return;
        };
        own.told |= !quiet;
        i.push(EventKind::TxHanded {
            tx: tx.to_string(),
            peers: u32::try_from(peers).unwrap_or(u32::MAX),
            quiet,
        });
        self.told(&i);
    }
    /// A repeat, in case something was lost. Worth showing only if no
    /// peer had been told: nobody was connected then.
    pub fn handed_again(&self, tx: TxHash, peers: usize) {
        let waits = self.lock().is_some_and(|i| i.own.peek(&tx).is_some_and(|o| !o.told));
        if waits {
            self.handed(tx, peers, false);
        }
    }
    /// Another peer brought it.
    pub fn came_back(&self, tx: TxHash) {
        let Some(mut i) = self.lock() else { return };
        if i.own.contains(&tx) {
            i.push(EventKind::TxSeenBack { tx: tx.to_string() });
            self.told(&i);
        }
    }

    /// Final by votes, in no block yet.
    pub fn paid(&self, tx: TxHash) {
        let Some(mut i) = self.lock() else { return };
        if let Some(own) = i.own.pop(&tx) {
            i.push(EventKind::TxPaid {
                tx: tx.to_string(),
                took_ms: u64::try_from(own.since.elapsed().as_millis()).unwrap_or(u64::MAX),
            });
            self.told(&i);
        }
    }

    /// A proposal whose signature is good.
    pub fn proposed(&self, v: &Vote, block: &Block) {
        let Some(mut i) = self.lock() else { return };
        i.at(v.height);
        let txs = i.own_in(block);
        i.push(EventKind::Proposed {
            height: v.height,
            round: v.round,
            proposer: v.validator.to_string(),
            block: block.hash().to_string(),
            txs,
        });
        self.told(&i);
    }

    /// A vote whose signature is good. `set` decides its height.
    pub fn vote(&self, v: &Vote, set: &ValidatorSet) {
        let prevote = match v.kind {
            VoteKind::Prevote => true,
            VoteKind::Precommit => false,
            VoteKind::Proposal => return,
        };
        let (Some(mut i), Some(m)) = (self.lock(), set.get(&v.validator)) else {
            return;
        };
        i.at(v.height);
        if v.height != i.height
            || i.seen.len() >= MOST_VOTES
            || !i.seen.insert((v.round, prevote, v.validator))
        {
            return;
        }
        i.push(EventKind::Vote {
            height: v.height,
            round: v.round,
            step: name(prevote),
            validator: v.validator.to_string(),
            weight: Micro(m.weight),
            block: v.block.map(|b| b.to_string()),
        });
        // Two thirds for "no block" only end a round.
        if let Some(b) = v.block {
            let sum = i.sums.entry((v.round, prevote, b)).or_insert(0);
            *sum = sum.saturating_add(m.weight);
            let weight = *sum;
            if weight >= set.quorum() && i.passed.insert((v.round, prevote)) {
                i.push(EventKind::Quorum {
                    height: v.height,
                    round: v.round,
                    step: name(prevote),
                    weight: Micro(weight),
                    needed: Micro(set.quorum()),
                    total: Micro(set.total()),
                });
            }
        }
        self.told(&i);
    }

    /// Where this node itself stands; not what a single vote claims.
    pub fn round(&self, height: u64, round: u32) {
        let Some(mut i) = self.lock() else { return };
        i.at(height);
        if height == i.height && round > i.round {
            for round in i.round..round.min(i.round.saturating_add(10)) {
                i.push(EventKind::RoundFailed { height, round });
            }
            i.round = round;
            self.told(&i);
        }
    }

    /// Kept until `settle`. A block is applied inside the voting engine,
    /// before the messages that led to it come out of it. A validator that
    /// is alone proposes, votes and finishes in one step: told at once,
    /// the end would come before the beginning.
    pub fn finished(&self, block: &Block, round: Option<u32>) {
        let Some(mut i) = self.lock() else { return };
        // Of the one that waited longest. They stay known: a proposal of
        // this block may still be told.
        let mine: Vec<(TxHash, Instant)> = block
            .txs
            .iter()
            .filter_map(|t| i.own.peek(&t.hash()).map(|o| (t.hash(), o.since)))
            .collect();
        let took_ms = mine
            .iter()
            .map(|m| m.1)
            .min()
            .and_then(|t| u64::try_from(t.elapsed().as_millis()).ok());
        i.done.push(Done {
            height: block.header.height,
            txs: mine.iter().map(|m| m.0).collect(),
            what: EventKind::Final {
                height: block.header.height,
                round,
                block: block.hash().to_string(),
                txs: mine.iter().map(|m| m.0.to_string()).collect(),
                took_ms,
            },
        });
    }
    /// Tell of the blocks up to this height that are final.
    pub fn settle(&self, height: u64) {
        let Some(mut i) = self.lock() else { return };
        let n = i.done.iter().take_while(|d| d.height <= height).count();
        if n == 0 {
            return;
        }
        for d in i.done.drain(..n).collect::<Vec<_>>() {
            for t in &d.txs {
                i.own.pop(t);
            }
            i.push(d.what);
        }
        self.told(&i);
    }
    /// `inbound` for one that came, `None` for one that left.
    pub fn peer(&self, id: String, inbound: Option<bool>) {
        let Some(mut i) = self.lock() else { return };
        i.push(match inbound {
            Some(inbound) => EventKind::PeerJoined { id, inbound },
            None => EventKind::PeerLeft { id },
        });
        self.told(&i);
    }

    /// Everything after number `after`. `None` on a public node.
    pub fn read(&self, after: u64) -> Option<Events> {
        let i = self.lock()?;
        // 0 asks for everything there is. A number that was not given
        // yet comes from before the clock was put back.
        let ahead = after >= i.next;
        let from = if ahead || after == 0 { i.first.saturating_sub(1) } else { after };
        let oldest = i.ring.front().map_or(i.next, |e| e.seq);
        Some(Events {
            next: i.next.saturating_sub(1),
            gap: ahead || oldest > from.saturating_add(1),
            events: i.ring.iter().filter(|e| e.seq > from).cloned().collect(),
        })
    }
}

impl Inner {
    fn push(&mut self, what: EventKind) {
        let e = Event {
            seq: self.next,
            ms: crate::api::now_ms(),
            what,
        };
        self.next = self.next.saturating_add(1);
        if self.ring.len() >= KEEP {
            self.ring.pop_front();
        }
        self.ring.push_back(e);
    }
    fn at(&mut self, height: u64) {
        if height > self.height {
            self.height = height;
            self.round = 0;
            self.seen.clear();
            self.sums.clear();
            self.passed.clear();
        }
    }
    fn own_in(&self, block: &Block) -> Vec<String> {
        let ids = block.txs.iter().map(|t| t.hash());
        ids.filter(|h| self.own.contains(h)).map(|h| h.to_string()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_core::*;
    use bhram_ledger::{Genesis, GenesisValidator};

    fn kinds(f: &Feed, after: u64) -> Vec<EventKind> {
        f.read(after).unwrap().events.into_iter().map(|e| e.what).collect()
    }

    #[test]
    fn only_own_payments_are_named_and_a_public_node_keeps_nothing() {
        let f = Feed::new(true);
        let (mine, other) = (TxHash([1; 32]), TxHash([2; 32]));
        f.own(mine);
        f.handed(other, 3, false);
        f.came_back(other);
        f.handed(mine, 0, false);
        assert!(kinds(&f, 0).is_empty());
        // Offline at first; the first repeat that reaches someone counts.
        f.handed_again(mine, 0);
        f.handed_again(mine, 2);
        f.handed_again(mine, 2);
        f.came_back(mine);
        let tx = mine.to_string();
        assert_eq!(
            kinds(&f, 0),
            [
                EventKind::TxHanded { tx: tx.clone(), peers: 2, quiet: false },
                EventKind::TxSeenBack { tx },
            ]
        );
        let f = Feed::new(false);
        f.own(mine);
        f.handed(mine, 1, true);
        assert_eq!(f.read(0), None);
    }

    #[test]
    fn numbers_go_on_and_gaps_are_admitted() {
        let f = Feed::new(true);
        let first = f.read(0).unwrap();
        assert!(!first.gap && first.events.is_empty());
        let mut news = f.last();
        f.peer("a".into(), Some(true));
        assert!(*news.borrow_and_update() > first.next);
        let r = f.read(first.next).unwrap();
        assert!(!r.gap && r.events.len() == 1 && r.next == first.next + 1);
        assert!(f.read(r.next).unwrap().events.is_empty());
        assert!(f.read(r.next + 1).unwrap().gap, "never given");
        assert!(f.read(first.next - 1).unwrap().gap, "from before the start");
        for _ in 0..KEEP {
            f.peer("a".into(), None);
        }
        let r = f.read(first.next).unwrap();
        assert!(r.gap && r.events.len() == KEEP);
        assert!(f.read(0).unwrap().gap);
    }

    /// Four equal validators: three votes for one block are enough.
    #[test]
    fn votes_count_once_and_two_thirds_are_told_once() {
        let keys: Vec<_> =
            (1..=4u8).map(|k| KeyPair::from_seed(&[k; 32], KeyRole::Validator).unwrap()).collect();
        let g = Genesis {
            time_ms: 1_800_000_000_000,
            epoch_ms: 3_600_000,
            validators: keys
                .iter()
                .map(|k| GenesisValidator {
                    keys: k.public().clone(),
                    chain: LeaderChain { number: 0, first_height: 1, end: Hash32(k.commit().0) },
                    owner: k.commit(),
                })
                .collect(),
            modules: crate::modules::versions(),
        };
        let set = crate::modules::new_ledger(&g).unwrap().validators_at(1).unwrap();
        let vote = |k: usize, kind, round, block| {
            Vote::sign(&keys[k], &g.hash(), kind, 1, round, block, None).unwrap()
        };
        let block = Some(BlockHash([9; 32]));
        let f = Feed::new(true);
        f.round(1, 0);
        for k in [0, 1, 1, 2, 3] {
            f.vote(&vote(k, VoteKind::Prevote, 0, block), &set);
        }
        for k in 0..4 {
            f.vote(&vote(k, VoteKind::Precommit, 0, None), &set);
        }
        f.round(1, 1);
        f.round(1, 1);
        let seen = kinds(&f, 0);
        let votes = seen.iter().filter(|e| matches!(e, EventKind::Vote { .. })).count();
        assert_eq!(votes, 8);
        assert!(matches!(&seen[3], EventKind::Quorum { step, weight, needed, .. }
            if step == "prevote" && weight >= needed));
        let told = seen.iter().filter(|e| matches!(e, EventKind::Quorum { .. })).count();
        assert_eq!(told, 1, "votes for no block decide nothing");
        assert_eq!(seen.last(), Some(&EventKind::RoundFailed { height: 1, round: 0 }));
        assert_eq!(seen.len(), 10);
        // The next height starts fresh; the past one is over.
        f.round(2, 0);
        f.vote(&vote(0, VoteKind::Prevote, 5, block), &set);
        assert_eq!(kinds(&f, 0).len(), 10);
    }

    /// A validator that is alone proposes, votes and finishes in one step
    /// of its engine: the block is applied before its proposal is told.
    #[test]
    fn the_end_is_told_after_what_led_to_it() {
        let kp = KeyPair::from_seed(&[5; 32], KeyRole::Validator).unwrap();
        let gift = Payload::Faucet { to: kp.commit(), amount: Amount::from_micro(5).unwrap(), nonce: 0 };
        let tx = Tx::new(GenesisHash([1; 32]), gift, vec![], vec![], Amount::ZERO, 0);
        let h = Hash32([0; 32]);
        let header = BlockHeader {
            genesis: GenesisHash([1; 32]), height: 1, parent: BlockHash([0; 32]), time_ms: 1, proposer: kp.commit(),
            body: h, tx_root: h, state_root: h, next_validators: h, reveal: h,
        };
        let block = Block { header, parent_commit: None, record: None, txs: vec![tx.clone()] };
        let id = tx.hash().to_string();
        let v = Vote::sign(&kp, &GenesisHash([1; 32]), VoteKind::Proposal, 1, 0, Some(block.hash()), None).unwrap();
        let f = Feed::new(true);
        f.own(tx.hash());
        f.finished(&block, Some(0));
        assert!(kinds(&f, 0).is_empty());
        f.proposed(&v, &block);
        f.settle(0);
        assert_eq!(kinds(&f, 0).len(), 1);
        f.settle(1);
        f.settle(1);
        let seen = kinds(&f, 0);
        assert_eq!(seen.len(), 2);
        assert!(matches!(&seen[0], EventKind::Proposed { txs, .. } if *txs == [id.clone()]));
        assert!(matches!(&seen[1], EventKind::Final { txs, took_ms: Some(_), .. } if *txs == [id]));
        // Final is the end: what comes back later is no news.
        f.came_back(tx.hash());
        assert_eq!(kinds(&f, 0).len(), 2);
    }
}
