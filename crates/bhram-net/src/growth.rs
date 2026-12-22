//! How the network grows, after the way a fungus feeds: links that bring
//! something useful are kept, the poorest is given up, and a random new
//! one is always being tried.
//!
//! Only the rules are here, without clocks or sockets, so that the
//! simulation in `tests/growth.rs` runs exactly the code the node runs.
//!
//! An attacker can be fast on purpose. So:
//! - most outgoing links are *steady*: chosen at random and never judged
//!   by speed. Only the rest can be won by being good;
//! - every measure is capped and fades, so nobody can save up merit;
//! - newcomers are drawn at random from the address book, which prefers
//!   neighbourhoods we have no link to, never by reputation;
//! - at most one link is given up for each one tried;
//! - incoming links are never judged here at all.
use rand::seq::IndexedRandom;
use rand::Rng;
use n0_future::time::Instant;
use std::time::Duration;

/// Time between trying new links, on average.
pub const EXPLORE_EVERY: Duration = Duration::from_secs(600);
/// A new link is not judged before this age.
pub const PROBATION: Duration = Duration::from_secs(180);
/// Merit and blame halve in this time.
const HALF_LIFE: Duration = Duration::from_secs(600);
/// More first deliveries than this count for nothing.
const ENOUGH: f64 = 60.0;
const MOST_BLAME: f64 = 20.0;

/// Outgoing links that are never judged by speed.
pub fn steady_slots(max_outbound: usize) -> usize {
    max_outbound.saturating_sub(max_outbound.saturating_mul(3) / 8)
}

/// What one link has done lately.
#[derive(Clone, Copy, Debug)]
pub struct Flow {
    first: f64,
    blame: f64,
    at: Instant,
}
impl Flow {
    pub fn new(now: Instant) -> Self {
        Self {
            first: 0.0,
            blame: 0.0,
            at: now,
        }
    }
    fn fade(&mut self, now: Instant) {
        let t = now.saturating_duration_since(self.at).as_secs_f64();
        let left = 0.5f64.powf(t / HALF_LIFE.as_secs_f64());
        self.first *= left;
        self.blame *= left;
        self.at = now;
    }
    /// It was the first to bring something that proved valid.
    pub fn brought(&mut self, now: Instant) {
        self.fade(now);
        self.first = (self.first + 1.0).min(ENOUGH);
    }
    /// It was too slow to take a message, or gave a bad answer.
    pub fn failed(&mut self, now: Instant) {
        self.fade(now);
        self.blame = (self.blame + 1.0).min(MOST_BLAME);
    }
    /// 0 to 1. The round trip is our own measurement; a peer can make it
    /// longer but not shorter.
    pub fn strength(&self, now: Instant, rtt: Option<Duration>) -> f64 {
        let mut f = *self;
        f.fade(now);
        let near = 1.0 / (1.0 + rtt.map_or(0.5, |d| d.as_secs_f64()) / 0.1);
        (0.7 * f.first / ENOUGH + 0.3 * near) / (1.0 + f.blame)
    }
}

/// One outgoing link, as the rule below sees it.
#[derive(Clone, Copy, Debug)]
pub struct Shoot<K> {
    pub id: K,
    /// Steady, or named in the configuration.
    pub kept: bool,
    pub since: Instant,
    pub strength: f64,
}

/// The link to give up, if there are more than `max_outbound`.
pub fn weakest<K: Copy>(
    links: &[Shoot<K>],
    max_outbound: usize,
    now: Instant,
    rng: &mut impl Rng,
) -> Option<K> {
    if links.len() <= max_outbound {
        return None;
    }
    // While the newest is on trial, nobody goes.
    if links.iter().any(|l| !l.kept && now.saturating_duration_since(l.since) < PROBATION) {
        return None;
    }
    // Coarse steps: small differences are luck.
    let step = |l: &Shoot<K>| (l.strength * 20.0) as u32;
    let least = links.iter().filter(|l| !l.kept).map(step).min()?;
    let last: Vec<K> = links
        .iter()
        .filter(|l| !l.kept && step(l) == least)
        .map(|l| l.id)
        .collect();
    last.choose(rng).copied()
}

/// When to try the next one; spread out, so nobody can wait for it.
pub fn next_try(rng: &mut impl Rng) -> Duration {
    EXPLORE_EVERY.mul_f64(rng.random_range(0.5..1.5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merit_is_capped_and_fades() {
        let t = Instant::now();
        let mut f = Flow::new(t);
        let far = Some(Duration::from_millis(100));
        for _ in 0..1_000_000 {
            f.brought(t);
        }
        assert!((f.strength(t, far) - 0.85).abs() < 1e-9);
        let later = t + HALF_LIFE * 10;
        assert!(f.strength(later, far) < 0.16, "old merit is worth nothing");
        f.failed(later);
        assert!(f.strength(later, far) < 0.08);
        assert!(f.strength(t, None) <= 1.0, "a clock going back is harmless");
    }

    #[test]
    fn only_the_poorest_judged_link_goes() {
        let t = Instant::now() + PROBATION * 2;
        let old = t - PROBATION;
        let l = |id, kept, since, strength| Shoot { id, kept, since, strength };
        let mut rng = rand::rng();
        let mut links = vec![l(1, true, old, 0.0), l(2, false, old, 0.9), l(3, false, old, 0.4)];
        assert_eq!(weakest(&links, 3, t, &mut rng), None, "not too many");
        assert_eq!(weakest(&links, 2, t, &mut rng), Some(3));
        links.push(l(4, false, t, 0.0));
        assert_eq!(weakest(&links, 3, t, &mut rng), None, "the new one is on trial");
        links.pop();
        links.retain(|l| l.kept);
        assert_eq!(weakest(&links, 0, t, &mut rng), None, "steady links stay");
    }

    #[test]
    fn most_links_are_steady() {
        for (max, steady) in [(1, 1), (2, 2), (4, 3), (8, 5), (20, 13), (50, 32)] {
            assert_eq!(steady_slots(max), steady);
        }
    }
}
