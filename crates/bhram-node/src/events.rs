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
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const KEEP: usize = 2_000;
const OWN: usize = 1_000;
/// Votes counted at one height. A cheater can vote in any round it
/// likes; this many are enough for ten honest ones.
const MOST_VOTES: usize = 2 * 10 * bhram_core::params::MAX_VALIDATORS;

struct Inner {
    /// Number of the next event, from 1.
    next: u64,
    ring: VecDeque<Event>,
    own: LruCache<TxHash, Instant>,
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
    news: Condvar,
}

fn name(prevote: bool) -> String {
    if prevote { "prevote" } else { "precommit" }.into()
}

impl Feed {
    pub fn new(on: bool) -> Self {
        Self {
            on,
            inner: Mutex::new(Inner {
                next: 1,
                ring: VecDeque::new(),
                own: LruCache::new(NonZeroUsize::new(OWN).unwrap_or(NonZeroUsize::MIN)),
                height: 0,
                round: 0,
                seen: HashSet::new(),
                sums: BTreeMap::new(),
                passed: HashSet::new(),
            }),
            news: Condvar::new(),
        }
    }
    fn lock(&self) -> Option<MutexGuard<'_, Inner>> {
        self.on
            .then(|| self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Handed in through this node's API.
    pub fn own(&self, tx: TxHash) {
        if let Some(mut i) = self.lock() {
            if !i.own.contains(&tx) {
                i.own.put(tx, Instant::now());
            }
        }
    }
    /// `peers` of them took it into their queue just now.
    pub fn handed(&self, tx: TxHash, peers: usize, quiet: bool) {
        let Some(mut i) = self.lock() else { return };
        if peers > 0 && i.own.contains(&tx) {
            i.push(EventKind::TxHanded {
                tx: tx.to_string(),
                peers: u32::try_from(peers).unwrap_or(u32::MAX),
                quiet,
            });
            self.news.notify_all();
        }
    }
    /// Another peer brought it.
    pub fn came_back(&self, tx: TxHash) {
        let Some(mut i) = self.lock() else { return };
        if i.own.contains(&tx) {
            i.push(EventKind::TxSeenBack { tx: tx.to_string() });
            self.news.notify_all();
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
        self.news.notify_all();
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
        self.news.notify_all();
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
            self.news.notify_all();
        }
    }

    pub fn finished(&self, block: &Block, round: Option<u32>) {
        let Some(mut i) = self.lock() else { return };
        let txs = i.own_in(block);
        // Of the one that waited longest.
        let waited: Vec<Instant> =
            block.txs.iter().filter_map(|t| i.own.pop(&t.hash())).collect();
        let took_ms = waited
            .iter()
            .min()
            .and_then(|t| u64::try_from(t.elapsed().as_millis()).ok());
        i.push(EventKind::Final {
            height: block.header.height,
            round,
            block: block.hash().to_string(),
            txs,
            took_ms,
        });
        self.news.notify_all();
    }
    /// `inbound` for one that came, `None` for one that left.
    pub fn peer(&self, id: String, inbound: Option<bool>) {
        let Some(mut i) = self.lock() else { return };
        i.push(match inbound {
            Some(inbound) => EventKind::PeerJoined { id, inbound },
            None => EventKind::PeerLeft { id },
        });
        self.news.notify_all();
    }

    /// Everything after number `after`; waits up to `wait` for the first.
    /// `None` on a public node.
    pub fn read(&self, after: u64, wait: Duration) -> Option<Events> {
        let end = Instant::now().checked_add(wait);
        let mut i = self.lock()?;
        loop {
            // A number from before a restart: from the beginning.
            let from = if after >= i.next { 0 } else { after };
            let oldest = i.ring.front().map_or(i.next, |e| e.seq);
            let events: Vec<Event> = i.ring.iter().filter(|e| e.seq > from).cloned().collect();
            let left = end.map_or(Duration::ZERO, |e| e.saturating_duration_since(Instant::now()));
            if !events.is_empty() || left.is_zero() {
                return Some(Events {
                    next: i.next.saturating_sub(1),
                    gap: from != after || oldest > from.saturating_add(1),
                    events,
                });
            }
            i = self
                .news
                .wait_timeout(i, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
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
