//! The quiet first leg of a payment (Dandelion++).
//!
//! If a node shouted its own payment to everyone, whoever heard it first
//! would know its address. So a payment first walks from node to node,
//! each telling exactly one other, and is told to everyone only after a
//! few steps by a node that has nothing to do with it.
//!
//! For ten minutes at a time a node picks two outbound peers and decides
//! once whether it ends walks. Everyone who holds a walking payment also
//! starts a clock: if it was not told to everyone in time, that node
//! does it, so a peer that swallows payments only causes a delay.
//!
//! Limits: an observer that runs many of our peers still learns
//! something, and the peer we hand the payment to knows our address. Hiding
//! that too needs a carrier that hides addresses (see `link.rs`).
use crate::addr::PeerId;
use bytes::Bytes;
use lru::LruCache;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use tokio::time::{Duration, Instant};

const EPOCH: Duration = Duration::from_secs(600);
/// Chance that a node ends the walks that reach it, in percent.
const ENDS_WALKS: u32 = 10;
const CLOCK_MIN_MS: u64 = 6_000;
const CLOCK_MAX_MS: u64 = 18_000;
const MAX_HELD: usize = 2_000;

struct Held {
    bytes: Bytes,
    until: Instant,
}
pub struct Stem {
    held: LruCache<[u8; 32], Held>,
    until: Option<Instant>,
    next: Vec<PeerId>,
    ends_walks: bool,
    /// Same sender, same way on: comparing two exits teaches nothing.
    route: HashMap<PeerId, PeerId>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Hand it to this peer only.
    Walk(PeerId),
    /// Tell everyone.
    Shout,
}

impl Stem {
    pub fn new() -> Self {
        Self {
            held: LruCache::new(NonZeroUsize::new(MAX_HELD).unwrap_or(NonZeroUsize::MIN)),
            until: None,
            next: vec![],
            ends_walks: false,
            route: HashMap::new(),
        }
    }

    /// `from` is `None` for a payment that starts here; those always
    /// walk. `outbound` are peers we chose ourselves, which an attacker
    /// cannot become just by connecting to us.
    pub fn step(
        &mut self,
        hash: [u8; 32],
        bytes: &Bytes,
        from: Option<PeerId>,
        outbound: &[PeerId],
        now: Instant,
    ) -> Step {
        // Seen it on its walk before: it went round in a circle.
        if self.held.contains(&hash) {
            return Step::Shout;
        }
        if self.until.is_none_or(|t| t <= now) {
            self.until = now.checked_add(EPOCH);
            self.ends_walks = rand::random_range(0..100) < ENDS_WALKS;
            self.next.clear();
            self.route.clear();
        }
        self.next.retain(|p| outbound.contains(p));
        self.route.retain(|_, p| outbound.contains(p));
        while self.next.len() < 2 {
            let free: Vec<_> = outbound.iter().filter(|p| !self.next.contains(p)).collect();
            if free.is_empty() {
                break;
            }
            if let Some(p) = free.get(rand::random_range(0..free.len())) {
                self.next.push(**p);
            }
        }
        if from.is_some() && self.ends_walks {
            return Step::Shout;
        }
        let ways: Vec<PeerId> = self.next.iter().copied().filter(|p| Some(*p) != from).collect();
        let Some(any) = ways.get(rand::random_range(0..ways.len().max(1))).copied() else {
            return Step::Shout;
        };
        let to = match from {
            None => any,
            Some(f) => *self.route.entry(f).or_insert(any),
        };
        let wait = rand::random_range(CLOCK_MIN_MS..CLOCK_MAX_MS);
        self.held.put(
            hash,
            Held {
                bytes: bytes.clone(),
                until: now + Duration::from_millis(wait),
            },
        );
        Step::Walk(to)
    }

    /// Everyone knows it now.
    pub fn told(&mut self, hash: &[u8; 32]) {
        self.held.pop(hash);
    }
    /// Payments whose clock ran out.
    pub fn overdue(&mut self, now: Instant) -> Vec<Bytes> {
        let late: Vec<[u8; 32]> = self
            .held
            .iter()
            .filter(|(_, h)| h.until <= now)
            .map(|(k, _)| *k)
            .collect();
        late.iter()
            .filter_map(|k| self.held.pop(k))
            .map(|h| h.bytes)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(n: u8) -> PeerId {
        iroh::SecretKey::from_bytes(&[n; 32]).public()
    }

    #[tokio::test(start_paused = true)]
    async fn walks_to_one_peer_and_is_never_lost() {
        let out: Vec<_> = (1..9).map(id).collect();
        let mut s = Stem::new();
        let b = Bytes::from_static(b"tx");
        let now = Instant::now();
        let mut exits = std::collections::HashSet::new();
        for n in 0..50u8 {
            match s.step([n; 32], &b, None, &out, now) {
                Step::Walk(p) => exits.insert(p),
                Step::Shout => panic!("our own payment was shouted"),
            };
        }
        assert_eq!(exits.len(), 2);
        assert_eq!(s.step([0; 32], &b, Some(id(20)), &out, now), Step::Shout, "circle");
        s.told(&[1; 32]);
        assert!(s.overdue(now).is_empty());
        let late = s.overdue(now + Duration::from_millis(CLOCK_MAX_MS));
        assert_eq!(late.len(), 49);
        assert!(s.overdue(now + EPOCH).is_empty(), "only once");
    }

    #[tokio::test(start_paused = true)]
    async fn relays_keep_one_way_per_sender_and_never_send_back() {
        let out: Vec<_> = (1..4).map(id).collect();
        let now = Instant::now();
        for _ in 0..50 {
            let mut s = Stem::new();
            let ways: std::collections::HashSet<_> = (0..20u8)
                .map(|n| format!("{:?}", s.step([n; 32], &Bytes::new(), Some(id(1)), &out, now)))
                .collect();
            assert_eq!(ways.len(), 1);
            assert!(!ways.contains(&format!("{:?}", Step::Walk(id(1)))));
        }
        let mut s = Stem::new();
        assert_eq!(s.step([0; 32], &Bytes::new(), None, &[], now), Step::Shout, "no peers");
    }

    #[tokio::test(start_paused = true)]
    async fn memory_is_bounded() {
        let mut s = Stem::new();
        for n in 0..5000u32 {
            let mut h = [0; 32];
            h[..4].copy_from_slice(&n.to_le_bytes());
            s.step(h, &Bytes::new(), None, &[id(1)], Instant::now());
        }
        assert_eq!(s.held.len(), MAX_HELD);
    }
}
