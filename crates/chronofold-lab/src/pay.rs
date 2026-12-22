//! Payments by certificates of more than 2/3 of the bonded weight, with no
//! global order, and epoch handovers after RAI (Morais, eprint 2026/3288)
//! with p = 0, so that the fault bound stays at one third.
//!
//! One note is spent once, so each marker is a single position: RAI's rules
//! about prefixes and parents fall away. Weights are bonds, not equal seats.
//!
//! Variants:
//! - `Ours`: RAI p = 0, plus supports on request from every member of the
//!   closing committee, plus newcomers voting early at uncontested markers.
//! - `Rai`: RAI p = 0 as published (late supports only from members of both
//!   committees, newcomers wait for the checkpoint).
//! - `Pause`: nobody votes in epoch e+1 before the checkpoint of e is installed.
//! - `ReleaseUnconfirmed`: unsafe on purpose. The checkpoint keeps only payments
//!   reported final and releases every other marker, as a handover that drops
//!   both sides of a fork without stopping. The harness must catch it.

use crate::rng::Rng;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};

pub type V = usize;
pub type Pid = usize;
pub type Mk = u64;
pub type Ep = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Ours,
    Rai,
    Pause,
    ReleaseUnconfirmed,
    /// One round: a payment is final for the payee with first votes of more than
    /// 2/3. The price: a marker with two payments seen stays locked until a
    /// certificate for one of them is shown, because a latent one-round
    /// certificate cannot be told apart from a split.
    FastFinal,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub variant: Variant,
    /// Validators that exist (members or not).
    pub universe: usize,
    /// Members of each epoch's committee.
    pub committee: usize,
    /// The first `byz` validators are Byzantine; every committee keeps their weight below 1/3.
    pub byz: usize,
    /// Epochs during which payments are offered.
    pub epochs: Ep,
    pub epoch_ms: u64,
    pub skew_ms: u64,
    pub delay: (u64, u64),
    pub slow_p: f64,
    pub slow_x: u64,
    pub payments: usize,
    /// Owners who sign two payments of one note at once, each to half of the validators.
    pub forks: usize,
    /// Owners who sign a second payment of a note one epoch after the first.
    pub late_forks: usize,
    /// Chance per epoch that one seat changes hands.
    pub churn: f64,
    pub agree_ms: u64,
    /// The close of this epoch is delayed by this many ms (agreement stalled).
    pub stall: Option<(Ep, u64)>,
    pub retry_ms: u64,
    pub tail_ms: u64,
    /// Late forks start just before a boundary; the second payment follows after this gap.
    pub late_near_boundary: Option<u64>,
    /// Byzantine members release their final votes this much later (latent certificates).
    pub byz_hold_ms: u64,
    /// Byzantine members release their first votes this much later.
    pub byz_hold_first_ms: u64,
}

impl Config {
    pub fn small(variant: Variant) -> Self {
        Config {
            variant,
            universe: 9,
            committee: 7,
            byz: 2,
            epochs: 6,
            epoch_ms: 4_000,
            skew_ms: 300,
            delay: (20, 150),
            slow_p: 0.05,
            slow_x: 20,
            payments: 120,
            forks: 8,
            late_forks: 6,
            churn: 0.5,
            agree_ms: 400,
            stall: None,
            retry_ms: 700,
            tail_ms: 40_000,
            late_near_boundary: None,
            byz_hold_ms: 0,
            byz_hold_first_ms: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Honest,
    ForkA,
    ForkB,
    LateA,
    LateB,
}

#[derive(Clone, Debug)]
struct Pay {
    mk: Mk,
    kind: Kind,
    t: u64,
}

#[derive(Clone, Debug, Default)]
struct Report {
    fin: Vec<Pid>,
    not: Vec<Pid>,
    first: Vec<Pid>,
}

#[derive(Clone, Debug, Default)]
pub struct Check {
    pub fin: HashMap<Mk, Pid>,
    pub kept: HashMap<Mk, Pid>,
    /// FastFinal only: markers where two payments were seen and either may hold a latent certificate.
    pub locked: HashSet<Mk>,
}

#[derive(Clone, Copy, Debug)]
enum Msg {
    Body(Pid),
    First(Ep, V, Pid),
    Final(Ep, V, Pid),
    Support(Ep, V, Pid),
    Ask(Ep, Pid),
    Check(Ep),
}

#[derive(Clone, Copy, Debug)]
enum Ev {
    Deliver(V, Msg),
    Submit(Pid),
    Tick(Pid),
    Boundary(V),
    ReportArrive(Ep, V),
    Agree(Ep),
}

#[derive(Default)]
struct Val {
    open: Ep,
    /// Highest installed checkpoint; -1 is genesis.
    inst: i64,
    got: BTreeSet<Ep>,
    my_first: HashMap<(Ep, Mk), Pid>,
    my_final: HashSet<(Ep, Mk)>,
    my_support: HashMap<(Ep, Mk), Pid>,
    firsts: HashMap<(Ep, Pid), BTreeSet<V>>,
    finals: HashMap<(Ep, Pid), BTreeSet<V>>,
    supports: HashMap<(Ep, Pid), BTreeSet<V>>,
    seen: BTreeMap<Mk, BTreeSet<Pid>>,
    fin: HashMap<Mk, Pid>,
    kept: HashMap<Mk, Pid>,
    locked: HashSet<Mk>,
    held: BTreeSet<(Ep, Pid)>,
    byz_sent: HashSet<(Ep, Pid)>,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub violations: Vec<String>,
    pub honest_total: usize,
    pub honest_final: usize,
    /// Submit to the first honest validator holding it final, ms.
    pub latencies: Vec<u64>,
    pub forks_total: usize,
    pub forks_resolved: usize,
    /// Longest time from a fork's second payment to one side final, in epochs.
    pub fork_epochs_max: f64,
    /// Honest payments that became final while some close was open.
    pub finals_in_closes: usize,
    /// Longest time with an honest payment waiting and no honest payment becoming final, ms.
    pub max_gap_ms: u64,
    /// Length of each close: first honest freeze to last honest install, ms.
    pub close_ms: Vec<u64>,
    pub checkpoints: usize,
    pub messages: u64,
    pub seat_changes: usize,
}

pub struct World {
    cfg: Config,
    rng: Rng,
    now: u64,
    seq: u64,
    heap: BinaryHeap<Reverse<(u64, u64)>>,
    slab: HashMap<u64, Ev>,
    vals: Vec<Val>,
    byz: Vec<bool>,
    skew: Vec<u64>,
    half_a: Vec<bool>,
    com: Vec<HashMap<V, u64>>,
    tot: Vec<u64>,
    pays: Vec<Pay>,
    reports: HashMap<(Ep, V), Report>,
    arrived: HashMap<Ep, BTreeSet<V>>,
    checks: BTreeMap<Ep, Check>,
    scheduled: HashSet<Ep>,
    global_fin: HashMap<Mk, Pid>,
    first_final: HashMap<Pid, u64>,
    freeze_t: HashMap<Ep, u64>,
    install_t: HashMap<Ep, u64>,
    end_t: u64,
    pub stats: Stats,
}

impl World {
    pub fn new(cfg: Config, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let n = cfg.universe;
        let weight: Vec<u64> = (0..n).map(|_| rng.range(1, 10)).collect();
        let byz: Vec<bool> = (0..n).map(|v| v < cfg.byz).collect();
        let skew: Vec<u64> = (0..n).map(|_| rng.below(cfg.skew_ms + 1)).collect();
        let half_a: Vec<bool> = (0..n).map(|_| rng.chance(0.5)).collect();
        let total_epochs = cfg.epochs + (cfg.tail_ms / cfg.epoch_ms.max(1)) as Ep + 4;
        let (com, tot, changes) = committees(&cfg, &weight, &byz, total_epochs, &mut rng);
        let mut w = World {
            end_t: cfg.epochs as u64 * cfg.epoch_ms + cfg.tail_ms,
            cfg,
            rng,
            now: 0,
            seq: 0,
            heap: BinaryHeap::new(),
            slab: HashMap::new(),
            vals: (0..n)
                .map(|_| Val {
                    inst: -1,
                    ..Default::default()
                })
                .collect(),
            byz,
            skew,
            half_a,
            com,
            tot,
            pays: Vec::new(),
            reports: HashMap::new(),
            arrived: HashMap::new(),
            checks: BTreeMap::new(),
            scheduled: HashSet::new(),
            global_fin: HashMap::new(),
            first_final: HashMap::new(),
            freeze_t: HashMap::new(),
            install_t: HashMap::new(),
            stats: Stats {
                seat_changes: changes,
                ..Default::default()
            },
        };
        w.make_load();
        for v in 0..n {
            let t = w.boundary_time(v, 0);
            w.at(t, Ev::Boundary(v));
        }
        w
    }

    fn make_load(&mut self) {
        let span = self.cfg.epochs as u64 * self.cfg.epoch_ms;
        let mut mk: Mk = 1;
        for _ in 0..self.cfg.payments {
            let t = self.rng.below(span.max(1));
            self.add_pay(mk, Kind::Honest, t);
            mk += 1;
        }
        for _ in 0..self.cfg.forks {
            let t = self.rng.below(span.max(1));
            self.add_pay(mk, Kind::ForkA, t);
            self.add_pay(mk, Kind::ForkB, t);
            mk += 1;
        }
        let late_span = span.saturating_sub(self.cfg.epoch_ms).max(1);
        for _ in 0..self.cfg.late_forks {
            let (t, gap) = match self.cfg.late_near_boundary {
                Some(gap) => {
                    let k = self
                        .rng
                        .range(1, (self.cfg.epochs as u64).saturating_sub(1).max(1));
                    (
                        k * self.cfg.epoch_ms - self.rng.range(20, 300).min(k * self.cfg.epoch_ms),
                        gap,
                    )
                }
                None => (self.rng.below(late_span), self.cfg.epoch_ms),
            };
            self.add_pay(mk, Kind::LateA, t);
            self.add_pay(mk, Kind::LateB, t + gap);
            mk += 1;
        }
    }

    fn add_pay(&mut self, mk: Mk, kind: Kind, t: u64) {
        let pid = self.pays.len();
        self.pays.push(Pay { mk, kind, t });
        self.at(t, Ev::Submit(pid));
    }

    fn at(&mut self, t: u64, ev: Ev) {
        self.seq += 1;
        self.slab.insert(self.seq, ev);
        self.heap.push(Reverse((t, self.seq)));
    }

    fn delay(&mut self) -> u64 {
        let (lo, hi) = self.cfg.delay;
        let d = self.rng.range(lo, hi);
        if self.rng.chance(self.cfg.slow_p) {
            d * self.cfg.slow_x
        } else {
            d
        }
    }

    fn send(&mut self, to: V, m: Msg) {
        let d = self.delay();
        self.stats.messages += 1;
        self.at(self.now + d, Ev::Deliver(to, m));
    }

    fn broadcast(&mut self, m: Msg) {
        self.broadcast_after(m, 0);
    }

    fn broadcast_after(&mut self, m: Msg, extra: u64) {
        for v in 0..self.cfg.universe {
            let d = self.delay() + extra;
            self.stats.messages += 1;
            self.at(self.now + d, Ev::Deliver(v, m));
        }
    }

    fn boundary_time(&self, v: V, e: Ep) -> u64 {
        (e as u64 + 1) * self.cfg.epoch_ms + self.skew[v]
    }

    fn member(&self, e: Ep, v: V) -> bool {
        self.com.get(e as usize).is_some_and(|c| c.contains_key(&v))
    }

    fn weight_of<'a>(&self, e: Ep, set: impl Iterator<Item = &'a V>) -> u64 {
        let Some(c) = self.com.get(e as usize) else {
            return 0;
        };
        set.filter_map(|v| c.get(v)).sum()
    }

    fn quorum(&self, e: Ep, w: u64) -> bool {
        let t = self.tot.get(e as usize).copied().unwrap_or(u64::MAX / 4);
        3 * w > 2 * t
    }

    pub fn run(mut self) -> Stats {
        while let Some(Reverse((t, s))) = self.heap.pop() {
            if t > self.end_t {
                break;
            }
            self.now = t;
            let Some(ev) = self.slab.remove(&s) else {
                continue;
            };
            match ev {
                Ev::Deliver(v, m) => self.deliver(v, m),
                Ev::Submit(pid) => self.submit(pid),
                Ev::Tick(pid) => self.tick(pid),
                Ev::Boundary(v) => self.try_boundary(v),
                Ev::ReportArrive(e, v) => self.report_arrive(e, v),
                Ev::Agree(e) => self.agree(e),
            }
        }
        self.finish()
    }

    // ---------- owners ----------

    fn targets(&self, pid: Pid) -> Vec<V> {
        let kind = self.pays[pid].kind;
        (0..self.cfg.universe)
            .filter(|&v| match kind {
                Kind::ForkA => self.half_a[v],
                Kind::ForkB => !self.half_a[v],
                _ => true,
            })
            .collect()
    }

    fn submit(&mut self, pid: Pid) {
        for v in self.targets(pid) {
            self.send(v, Msg::Body(pid));
        }
        let t = self.now + self.cfg.retry_ms;
        self.at(t, Ev::Tick(pid));
    }

    fn settled(&self, pid: Pid) -> bool {
        let mk = self.pays[pid].mk;
        self.global_fin.contains_key(&mk)
    }

    fn tick(&mut self, pid: Pid) {
        if self.settled(pid) || self.now > self.end_t {
            return;
        }
        for v in self.targets(pid) {
            self.send(v, Msg::Body(pid));
        }
        let ge = (self.now / self.cfg.epoch_ms) as Ep;
        for e in ge.saturating_sub(3)..=ge {
            for v in 0..self.cfg.universe {
                self.send(v, Msg::Ask(e, pid));
            }
        }
        let t = self.now + self.cfg.retry_ms;
        self.at(t, Ev::Tick(pid));
    }

    // ---------- validators ----------

    fn deliver(&mut self, v: V, m: Msg) {
        match m {
            Msg::Body(pid) => self.see(v, pid),
            Msg::First(e, w, pid) => {
                self.vals[v].firsts.entry((e, pid)).or_default().insert(w);
                self.see(v, pid);
                if !self.byz[v] {
                    self.try_final(v, e, pid);
                    self.check_fast(v, e, pid);
                    self.check_held(v);
                }
            }
            Msg::Final(e, w, pid) => {
                self.vals[v].finals.entry((e, pid)).or_default().insert(w);
                self.see(v, pid);
                if !self.byz[v] {
                    self.check_cert(v, e, pid);
                }
            }
            Msg::Support(e, w, pid) => {
                self.vals[v].supports.entry((e, pid)).or_default().insert(w);
                self.see(v, pid);
                if !self.byz[v] {
                    self.check_held(v);
                    let open = self.vals[v].open;
                    self.try_final(v, open, pid);
                }
            }
            Msg::Ask(e, pid) => self.on_ask(v, e, pid),
            Msg::Check(e) => {
                self.vals[v].got.insert(e);
                self.try_install(v);
            }
        }
    }

    fn see(&mut self, v: V, pid: Pid) {
        let mk = self.pays[pid].mk;
        let new = self.vals[v].seen.entry(mk).or_default().insert(pid);
        if self.byz[v] {
            self.byz_act(v, pid);
        } else if new {
            self.try_vote(v, pid);
        }
    }

    /// Byzantine members sign everything they see, in every epoch near their own.
    fn byz_act(&mut self, v: V, pid: Pid) {
        let open = self.vals[v].open;
        for e in [open.saturating_sub(1), open, open + 1] {
            if !self.member(e, v) || !self.vals[v].byz_sent.insert((e, pid)) {
                continue;
            }
            let mk = self.pays[pid].mk;
            self.vals[v].my_first.entry((e, mk)).or_insert(pid);
            self.vals[v].firsts.entry((e, pid)).or_default().insert(v);
            let hold_first = self.cfg.byz_hold_first_ms;
            self.broadcast_after(Msg::First(e, v, pid), hold_first);
            let hold = self.cfg.byz_hold_ms;
            self.broadcast_after(Msg::Final(e, v, pid), hold);
            self.broadcast(Msg::Support(e, v, pid));
        }
    }

    fn early(&self, v: V, e: Ep) -> bool {
        self.vals[v].inst < e as i64 - 1
    }

    fn try_vote(&mut self, v: V, pid: Pid) {
        if self.byz[v] {
            return;
        }
        let e = self.vals[v].open;
        let mk = self.pays[pid].mk;
        if !self.member(e, v)
            || self.vals[v].fin.contains_key(&mk)
            || self.vals[v].locked.contains(&mk)
        {
            return;
        }
        if self.vals[v].kept.get(&mk).is_some_and(|k| *k != pid) {
            return;
        }
        if self.vals[v].my_first.contains_key(&(e, mk)) {
            return;
        }
        if self.vals[v]
            .my_support
            .get(&(e, mk))
            .is_some_and(|s| *s != pid)
        {
            return;
        }
        let early = self.early(v, e);
        if early {
            if self.cfg.variant == Variant::Pause {
                return;
            }
            let contested = self.vals[v].seen.get(&mk).map_or(0, |s| s.len()) >= 2;
            if contested || self.vals[v].kept.contains_key(&mk) {
                return;
            }
            let newcomer = e >= 1 && !self.member(e - 1, v);
            let newcomer_may = matches!(
                self.cfg.variant,
                Variant::Ours | Variant::ReleaseUnconfirmed
            );
            if newcomer && !newcomer_may {
                return;
            }
        }
        self.vals[v].my_first.insert((e, mk), pid);
        self.vals[v].firsts.entry((e, pid)).or_default().insert(v);
        self.broadcast(Msg::First(e, v, pid));
        if early && e >= 1 && self.member(e - 1, v) {
            self.sign_support(v, e - 1, pid);
        }
        self.try_final(v, e, pid);
        self.check_fast(v, e, pid);
    }

    /// An epoch-e support: "in epoch e I backed no rival of this payment".
    fn sign_support(&mut self, v: V, e: Ep, pid: Pid) {
        let mk = self.pays[pid].mk;
        let ok_first = self.vals[v]
            .my_first
            .get(&(e, mk))
            .is_none_or(|p| *p == pid);
        let ok_sup = self.vals[v]
            .my_support
            .get(&(e, mk))
            .is_none_or(|p| *p == pid);
        if !(ok_first && ok_sup) || self.vals[v].my_support.contains_key(&(e, mk)) {
            return;
        }
        self.vals[v].my_support.insert((e, mk), pid);
        self.vals[v].supports.entry((e, pid)).or_default().insert(v);
        self.broadcast(Msg::Support(e, v, pid));
    }

    fn on_ask(&mut self, v: V, e: Ep, pid: Pid) {
        if self.byz[v] {
            self.see(v, pid);
            return;
        }
        // Only a frozen epoch, only a member, only in our variant.
        if !matches!(
            self.cfg.variant,
            Variant::Ours | Variant::ReleaseUnconfirmed
        ) {
            return;
        }
        if self.vals[v].open > e && self.member(e, v) {
            self.sign_support(v, e, pid);
        }
    }

    fn notarized(&self, v: V, e: Ep, pid: Pid) -> bool {
        self.vals[v]
            .firsts
            .get(&(e, pid))
            .is_some_and(|s| self.quorum(e, self.weight_of(e, s.iter())))
    }

    fn witness(&self, v: V, e: Ep, pid: Pid) -> bool {
        let mut s: BTreeSet<V> = BTreeSet::new();
        if let Some(f) = self.vals[v].firsts.get(&(e, pid)) {
            s.extend(f.iter().copied());
        }
        if let Some(f) = self.vals[v].supports.get(&(e, pid)) {
            s.extend(f.iter().copied());
        }
        self.quorum(e, self.weight_of(e, s.iter()))
    }

    /// FastFinal: first votes of more than 2/3 are the certificate.
    fn check_fast(&mut self, v: V, e: Ep, pid: Pid) {
        if self.cfg.variant != Variant::FastFinal || self.byz[v] {
            return;
        }
        let mk = self.pays[pid].mk;
        if self.vals[v].fin.get(&mk) == Some(&pid) || !self.notarized(v, e, pid) {
            return;
        }
        if !self.early(v, e) || (e >= 1 && self.witness(v, e - 1, pid)) {
            self.accept(v, pid);
        } else {
            self.vals[v].held.insert((e, pid));
        }
    }

    fn try_final(&mut self, v: V, e: Ep, pid: Pid) {
        if self.cfg.variant == Variant::FastFinal {
            return;
        }
        if self.byz[v] || self.vals[v].open != e || !self.member(e, v) {
            return;
        }
        let mk = self.pays[pid].mk;
        if self.vals[v].my_first.get(&(e, mk)) != Some(&pid)
            || self.vals[v].my_final.contains(&(e, mk))
        {
            return;
        }
        if !self.notarized(v, e, pid) {
            return;
        }
        if self.early(v, e) && !(e >= 1 && self.witness(v, e - 1, pid)) {
            return;
        }
        self.vals[v].my_final.insert((e, mk));
        self.vals[v].finals.entry((e, pid)).or_default().insert(v);
        self.broadcast(Msg::Final(e, v, pid));
        self.check_cert(v, e, pid);
    }

    fn check_cert(&mut self, v: V, e: Ep, pid: Pid) {
        let mk = self.pays[pid].mk;
        if self.vals[v].fin.get(&mk) == Some(&pid) {
            return;
        }
        let cert = self.vals[v]
            .finals
            .get(&(e, pid))
            .is_some_and(|s| self.quorum(e, self.weight_of(e, s.iter())));
        if !cert {
            return;
        }
        if !self.early(v, e) || (e >= 1 && self.witness(v, e - 1, pid)) {
            self.accept(v, pid);
        } else {
            self.vals[v].held.insert((e, pid));
        }
    }

    fn check_held(&mut self, v: V) {
        let held: Vec<(Ep, Pid)> = self.vals[v].held.iter().copied().collect();
        for (e, pid) in held {
            if e >= 1 && self.witness(v, e - 1, pid) {
                self.vals[v].held.remove(&(e, pid));
                self.accept(v, pid);
            }
        }
    }

    fn accept(&mut self, v: V, pid: Pid) {
        let mk = self.pays[pid].mk;
        match self.vals[v].fin.get(&mk) {
            Some(&p) if p == pid => return,
            Some(&p) => {
                if !self.byz[v] {
                    self.stats.violations.push(format!(
                        "validator {v} holds {p} and {pid} final at marker {mk}"
                    ));
                }
                return;
            }
            None => {}
        }
        self.vals[v].fin.insert(mk, pid);
        if self.byz[v] {
            return;
        }
        match self.global_fin.get(&mk) {
            Some(&p) if p != pid => {
                self.stats.violations.push(format!(
                    "t={} marker {mk}: {p} and {pid} both final",
                    self.now
                ));
            }
            None => {
                self.global_fin.insert(mk, pid);
            }
            _ => {}
        }
        self.first_final.entry(pid).or_insert(self.now);
    }

    fn try_boundary(&mut self, v: V) {
        let e = self.vals[v].open;
        if self.now < self.boundary_time(v, e) || self.vals[v].inst < e as i64 - 1 {
            return;
        }
        if self.member(e, v) {
            let rep = if self.byz[v] {
                let first = self.vals[v]
                    .my_first
                    .iter()
                    .filter(|((ep, _), _)| *ep == e)
                    .map(|(_, p)| *p)
                    .collect();
                Report {
                    fin: vec![],
                    not: vec![],
                    first,
                }
            } else {
                let val = &self.vals[v];
                let fin = val.fin.values().copied().collect();
                let not = val
                    .firsts
                    .keys()
                    .filter(|(ep, pid)| *ep == e && self.notarized(v, e, *pid))
                    .map(|(_, pid)| *pid)
                    .collect();
                let first = val
                    .my_first
                    .iter()
                    .filter(|((ep, _), _)| *ep == e)
                    .map(|(_, p)| *p)
                    .collect();
                Report { fin, not, first }
            };
            self.reports.insert((e, v), rep);
            if !self.byz[v] {
                self.freeze_t.entry(e).or_insert(self.now);
            }
            let d = self.delay();
            self.at(self.now + d, Ev::ReportArrive(e, v));
        }
        self.vals[v].open = e + 1;
        let t = self.boundary_time(v, e + 1);
        self.at(t, Ev::Boundary(v));
        self.revote(v);
    }

    fn revote(&mut self, v: V) {
        let pids: Vec<Pid> = self.vals[v]
            .seen
            .values()
            .flat_map(|s| s.iter().copied())
            .collect();
        if self.byz[v] {
            for pid in pids {
                self.byz_act(v, pid);
            }
            return;
        }
        let open = self.vals[v].open;
        for pid in pids {
            self.try_vote(v, pid);
            self.try_final(v, open, pid);
        }
    }

    fn try_install(&mut self, v: V) {
        let mut any = false;
        loop {
            let next = (self.vals[v].inst + 1) as Ep;
            if !self.vals[v].got.contains(&next) {
                break;
            }
            let Some(cp) = self.checks.get(&next).cloned() else {
                break;
            };
            for pid in cp.fin.values() {
                self.accept(v, *pid);
            }
            let fin = self.vals[v].fin.clone();
            self.vals[v].kept = cp
                .kept
                .iter()
                .filter(|(mk, _)| !fin.contains_key(mk))
                .map(|(a, b)| (*a, *b))
                .collect();
            self.vals[v].locked = cp
                .locked
                .iter()
                .filter(|mk| !fin.contains_key(*mk))
                .copied()
                .collect();
            if self.cfg.variant == Variant::ReleaseUnconfirmed {
                // A handover that rolls back: what the checkpoint does not hold is forgotten.
                self.vals[v].seen.retain(|mk, _| fin.contains_key(mk));
            }
            self.vals[v].inst = next as i64;
            let held: Vec<(Ep, Pid)> = self.vals[v]
                .held
                .iter()
                .copied()
                .filter(|(e, _)| (*e as i64) - 1 <= next as i64)
                .collect();
            for (e, pid) in held {
                self.vals[v].held.remove(&(e, pid));
                let mk = self.pays[pid].mk;
                let rival_fin = cp.fin.get(&mk).is_some_and(|p| *p != pid);
                let rival_kept = cp.kept.get(&mk).is_some_and(|p| *p != pid);
                if !rival_fin && !rival_kept {
                    self.accept(v, pid);
                }
            }
            if !self.byz[v] {
                let t = self.now;
                let slot = self.install_t.entry(next).or_insert(t);
                *slot = (*slot).max(t);
            }
            any = true;
        }
        if any {
            self.revote(v);
            self.try_boundary(v);
        }
    }

    // ---------- the close: reports, agreement, recipe ----------

    fn report_arrive(&mut self, e: Ep, v: V) {
        self.arrived.entry(e).or_default().insert(v);
        self.maybe_schedule(e);
    }

    fn maybe_schedule(&mut self, e: Ep) {
        if self.scheduled.contains(&e) || (e >= 1 && !self.checks.contains_key(&(e - 1))) {
            return;
        }
        let w = self
            .arrived
            .get(&e)
            .map_or(0, |s| self.weight_of(e, s.iter()));
        if !self.quorum(e, w) {
            return;
        }
        self.scheduled.insert(e);
        let mut d = self.cfg.agree_ms;
        if let Some((se, extra)) = self.cfg.stall {
            if se == e {
                d += extra;
            }
        }
        self.at(self.now + d, Ev::Agree(e));
    }

    fn agree(&mut self, e: Ep) {
        // An adversarial leader: every Byzantine report first, then random honest ones,
        // just enough to pass two thirds.
        let mut cand: Vec<V> = self
            .arrived
            .get(&e)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        cand.retain(|v| self.member(e, *v));
        let mut byz: Vec<V> = cand.iter().copied().filter(|v| self.byz[*v]).collect();
        let mut hon: Vec<V> = cand.iter().copied().filter(|v| !self.byz[*v]).collect();
        self.rng.shuffle(&mut hon);
        self.rng.shuffle(&mut byz);
        let mut chosen = byz;
        for v in hon {
            let w = self.weight_of(e, chosen.iter());
            if self.quorum(e, w) {
                break;
            }
            chosen.push(v);
        }
        let cp = self.recipe(e, &chosen);
        self.checks.insert(e, cp);
        self.stats.checkpoints += 1;
        self.broadcast(Msg::Check(e));
        self.maybe_schedule(e + 1);
    }

    fn recipe(&mut self, e: Ep, chosen: &[V]) -> Check {
        let prev = if e == 0 {
            Check::default()
        } else {
            self.checks.get(&(e - 1)).cloned().unwrap_or_default()
        };
        let mut fin = prev.fin.clone();
        let mut kept = prev.kept.clone();
        let mut locked: HashSet<Mk> = prev.locked.clone();
        for v in chosen {
            let fins = self
                .reports
                .get(&(e, *v))
                .map(|r| r.fin.clone())
                .unwrap_or_default();
            for pid in fins {
                let mk = self.pays[pid].mk;
                match fin.get(&mk) {
                    Some(&p) if p != pid => self.stats.violations.push(format!(
                        "checkpoint {e}: {p} and {pid} final at marker {mk}"
                    )),
                    None => {
                        fin.insert(mk, pid);
                    }
                    _ => {}
                }
            }
        }
        if self.cfg.variant == Variant::ReleaseUnconfirmed {
            kept.clear();
        } else {
            // Promote: a payment notarized in e is final with the checkpoint.
            for v in chosen {
                let nots = self
                    .reports
                    .get(&(e, *v))
                    .map(|r| r.not.clone())
                    .unwrap_or_default();
                for pid in nots {
                    let mk = self.pays[pid].mk;
                    fin.entry(mk).or_insert(pid);
                }
            }
            // Keep pass: where nothing is final or kept, keep the side with most reported weight.
            let mut w: HashMap<Pid, u64> = HashMap::new();
            for v in chosen {
                let wt = self
                    .com
                    .get(e as usize)
                    .and_then(|c| c.get(v))
                    .copied()
                    .unwrap_or(0);
                if let Some(r) = self.reports.get(&(e, *v)) {
                    for pid in &r.first {
                        *w.entry(*pid).or_default() += wt;
                    }
                }
            }
            if self.cfg.variant == Variant::FastFinal {
                // A side may hold a latent one-round certificate unless even every
                // unreported vote and every possibly hiding Byzantine vote could not
                // lift it above 2/3.
                let tot = self.tot.get(e as usize).copied().unwrap_or(0);
                let rep_w = self.weight_of(e, chosen.iter());
                let mut per: HashMap<Mk, Vec<(Pid, u64)>> = HashMap::new();
                for (pid, wt) in &w {
                    per.entry(self.pays[*pid].mk).or_default().push((*pid, *wt));
                }
                for (mk, sides) in per {
                    if fin.contains_key(&mk) || kept.contains_key(&mk) || locked.contains(&mk) {
                        continue;
                    }
                    let could =
                        |x: u64| 3 * (x + tot.saturating_sub(rep_w) + tot / 3 + 1) > 2 * tot;
                    let possible: Vec<Pid> = sides
                        .iter()
                        .filter(|(_, x)| could(*x))
                        .map(|(p, _)| *p)
                        .collect();
                    if sides.len() == 1 {
                        kept.insert(mk, sides[0].0);
                    } else if possible.len() <= 1 {
                        let pick = possible
                            .first()
                            .copied()
                            .unwrap_or_else(|| sides.iter().map(|p| p.0).min().unwrap_or(0));
                        kept.insert(mk, pick);
                    } else {
                        locked.insert(mk);
                    }
                }
                w.clear();
            }
            let mut best: HashMap<Mk, (u64, Pid)> = HashMap::new();
            for (pid, wt) in w {
                let mk = self.pays[pid].mk;
                if fin.contains_key(&mk) || kept.contains_key(&mk) {
                    continue;
                }
                let b = best.entry(mk).or_insert((wt, pid));
                if wt > b.0 || (wt == b.0 && pid < b.1) {
                    *b = (wt, pid);
                }
            }
            for (mk, (_, pid)) in best {
                kept.insert(mk, pid);
            }
        }
        kept.retain(|mk, _| !fin.contains_key(mk));
        if self.cfg.variant == Variant::ReleaseUnconfirmed {
            locked.clear();
        }
        locked.retain(|mk| !fin.contains_key(mk));
        Check { fin, kept, locked }
    }

    // ---------- results ----------

    fn finish(mut self) -> Stats {
        let mut s = std::mem::take(&mut self.stats);
        let load_end = self.cfg.epochs as u64 * self.cfg.epoch_ms;
        let mut windows: Vec<(u64, u64)> = Vec::new();
        for (e, t0) in &self.freeze_t {
            if let Some(t1) = self.install_t.get(e) {
                windows.push((*t0, *t1));
                s.close_ms.push(t1.saturating_sub(*t0));
            }
        }
        let mut finals: Vec<u64> = Vec::new();
        let mut pending: Vec<(u64, u64)> = Vec::new();
        for (pid, p) in self.pays.iter().enumerate() {
            if p.kind != Kind::Honest {
                continue;
            }
            s.honest_total += 1;
            match self.first_final.get(&pid) {
                Some(&t) => {
                    s.honest_final += 1;
                    s.latencies.push(t.saturating_sub(p.t));
                    finals.push(t);
                    pending.push((p.t, t));
                    if windows.iter().any(|(a, b)| t >= *a && t <= *b) {
                        s.finals_in_closes += 1;
                    }
                }
                None => pending.push((p.t, self.end_t)),
            }
        }
        finals.sort_unstable();
        // Longest stretch inside the load with a payment waiting and no finalisation.
        let mut gap = 0u64;
        let mut cuts: Vec<u64> = vec![0];
        cuts.extend(finals.iter().copied().filter(|t| *t <= load_end));
        cuts.push(load_end);
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let waiting = pending.iter().any(|(st, ft)| *st <= a + 1 && *ft >= b);
            if waiting {
                gap = gap.max(b - a);
            }
        }
        s.max_gap_ms = gap;
        let mut marks: BTreeMap<Mk, (u64, u64)> = BTreeMap::new();
        for p in &self.pays {
            if matches!(
                p.kind,
                Kind::ForkA | Kind::ForkB | Kind::LateA | Kind::LateB
            ) {
                let e = marks.entry(p.mk).or_insert((p.t, p.t));
                e.1 = e.1.max(p.t);
            }
        }
        s.forks_total = marks.len();
        for (mk, (_, t_last)) in marks {
            if let Some(pid) = self.global_fin.get(&mk) {
                s.forks_resolved += 1;
                if let Some(t) = self.first_final.get(pid) {
                    let ep = t.saturating_sub(t_last) as f64 / self.cfg.epoch_ms as f64;
                    if ep > s.fork_epochs_max {
                        s.fork_epochs_max = ep;
                    }
                }
            }
        }
        s
    }
}

/// Committees per epoch; one seat may change hands each epoch; Byzantine weight
/// stays below a third of every committee.
fn committees(
    cfg: &Config,
    weight: &[u64],
    byz: &[bool],
    epochs: Ep,
    rng: &mut Rng,
) -> (Vec<HashMap<V, u64>>, Vec<u64>, usize) {
    let n = cfg.universe;
    let ok = |c: &HashMap<V, u64>| {
        let t: u64 = c.values().sum();
        let b: u64 = c.iter().filter(|(v, _)| byz[**v]).map(|(_, w)| *w).sum();
        3 * b < t
    };
    let mut first: HashMap<V, u64>;
    loop {
        let mut all: Vec<V> = (0..n).collect();
        rng.shuffle(&mut all);
        first = all
            .iter()
            .take(cfg.committee.min(n))
            .map(|v| (*v, weight[*v]))
            .collect();
        if ok(&first) {
            break;
        }
    }
    let mut out = vec![first];
    let mut changes = 0;
    for _ in 1..epochs {
        let mut c = out.last().cloned().unwrap_or_default();
        if rng.chance(cfg.churn) {
            for _ in 0..20 {
                let mut t = c.clone();
                let mut ins: Vec<V> = t.keys().copied().collect();
                ins.sort_unstable();
                let outs: Vec<V> = (0..n).filter(|v| !t.contains_key(v)).collect();
                if ins.is_empty() || outs.is_empty() {
                    break;
                }
                let leave = ins[rng.below(ins.len() as u64) as usize];
                let join = outs[rng.below(outs.len() as u64) as usize];
                t.remove(&leave);
                t.insert(join, weight[join]);
                if ok(&t) {
                    c = t;
                    changes += 1;
                    break;
                }
            }
        }
        out.push(c);
    }
    let tot = out.iter().map(|c| c.values().sum()).collect();
    (out, tot, changes)
}

/// Summary over many seeds.
#[derive(Clone, Debug, Default)]
pub struct Sweep {
    pub runs: usize,
    pub runs_with_violation: usize,
    pub violations: usize,
    pub first_violation: Option<String>,
    pub honest_total: usize,
    pub honest_final: usize,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub max_ms: u64,
    pub max_gap_ms: u64,
    pub mean_gap_ms: f64,
    pub finals_in_closes: usize,
    pub forks_total: usize,
    pub forks_resolved: usize,
    pub fork_epochs_max: f64,
    pub close_p50_ms: u64,
    pub messages: u64,
    pub seat_changes: usize,
}

pub fn sweep(cfg: &Config, seeds: std::ops::Range<u64>) -> Sweep {
    let mut out = Sweep::default();
    let mut lat: Vec<u64> = Vec::new();
    let mut closes: Vec<u64> = Vec::new();
    let mut gaps: Vec<u64> = Vec::new();
    for seed in seeds {
        let s = World::new(cfg.clone(), seed).run();
        out.runs += 1;
        if !s.violations.is_empty() {
            out.runs_with_violation += 1;
            out.violations += s.violations.len();
            if out.first_violation.is_none() {
                out.first_violation = Some(format!("seed {seed}: {}", s.violations[0]));
            }
        }
        out.honest_total += s.honest_total;
        out.honest_final += s.honest_final;
        lat.extend(s.latencies.iter().copied());
        closes.extend(s.close_ms.iter().copied());
        gaps.push(s.max_gap_ms);
        out.finals_in_closes += s.finals_in_closes;
        out.forks_total += s.forks_total;
        out.forks_resolved += s.forks_resolved;
        out.fork_epochs_max = out.fork_epochs_max.max(s.fork_epochs_max);
        out.messages += s.messages;
        out.seat_changes += s.seat_changes;
    }
    lat.sort_unstable();
    closes.sort_unstable();
    let pct = |v: &[u64], p: f64| -> u64 {
        if v.is_empty() {
            return 0;
        }
        let i = ((v.len() as f64 - 1.0) * p).round() as usize;
        v[i.min(v.len() - 1)]
    };
    out.p50_ms = pct(&lat, 0.5);
    out.p95_ms = pct(&lat, 0.95);
    out.max_ms = lat.last().copied().unwrap_or(0);
    out.close_p50_ms = pct(&closes, 0.5);
    out.max_gap_ms = gaps.iter().copied().max().unwrap_or(0);
    out.mean_gap_ms = if gaps.is_empty() {
        0.0
    } else {
        gaps.iter().sum::<u64>() as f64 / gaps.len() as f64
    };
    out
}
