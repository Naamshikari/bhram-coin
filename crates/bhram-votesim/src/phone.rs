//! The phones of payer and payee, and machines that send junk.

use crate::net::{Us, SEC};
use crate::sched::Cx;
use crate::world::{payment, vote_key, Bill, Msg, Paid, Setup, T0};
use bhram_core::{Encode, OwnerCommit};
use bhram_vote::count::{payee_accepts, Count, Counted};
use bhram_vote::records::Records;
use bhram_vote::sim::open_unsigned;
use bhram_vote::types::{Mark, Slip, State};
use bhram_vote::vote::{Opening, SignedVote};
use bhram_vote::wallet::Purse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Checking one opened vote on a phone, spread over its cores.
const CHECK: Us = 150;

/// What a payer is going to sign.
#[derive(Clone)]
pub struct Order {
    pub bill: Bill,
    /// Signed already by somebody else.
    pub paid: Option<Arc<Paid>>,
    /// The era of the claim is the one of this moment; `None`: of the
    /// moment in which he pays.
    pub claims_at: Option<Us>,
}
impl Order {
    pub fn new(bill: Bill) -> Self {
        Self {
            bill,
            paid: None,
            claims_at: None,
        }
    }
}

/// W2: sends the slip to two packers, and to two others while nobody
/// says that it is final.
pub struct Payer {
    setup: Arc<Setup>,
    order: Order,
    packers: Vec<u32>,
    payee: u32,
    start: Us,
    tries: usize,
    done: bool,
}
impl Payer {
    pub fn new(setup: Arc<Setup>, order: Order, packers: Vec<u32>, payee: u32, start: Us) -> Self {
        Self {
            setup,
            order,
            packers,
            payee,
            start,
            tries: 0,
            done: false,
        }
    }
    pub fn message(&mut self, cx: &mut Cx<'_, Msg>, msg: &Msg) {
        match msg {
            Msg::Thanks => self.done = true,
            // The note is made just before it is spent, in this era.
            Msg::Records(r) if cx.now <= self.order.claims_at.unwrap_or(self.start) => {
                self.order.bill.era = r.newest() / r.times().era_records;
            }
            _ => {}
        }
    }
    pub fn timer(&mut self, cx: &mut Cx<'_, Msg>) {
        if cx.now < self.start {
            cx.after(self.start - cx.now, 1);
            return;
        }
        if self.done {
            return;
        }
        let order = &mut self.order;
        let paid = (order.paid).get_or_insert_with(|| payment(&self.setup.plan, &order.bill));
        if self.tries == 0 {
            // A line of text: the payee asks for votes at once.
            cx.send(self.payee, 300, Msg::Bill(Arc::clone(paid)));
        }
        // One packer of each half: the halves decide who goes first.
        let n = self.packers.len();
        let (a, b) = (2 * self.tries % n, (2 * self.tries + 1) % n);
        for p in BTreeSet::from([self.packers[a], self.packers[b]]) {
            cx.send(p, paid.bytes, Msg::Slip(Arc::clone(paid)));
        }
        let wait = SEC << self.tries.min(6);
        self.tries += 1;
        cx.after(wait, 1);
    }
}

/// Counts votes until they are enough by the engine's own rules.
pub struct Payee {
    setup: Arc<Setup>,
    records: Arc<Records>,
    paid: Option<Arc<Paid>>,
    payer: u32,
    pub start: Us,
    pub paid_at: Option<Us>,
    covers: BTreeMap<u64, BTreeMap<OwnerCommit, (SignedVote, Opening)>>,
    /// How often he asked: the waiting time doubles.
    asks: u32,
    /// Machines whose lines are open; he closes them when he is paid.
    asked: BTreeSet<u32>,
    /// Somebody showed him votes: for two rivals the attack was a real one.
    pub saw_votes: bool,
    /// In runs with counters: what each group's counter has fixed.
    held: BTreeMap<u64, BTreeMap<u32, (u32, u128)>>,
    dice: Option<Dice>,
    safe: Safe,
}
/// P4: the count he was paid with, and who has it.
#[derive(Default)]
struct Safe {
    purse: Purse,
    count: Option<Arc<Count>>,
    tried: BTreeSet<u32>,
    asleep: bool,
}
struct Dice {
    epoch: u64,
    /// Votes that have to be opened; `None`: all of them.
    want: Option<usize>,
}

impl Payee {
    pub fn new(setup: Arc<Setup>, records: Arc<Records>, start: Us) -> Self {
        Self {
            setup,
            records,
            paid: None,
            payer: 0,
            start,
            paid_at: None,
            covers: BTreeMap::new(),
            asks: 0,
            asked: BTreeSet::new(),
            saw_votes: false,
            held: BTreeMap::new(),
            dice: None,
            safe: Safe::default(),
        }
    }
    fn whom(&self, side: Option<bool>, turn: u32) -> Vec<u32> {
        if self.setup.plan.sampled {
            // One counter of each group. Liars show the two rivals to
            // two different counters, and here each payee asks the one
            // that suits them.
            return (self.setup.groups.iter())
                .filter(|g| !g.is_empty())
                .map(|g| {
                    let i = side.map_or(turn as usize, usize::from);
                    g[i % g.len()]
                })
                .collect();
        }
        (0..self.setup.members()).collect()
    }
    fn ask(&mut self, cx: &mut Cx<'_, Msg>) {
        let Some(paid) = &self.paid else { return };
        let id = paid.slip.id();
        let turn = self.asks + (cx.me / 2 & 1);
        let newest = self.covers.keys().next_back().copied();
        let have: BTreeSet<OwnerCommit> = newest
            .and_then(|e| self.covers.get(&e))
            .map(|c| c.keys().copied().collect())
            .unwrap_or_default();
        for m in self.whom(paid.side, turn) {
            let known = !self.setup.plan.sampled && have.contains(&vote_key(m, 0));
            if !known {
                self.asked.insert(m);
                cx.send(m, 40, Msg::Ask(id));
            }
        }
        cx.after((3 * SEC) << self.asks.min(4), 1);
        self.asks += 1;
    }
    pub fn timer(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.paid_at.is_some() {
            self.keep(cx);
        } else if self.paid.is_some() {
            // Dice that brought too little are thrown again.
            self.dice = None;
            self.held.clear();
            self.ask(cx);
            self.count_groups(cx);
        }
    }
    pub fn message(&mut self, cx: &mut Cx<'_, Msg>, from: u32, msg: Msg) {
        if self.paid_at.is_some() {
            self.after_paid(cx, from, msg);
            return;
        }
        match msg {
            Msg::Bill(p) => {
                self.paid = Some(p);
                self.payer = from;
                self.ask(cx);
            }
            Msg::Cover(c) => {
                cx.work(CHECK);
                let v = &c.0.vote;
                let (epoch, member) = (v.epoch, v.member);
                let good = (self.paid.as_ref()).is_some_and(|p| c.1.check(v, &p.slip.id()).is_ok());
                if !good || !self.records.may_vote(epoch, &member) {
                    return;
                }
                self.saw_votes = true;
                self.covers.entry(epoch).or_default().insert(member, *c);
                self.judge(cx, epoch);
            }
            Msg::Held { epoch, weight, .. } => {
                let g = self.setup.groups.iter().position(|g| g.contains(&from));
                if let Some(g) = g {
                    self.saw_votes |= weight > 0;
                    let groups = self.held.entry(epoch).or_default();
                    groups.insert(g as u32, (from, weight));
                    self.count_groups(cx);
                }
            }
            Msg::Records(r) => {
                if r.newest() > self.records.newest() {
                    self.records = r;
                    if self.check_proof() {
                        self.accept(cx, None);
                        return;
                    }
                    let epochs: Vec<u64> = self.covers.keys().copied().collect();
                    for e in epochs {
                        self.judge(cx, e);
                    }
                }
            }
            _ => {}
        }
    }

    /// The payment he took as final.
    pub fn accepted(&self) -> Option<&Arc<Slip>> {
        self.paid_at.and(self.paid.as_ref()).map(|p| &p.slip)
    }
    /// P4: hands the count to members of his own choice until enough of
    /// them have it.
    fn keep(&mut self, cx: &mut Cx<'_, Msg>) {
        let (Some(count), Some(paid)) = (&self.safe.count, &self.paid) else {
            return;
        };
        let Some((_, bytes, have)) = self.safe.purse.to_keep().next() else {
            return;
        };
        let missing = (self.setup.plan.keepers as usize).saturating_sub(have.len());
        let mut others: Vec<u32> = (0..self.setup.members())
            .filter(|m| !self.safe.tried.contains(m))
            .collect();
        cx.rng.shuffle(&mut others);
        let bytes = bytes.len() + 100;
        for m in others.into_iter().take(missing) {
            self.safe.tried.insert(m);
            let keep = Msg::Keep {
                name: cx.me.into(),
                slip: Arc::clone(&paid.slip),
                count: Arc::clone(count),
            };
            cx.send(m, bytes, keep);
        }
        cx.after(3 * SEC, 2);
    }
    fn after_paid(&mut self, cx: &mut Cx<'_, Msg>, from: u32, msg: Msg) {
        let safe = &mut self.safe;
        if safe.asleep {
            return;
        }
        match msg {
            Msg::Kept(id) => {
                safe.purse.kept(id, vote_key(from, 0));
                safe.asleep = self.setup.plan.sleep && safe.purse.to_keep().next().is_none();
            }
            Msg::Records(r) => {
                safe.purse.settle(&r);
                for c in safe.purse.to_show(&r) {
                    cx.send(self.setup.chain, c.len(), Msg::Show(c.to_vec()));
                }
            }
            _ => {}
        }
    }

    /// A phone has no records, only the proof about its own note. That it
    /// says what the records say, and nothing else, is looked at here.
    /// *Spent by this payment* is final without any vote.
    fn check_proof(&self) -> bool {
        let Some(paid) = &self.paid else { return false };
        let id = paid.slip.id();
        let r = &self.records;
        for s in &paid.slip.payment().spends {
            let mark = r.current(&s.note);
            let proof = r.prove(r.newest(), &s.note).expect("the newest record");
            assert!(
                proof.verify(&r.id(), &s.note, mark.as_ref()),
                "a true mark refused"
            );
            let other = Mark {
                version: mark.map_or(0, |m| m.version) + 1,
                state: State::Nothing,
            };
            assert!(
                !proof.verify(&r.id(), &s.note, Some(&other)),
                "a false mark proved"
            );
        }
        (paid.slip.payment().spends.iter())
            .all(|s| (r.current(&s.note)).is_some_and(|m| m.state == State::Spent(id)))
    }
    /// `count`: what made it final, if no record did.
    fn accept(&mut self, cx: &mut Cx<'_, Msg>, count: Option<Count>) {
        self.paid_at = Some(cx.now);
        self.covers.clear();
        self.held.clear();
        for m in std::mem::take(&mut self.asked) {
            cx.send(m, 40, Msg::Thanks);
        }
        cx.send(self.payer, 40, Msg::Thanks);
        let plan = &self.setup.plan;
        self.safe.asleep = plan.sleep && plan.keepers == 0;
        if let (Some(count), Some(paid), 1..) = (count, &self.paid, plan.keepers) {
            let bytes = count.to_bytes();
            let slip = Arc::clone(&paid.slip);
            // Written to the phone's disk at once.
            let step = (self.safe.purse).paid(slip, count.epoch, bytes, plan.keepers);
            let _ = step.expect("a count of one payment").written();
            self.safe.count = Some(Arc::new(count));
            self.keep(cx);
        }
    }

    /// P1 to P3 by the engine.
    fn judge(&mut self, cx: &mut Cx<'_, Msg>, epoch: u64) {
        let (Some(paid), Some(covers)) = (&self.paid, self.covers.get(&epoch)) else {
            return;
        };
        if self.paid_at.is_some() {
            return;
        }
        let slip = &paid.slip;
        let sampled = self
            .dice
            .as_ref()
            .filter(|d| d.epoch == epoch)
            .and_then(|d| d.want);
        let enough = match (self.setup.plan.sampled, sampled) {
            (true, Some(want)) => covers.len() >= want,
            _ => {
                let quorum = |e: Option<u64>| {
                    e.and_then(|e| self.records.list(e))
                        .is_some_and(|l| l.is_quorum(l.weigh(covers.keys())))
                };
                self.records
                    .judge_weights(
                        slip,
                        epoch,
                        quorum(Some(epoch)),
                        quorum(epoch.checked_sub(1)),
                    )
                    .is_ok()
            }
        };
        if !enough {
            return;
        }
        let now = T0 + cx.now / 1_000;
        let mut shown = None;
        let rule = if self.setup.plan.sampled && sampled.is_some() {
            // The groups' weights make the quorum and the opened votes
            // prove them; the record is asked by the engine. Only C1.
            self.records.judge_weights(slip, epoch, true, false).ok()
        } else {
            let count = Count {
                epoch,
                votes: covers.values().map(|(v, _)| v.clone()).collect(),
                payments: vec![Counted {
                    payment: slip.id(),
                    openings: (0..).zip(covers.values().map(|(_, o)| o.clone())).collect(),
                }],
            };
            let rule = open_unsigned(&count, |_| Some(Arc::clone(slip)), &self.records)
                .ok()
                .and_then(|o| payee_accepts(&self.records, o.first()?, now).ok());
            shown = Some(count);
            rule
        };
        if rule.is_some() {
            self.accept(cx, shown);
        }
    }

    /// Section 4: first the counters fix their sums, then the payee
    /// throws his dice.
    fn count_groups(&mut self, cx: &mut Cx<'_, Msg>) {
        let Some(paid) = &self.paid else { return };
        let Some((&epoch, held)) = self.held.iter().next_back() else {
            return;
        };
        let Some(list) = self.records.list(epoch) else {
            return;
        };
        let sum: u128 = held.values().map(|(_, w)| w).sum();
        let share = sum as f64 / list.total() as f64;
        if self.dice.as_ref().is_some_and(|d| d.epoch == epoch) || !list.is_quorum(sum) {
            return;
        }
        // Below 0.70 he waits for more; if nothing comes he takes all.
        let all = share < 0.70;
        if all && self.asks < 2 {
            return;
        }
        let id = paid.slip.id();
        let mut points: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
        if !all {
            let k = (60.0 / (1.5 * share).log2()).ceil() as u64;
            for _ in 0..k {
                let mut at = u128::from(cx.rng.below(sum as u64));
                for (g, (_, w)) in held {
                    if at < *w {
                        points.entry(*g).or_default().push(at as u64);
                        break;
                    }
                    at -= w;
                }
            }
        }
        // Points that hit the same member are opened once.
        let mut want = BTreeSet::new();
        for (g, p) in &points {
            for at in p {
                want.insert((*g, at / crate::world::BOND));
            }
        }
        for (g, (whom, _)) in held {
            let points = if all { None } else { points.remove(g) };
            if all || points.is_some() {
                let bytes = 48 + 8 * points.as_ref().map_or(0, Vec::len);
                cx.send(*whom, bytes, Msg::Open { id, epoch, points });
            }
        }
        self.covers.remove(&epoch);
        self.dice = Some(Dice {
            epoch,
            want: (!all).then_some(want.len()),
        });
    }
}

/// Sends things that look like slips.
pub struct Bot {
    pub packers: Vec<u32>,
    pub every: Us,
    pub until: Us,
}
impl Bot {
    pub fn timer(&self, cx: &mut Cx<'_, Msg>) {
        if cx.now < self.until {
            let to = self.packers[cx.rng.pick(self.packers.len())];
            cx.send(to, 7_600, Msg::Junk);
            cx.after(self.every, 1);
        }
    }
}
