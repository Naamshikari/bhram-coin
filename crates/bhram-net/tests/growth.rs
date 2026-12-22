//! Does growing after a fungus help, and does it open a door? The rules
//! under test are the node's own (`bhram_net::growth`); the world around
//! them is a model: 200 nodes on a map, delay by distance, a message
//! travels along every link and the first copy counts.
//!
//! `cargo test --release -p bhram-net --test growth -- --nocapture`
//! prints the numbers. Plain = the same limits, random links, no trying
//! and no giving up.
use bhram_net::growth::{next_try, steady_slots, weakest, Flow, Shoot};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::time::Duration;
use tokio::time::Instant;

const N: usize = 200;
const OUT: usize = 8;
const IN: usize = 32;
const PER_GROUP_IN: usize = 4;
const PER_GROUP_OUT: usize = 2;
const TICK: Duration = Duration::from_secs(60);
const MESSAGES: usize = 20; // each minute

struct Link {
    to: usize,
    since: Instant,
    flow: Flow,
    kept: bool,
}
struct Node {
    /// Milliseconds on a map of the world.
    at: (f64, f64),
    /// Own line and own work.
    slow: f64,
    bad: bool,
    group: usize,
    out: Vec<Link>,
    explore: Instant,
}
struct World {
    nodes: Vec<Node>,
    grows: bool,
    split: bool,
    now: Instant,
    rng: StdRng,
    next_group: usize,
    /// All bad nodes sit in this many neighbourhoods; 0 = each has its own.
    bad_groups: usize,
}

#[derive(Default, Debug, Clone, Copy)]
struct Seen {
    median: f64,
    p95: f64,
    /// Share of honest nodes a message reaches.
    reached: f64,
}

impl World {
    fn new(grows: bool, bad: usize, bad_groups: usize, seed: u64) -> Self {
        let mut w = Self {
            nodes: vec![],
            grows,
            split: false,
            now: Instant::now(),
            rng: StdRng::seed_from_u64(seed),
            next_group: 1000,
            bad_groups,
        };
        for i in 0..N {
            let n = w.fresh(i < bad);
            w.nodes.push(n);
        }
        w
    }
    fn fresh(&mut self, bad: bool) -> Node {
        let r = &mut self.rng;
        // Attackers: best place, no delay of their own.
        let at = if bad {
            (75.0, 40.0)
        } else {
            (r.random_range(0.0..150.0), r.random_range(0.0..80.0))
        };
        let slow = if bad { 0.5 } else { 2.0 + 30.0 * r.random::<f64>().powi(3) };
        self.next_group += 1;
        let group = if bad && self.bad_groups > 0 {
            r.random_range(0..self.bad_groups)
        } else if bad || r.random_bool(0.5) {
            self.next_group
        } else {
            // Half of the honest share big hosters.
            500 + r.random_range(0..30)
        };
        let explore = self.now + next_try(&mut self.rng);
        Node { at, slow, bad, group, out: vec![], explore }
    }
    fn delay(&self, a: usize, b: usize) -> f64 {
        let (p, q) = (&self.nodes[a], &self.nodes[b]);
        1.0 + (p.at.0 - q.at.0).hypot(p.at.1 - q.at.1) + q.slow
    }
    fn apart(&self, a: usize, b: usize) -> bool {
        self.split && (self.nodes[a].at.0 < 75.0) != (self.nodes[b].at.0 < 75.0)
    }
    fn inbound(&self, b: usize) -> Vec<usize> {
        (0..N).filter(|a| self.nodes[*a].out.iter().any(|l| l.to == b)).collect()
    }
    /// One dial to a random node, as the address book would choose.
    fn dial(&mut self, a: usize) {
        for _ in 0..20 {
            let b = self.rng.random_range(0..N);
            let known = a == b
                || self.nodes[a].out.iter().any(|l| l.to == b)
                || self.nodes[b].out.iter().any(|l| l.to == a);
            let g = self.nodes[b].group;
            let same = self.nodes[a].out.iter().filter(|l| self.nodes[l.to].group == g).count();
            if known || same >= PER_GROUP_OUT || self.apart(a, b) {
                continue;
            }
            let there = self.inbound(b);
            let mine = self.nodes[a].group;
            if there.len() >= IN
                || there.iter().filter(|x| self.nodes[**x].group == mine).count() >= PER_GROUP_IN
            {
                continue;
            }
            let steady = self.nodes[a].out.iter().filter(|l| l.kept).count();
            let kept = steady < steady_slots(OUT);
            let (since, flow) = (self.now, Flow::new(self.now));
            self.nodes[a].out.push(Link { to: b, since, flow, kept });
            return;
        }
    }
    /// Time of the first copy at every node, and who brought it.
    /// `mute`: bad nodes keep everything to themselves.
    fn send(&self, from: usize, mute: bool, links: &[Vec<usize>]) -> Vec<Option<(f64, usize)>> {
        let mut best: Vec<Option<(f64, usize)>> = vec![None; N];
        let mut heap = BinaryHeap::from([(Reverse(0u64), from, from)]);
        while let Some((Reverse(t), n, by)) = heap.pop() {
            if best[n].is_some() {
                continue;
            }
            best[n] = Some((t as f64 / 1000.0, by));
            if mute && self.nodes[n].bad {
                continue;
            }
            for &m in &links[n] {
                if best[m].is_none() {
                    heap.push((Reverse(t + (self.delay(n, m) * 1000.0) as u64), m, n));
                }
            }
        }
        best
    }
    fn links(&self) -> Vec<Vec<usize>> {
        let mut l = vec![vec![]; N];
        for (a, n) in self.nodes.iter().enumerate() {
            for b in n.out.iter().map(|l| l.to) {
                l[a].push(b);
                l[b].push(a);
            }
        }
        l
    }
    fn minute(&mut self, churn: f64) {
        self.now += TICK;
        for i in 0..N {
            // Attackers do not leave.
            if !self.nodes[i].bad && self.rng.random_bool(churn) {
                self.nodes[i] = self.fresh(false);
                for n in &mut self.nodes {
                    n.out.retain(|l| l.to != i);
                }
            }
        }
        if self.split {
            for a in 0..N {
                let cut: Vec<bool> =
                    self.nodes[a].out.iter().map(|l| !self.apart(a, l.to)).collect();
                let mut keep = cut.iter();
                self.nodes[a].out.retain(|_| *keep.next().unwrap());
            }
        }
        for a in 0..N {
            while self.nodes[a].out.len() < OUT {
                let before = self.nodes[a].out.len();
                self.dial(a);
                if self.nodes[a].out.len() == before {
                    break;
                }
            }
        }
        if !self.grows {
            return;
        }
        let links = self.links();
        for _ in 0..MESSAGES {
            let from = self.rng.random_range(0..N);
            let got = self.send(from, false, &links);
            for (n, by) in got.iter().enumerate().filter_map(|(n, g)| Some((n, (*g)?.1))) {
                let now = self.now;
                if let Some(l) = self.nodes[n].out.iter_mut().find(|l| l.to == by) {
                    l.flow.brought(now);
                }
            }
        }
        for a in 0..N {
            let shoots: Vec<Shoot<usize>> = self.nodes[a]
                .out
                .iter()
                .map(|l| {
                    let rtt = Duration::from_secs_f64(2.0 * self.delay(a, l.to) / 1000.0);
                    Shoot {
                        id: l.to,
                        kept: l.kept,
                        since: l.since,
                        strength: l.flow.strength(self.now, Some(rtt)),
                    }
                })
                .collect();
            if let Some(out) = weakest(&shoots, OUT, self.now, &mut self.rng) {
                self.nodes[a].out.retain(|l| l.to != out);
            }
            if self.nodes[a].out.len() == OUT && self.now >= self.nodes[a].explore {
                self.nodes[a].explore = self.now + next_try(&mut self.rng);
                self.dial(a);
            }
        }
    }
    fn measure(&mut self, mute: bool) -> Seen {
        let links = self.links();
        let good: Vec<usize> = (0..N).filter(|i| !self.nodes[*i].bad).collect();
        let (mut times, mut all) = (vec![], 0usize);
        for _ in 0..60 {
            let from = *good.choose(&mut self.rng).unwrap();
            let got = self.send(from, mute, &links);
            all += good.len();
            times.extend(good.iter().filter_map(|i| got[*i].map(|g| g.0)));
        }
        let reached = times.len() as f64 / all as f64;
        times.sort_by(f64::total_cmp);
        let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
        Seen { median: at(0.5), p95: at(0.95), reached }
    }
    /// Honest nodes without a single honest neighbour, and the bad share
    /// of honest nodes' outgoing links.
    fn surrounded(&self) -> (usize, f64) {
        let links = self.links();
        let good: Vec<usize> = (0..N).filter(|i| !self.nodes[*i].bad).collect();
        let shut = good.iter().filter(|i| links[**i].iter().all(|j| self.nodes[*j].bad)).count();
        let outs: Vec<bool> = good
            .iter()
            .flat_map(|i| self.nodes[*i].out.iter().map(|l| self.nodes[l.to].bad))
            .collect();
        (shut, outs.iter().filter(|b| **b).count() as f64 / outs.len() as f64)
    }
}

const SEEDS: u64 = 5;
fn mean(f: impl Fn(u64) -> f64) -> f64 {
    (0..SEEDS).map(f).sum::<f64>() / SEEDS as f64
}
/// Six hours; about 1% of nodes leave every ten minutes.
fn aged(grows: bool, bad: usize, bad_groups: usize, seed: u64) -> World {
    let mut w = World::new(grows, bad, bad_groups, seed);
    for _ in 0..360 {
        w.minute(0.001);
    }
    w
}

#[test]
fn messages_arrive_sooner() {
    let run = |grows| {
        let all: Vec<Seen> = (0..SEEDS).map(|s| aged(grows, 0, 0, s).measure(false)).collect();
        for s in &all {
            assert!(s.reached > 0.999, "{s:?}");
        }
        let m = |f: fn(&Seen) -> f64| all.iter().map(f).sum::<f64>() / SEEDS as f64;
        (m(|s| s.median), m(|s| s.p95))
    };
    let (plain, grown) = (run(false), run(true));
    println!("quiet network, 200 nodes, 6 h, light churn");
    println!("  plain  median {:.1} ms, 95% {:.1} ms", plain.0, plain.1);
    println!("  grown  median {:.1} ms, 95% {:.1} ms", grown.0, grown.1);
    assert!(grown.0 < plain.0 * 1.02 && grown.1 < plain.1 * 1.02, "never worse");
}

#[test]
fn heavy_churn_does_not_break_it() {
    // 1% every minute: the whole network is replaced in under two hours.
    for grows in [false, true] {
        let mut lost = 0.0f64;
        let mut p95 = 0.0;
        for s in 0..SEEDS {
            let mut w = World::new(grows, 0, 0, s);
            for m in 0..180 {
                w.minute(0.01);
                if m >= 60 && m % 20 == 0 {
                    let x = w.measure(false);
                    lost = lost.max(1.0 - x.reached);
                    p95 += x.p95 / (6.0 * SEEDS as f64);
                }
            }
        }
        println!("heavy churn, grown {grows}: worst loss {:.2}%, 95% {p95:.1} ms", lost * 100.0);
        assert!(lost < 0.001);
    }
}

#[test]
fn the_two_halves_grow_together_again() {
    let heal = |grows: bool, seed| {
        let mut w = aged(grows, 0, 0, seed);
        w.split = true;
        for _ in 0..60 {
            w.minute(0.001);
        }
        assert!(w.measure(false).reached < 0.7);
        w.split = false;
        for m in 1..=600 {
            w.minute(0.001);
            if w.measure(false).reached > 0.999 {
                return m as f64;
            }
        }
        600.0
    };
    let (plain, grown) = (mean(|s| heal(false, s)), mean(|s| heal(true, s)));
    println!("after an hour cut in two: plain whole again after {plain:.1} min, grown {grown:.1} min");
    assert!(grown <= plain && grown < 15.0);
}

#[test]
fn fast_attackers_cannot_surround_anyone() {
    for (bad_groups, what) in [(0, "each in its own neighbourhood"), (6, "in six neighbourhoods")] {
        for grows in [false, true] {
            let (mut shut, mut share, mut loss, mut p95) = (0, 0.0, 0.0f64, 0.0);
            for s in 0..SEEDS {
                let mut w = aged(grows, N * 3 / 10, bad_groups, s);
                let (a, b) = w.surrounded();
                shut += a;
                share += b / SEEDS as f64;
                // Then they all fall silent at once.
                let x = w.measure(true);
                loss = loss.max(1.0 - x.reached);
                p95 += x.p95 / SEEDS as f64;
            }
            println!(
                "30% fast attackers {what}, grown {grows}: {:.1}% of outgoing links, {shut} of {} \
                 honest nodes surrounded; when silent: worst loss {:.2}%, 95% {p95:.1} ms",
                share * 100.0, SEEDS as usize * N * 7 / 10, loss * 100.0
            );
            assert_eq!(shut, 0);
            assert!(loss < 0.001);
            // The judged slots at most, plus a random share of the rest.
            assert!(share < 0.375 + 0.625 * 0.4, "{share}");
        }
    }
}
