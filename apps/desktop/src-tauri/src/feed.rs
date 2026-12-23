//! What really happens to a payment and to the network, for the window to
//! draw. Everything comes from the node on this computer or from the wallet;
//! nothing is guessed, and what nobody told stays missing. Only in memory:
//! which payments started here is nobody else's business.
use crate::node::Http;
use bhram_rpc as rpc;
use bhram_rpc::EventKind as E;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const PAYMENTS: usize = 200;
const STEPS: usize = 2_000;
const PULSES: usize = 300;
/// Older blocks of one answer are not worth asking about: the node is
/// catching up and nobody watches.
const LATEST: usize = 4;
/// The set of validators changes rarely.
const SET_AGE: Duration = Duration::from_secs(30);
/// Seconds the node may keep a question open; below the limit in `Http`.
const WAIT: u64 = 10;

/// Mirrors `Step` in ui/src/live.ts.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    pub ms: u64,
    #[serde(flatten)]
    pub what: What,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum What {
    Proving,
    Proved,
    Signed,
    Handed { peers: u32, quiet: bool },
    Open,
    Included {
        height: u64,
        round: u32,
        proposer: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        validators: Vec<Voter>,
        #[serde(skip_serializing_if = "Option::is_none")]
        needed: Option<u64>,
    },
    Vote { who: String, weight: u64, mine: bool, stage: u8 },
    Passed { weight: u64, needed: u64, total: u64 },
    Again { round: u32 },
    Final {
        height: u64,
        took_ms: u64,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        signers: Vec<Voter>,
    },
    Refused { reason: String },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Voter {
    pub who: String,
    pub weight: u64,
}

/// Mirrors `Pulse` in ui/src/live.ts.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pulse {
    pub ms: u64,
    #[serde(flatten)]
    pub what: Beat,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Beat {
    Joined { peer: String },
    Left { peer: String },
    /// `took_ms`: from the proposal to the end, if this node saw both.
    Block { height: u64, txs: usize, signers: Vec<String>, total: usize, took_ms: Option<u64> },
}

/// One thing for the window: a payment's step, or the network's pulse.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Step(String, Step),
    Pulse(Pulse),
}

#[derive(Default)]
struct Set {
    list: Vec<Voter>,
    owner: HashMap<String, String>,
    needed: u64,
}
/// A proposal that this node saw at the height being decided.
struct Offer {
    round: u32,
    block: String,
    txs: Vec<String>,
    ms: u64,
}

#[derive(Default)]
struct Inner {
    after: u64,
    /// The node asked is the one on this computer.
    on: bool,
    owner: Option<String>,
    steps: HashMap<String, Vec<Step>>,
    order: VecDeque<String>,
    pulses: VecDeque<Pulse>,
    set: Set,
    height: u64,
    offers: Vec<Offer>,
    /// Votes for a block at this height: they can come before the block.
    votes: Vec<(u32, String, Step)>,
    /// The same for two thirds of them.
    passed: Vec<(u32, Step)>,
}

type Tell = Box<dyn Fn(&News) + Send + Sync>;
pub struct Live {
    inner: Mutex<Inner>,
    tell: Tell,
}

impl Live {
    pub fn new(tell: Tell) -> Arc<Live> {
        Arc::new(Live { inner: Mutex::default(), tell })
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn steps(&self, payment: &str) -> Vec<Step> {
        self.lock().steps.get(payment).cloned().unwrap_or_default()
    }
    pub fn pulses(&self) -> Vec<Pulse> {
        self.lock().pulses.iter().cloned().collect()
    }

    /// Another node, or none: what the last one said is over.
    pub fn follow(&self, on: bool, owner: Option<String>) {
        let mut i = self.lock();
        i.owner = owner;
        if i.on != on {
            let steps = std::mem::take(&mut i.steps);
            let order = std::mem::take(&mut i.order);
            *i = Inner { on, owner: i.owner.take(), after: i.after, steps, order, ..Default::default() };
        }
    }
    /// The wallet was locked.
    pub fn forget(&self) {
        let mut i = self.lock();
        i.steps.clear();
        i.order.clear();
    }

    /// The wallet made this payment. The node may already have told the
    /// first steps, because sending is part of making it.
    pub fn signed(&self, payment: &str, begun: u64, sent: u64, private: bool) {
        let mut i = self.lock();
        let list = i.list(payment);
        if list.iter().any(|s| s.what == What::Signed) {
            return;
        }
        let mut first = vec![Step { ms: sent, what: What::Signed }];
        if private {
            first.splice(0..0, [Step { ms: begun, what: What::Proving }, Step { ms: sent, what: What::Proved }]);
        }
        list.splice(0..0, first);
    }
    pub fn refused(&self, payment: &str, ms: u64, reason: &str) {
        let mut i = self.lock();
        let known = i.steps.get(payment).is_some_and(|l| !l.iter().any(|s| matches!(s.what, What::Refused { .. } | What::Final { .. })));
        if known {
            let mut news = Vec::new();
            i.step(payment, Step { ms, what: What::Refused { reason: reason.into() } }, &mut news);
            drop(i);
            news.iter().for_each(|n| (self.tell)(n));
        }
    }

    /// Take in one answer. `signers` asks who signed a block, for one
    /// whose votes did not come here.
    fn take(&self, e: rpc::Events, signers: impl Fn(u64) -> Option<rpc::Block>) {
        let mut news = Vec::new();
        let finals: Vec<u64> = e.events.iter().filter_map(|e| match e.what { E::Final { height, .. } => Some(height), _ => None }).collect();
        let from = finals.len().checked_sub(LATEST).and_then(|n| finals.get(n)).copied().unwrap_or(0);
        for x in e.events {
            // Asked before the lock: nothing waits for the network inside.
            let block = match &x.what {
                E::Final { height, txs, .. } if *height >= from || !txs.is_empty() => signers(*height),
                _ => None,
            };
            let old = matches!(&x.what, E::Final { height, .. } if *height < from);
            self.lock().event(x, block, old, &mut news);
        }
        self.lock().after = e.next;
        news.iter().for_each(|n| (self.tell)(n));
    }

    /// Something was missed, most often because the node was restarted:
    /// who is connected is asked again.
    fn peers(&self, ms: u64, now: &rpc::Peers) {
        let mut i = self.lock();
        let mut had: Vec<String> = Vec::new();
        for p in &i.pulses {
            match &p.what {
                Beat::Joined { peer } if !had.contains(peer) => had.push(peer.clone()),
                Beat::Left { peer } => had.retain(|x| x != peer),
                _ => {}
            }
        }
        let is = |id: &String| now.peers.iter().any(|p| p.id == *id);
        let gone = had.iter().filter(|p| !is(p)).map(|p| Beat::Left { peer: p.clone() });
        let new = now.peers.iter().filter(|p| !had.contains(&p.id)).map(|p| Beat::Joined { peer: p.id.clone() });
        let mut news = Vec::new();
        for what in gone.chain(new).collect::<Vec<_>>() {
            i.pulse(Pulse { ms, what }, &mut news);
        }
        drop(i);
        news.iter().for_each(|n| (self.tell)(n));
    }

    fn set(&self, v: &rpc::Validators) {
        let mut i = self.lock();
        let members = || v.validators.iter().filter(|m| m.weight.0 > 0);
        i.set = Set {
            list: members().map(|m| Voter { who: m.id.clone(), weight: m.weight.0 }).collect(),
            owner: members().map(|m| (m.id.clone(), m.owner.clone())).collect(),
            needed: v.quorum.0,
        };
    }
}

impl Inner {
    fn list(&mut self, payment: &str) -> &mut Vec<Step> {
        if !self.steps.contains_key(payment) {
            self.order.push_back(payment.into());
            if self.order.len() > PAYMENTS {
                if let Some(old) = self.order.pop_front() {
                    self.steps.remove(&old);
                }
            }
        }
        self.steps.entry(payment.into()).or_default()
    }
    fn step(&mut self, payment: &str, s: Step, news: &mut Vec<News>) {
        let list = self.list(payment);
        if list.len() < STEPS {
            list.push(s.clone());
            news.push(News::Step(payment.into(), s));
        }
    }
    fn pulse(&mut self, p: Pulse, news: &mut Vec<News>) {
        if self.pulses.len() >= PULSES {
            self.pulses.pop_front();
        }
        self.pulses.push_back(p.clone());
        news.push(News::Pulse(p));
    }
    fn at(&mut self, height: u64) {
        if height > self.height {
            self.height = height;
            self.offers.clear();
            self.votes.clear();
            self.passed.clear();
        }
    }
    fn weight(&self, who: &str) -> u64 {
        self.set.list.iter().find(|v| v.who == who).map_or(0, |v| v.weight)
    }

    fn event(&mut self, x: rpc::Event, block: Option<rpc::Block>, old: bool, news: &mut Vec<News>) {
        let ms = x.ms;
        match x.what {
            E::TxHanded { tx, peers, quiet } => self.step(&tx, Step { ms, what: What::Handed { peers, quiet } }, news),
            E::TxSeenBack { tx } => {
                let known = self.steps.get(&tx).is_some_and(|l| l.iter().any(|s| s.what == What::Open));
                if !known {
                    self.step(&tx, Step { ms, what: What::Open }, news);
                }
            }
            // Final by votes: it is in no block yet, so the height is 0.
            E::TxPaid { tx, took_ms } => {
                let since = self.list(&tx).iter().find(|s| s.what == What::Signed).map(|s| ms.saturating_sub(s.ms));
                self.step(&tx, Step { ms, what: What::Final { height: 0, took_ms: since.unwrap_or(took_ms), signers: Vec::new() } }, news);
            }
            E::Proposed { height, round, proposer, block, txs } => {
                self.at(height);
                if height != self.height {
                    return;
                }
                let needed = (!self.set.list.is_empty()).then_some(self.set.needed);
                let early: Vec<Step> = self.votes.iter().filter(|v| v.0 == round && v.1 == block).map(|v| v.2.clone())
                    .chain(self.passed.iter().filter(|p| p.0 == round).map(|p| p.1.clone())).collect();
                for t in &txs {
                    let what = What::Included { height, round, proposer: proposer.clone(), validators: self.set.list.clone(), needed };
                    self.step(t, Step { ms, what }, news);
                    for v in &early {
                        self.step(t, v.clone(), news);
                    }
                }
                self.offers.push(Offer { round, block, txs, ms });
            }
            E::Vote { height, round, step, validator, weight, block: Some(b) } => {
                self.at(height);
                if height != self.height {
                    return;
                }
                let mine = self.owner.is_some() && self.set.owner.get(&validator) == self.owner.as_ref();
                let s = Step { ms, what: What::Vote { who: validator, weight: weight.0, mine, stage: if step == "prevote" { 1 } else { 2 } } };
                for t in self.txs(round, Some(&b)) {
                    self.step(&t, s.clone(), news);
                }
                self.votes.push((round, b, s));
            }
            // Two thirds accepting is only half the way.
            E::Quorum { height, round, step, weight, needed, total } if height >= self.height && step == "precommit" => {
                self.at(height);
                let s = Step { ms, what: What::Passed { weight: weight.0, needed: needed.0, total: total.0 } };
                for t in self.txs(round, None) {
                    self.step(&t, s.clone(), news);
                }
                self.passed.push((round, s));
            }
            E::RoundFailed { height, round } if height == self.height => {
                for t in self.txs(round, None) {
                    self.step(&t, Step { ms, what: What::Again { round: round.saturating_add(1) } }, news);
                }
            }
            E::Final { height, block: hash, txs, took_ms, .. } => {
                self.at(height);
                let signed: HashSet<String> = block.iter().flat_map(|b| b.signers.iter().cloned()).collect();
                for t in txs {
                    let list = self.list(&t);
                    let since = list.iter().find(|s| s.what == What::Signed).map(|s| ms.saturating_sub(s.ms));
                    let signers = signed.iter().map(|w| Voter { who: w.clone(), weight: self.weight(w) }).collect();
                    let took_ms = since.or(took_ms).unwrap_or(0);
                    self.step(&t, Step { ms, what: What::Final { height, took_ms, signers } }, news);
                }
                if old {
                    return;
                }
                if let Some(b) = block {
                    let took_ms = self.offers.iter().find(|o| o.block == hash).map(|o| ms.saturating_sub(o.ms));
                    let total = self.set.list.len().max(b.signers.len());
                    self.pulse(Pulse { ms, what: Beat::Block { height, txs: b.txs.len(), signers: b.signers, total, took_ms } }, news);
                }
            }
            E::PeerJoined { id, .. } => self.pulse(Pulse { ms, what: Beat::Joined { peer: id } }, news),
            E::PeerLeft { id } => self.pulse(Pulse { ms, what: Beat::Left { peer: id } }, news),
            E::Vote { .. } | E::Quorum { .. } | E::RoundFailed { .. } => {}
        }
    }
    /// Own payments in the proposals of a round.
    fn txs(&self, round: u32, block: Option<&str>) -> Vec<String> {
        self.offers.iter().filter(|o| o.round == round && block.is_none_or(|b| b == o.block)).flat_map(|o| o.txs.clone()).collect()
    }
}

/// Follows the node until `live` is gone.
pub fn listen(live: &Arc<Live>, http: Http) -> std::io::Result<()> {
    let live = Arc::downgrade(live);
    std::thread::Builder::new().name("bhram-feed".into()).spawn(move || {
        let mut asked: Option<Instant> = None;
        while let Some(l) = live.upgrade() {
            let (on, after) = { let i = l.lock(); (i.on, i.after) };
            drop(l);
            let answer = on.then(|| http.read::<rpc::Events>(&format!("/v1/events?after={after}&wait={WAIT}"))).flatten();
            let Some(l) = live.upgrade() else { return };
            let Some(e) = answer else {
                drop(l);
                std::thread::sleep(Duration::from_millis(500));
                continue;
            };
            // Another connection was chosen while the node was answering.
            if !l.lock().on {
                continue;
            }
            if !e.events.is_empty() && asked.is_none_or(|t| t.elapsed() >= SET_AGE) {
                if let Some(v) = http.read::<rpc::Validators>("/v1/validators") {
                    l.set(&v);
                    asked = Some(Instant::now());
                }
            }
            let missed = e.gap.then(|| e.events.last().map(|x| x.ms)).flatten();
            l.take(e, |h| http.read(&format!("/v1/block/{h}")));
            if let Some((ms, p)) = missed.zip(http.read::<rpc::Peers>("/v1/peers")) {
                l.peers(ms, &p);
            }
        }
    }).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_rpc::Micro;

    fn live() -> (Arc<Live>, Arc<Mutex<Vec<News>>>) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        (Live::new(Box::new(move |n| h.lock().unwrap().push(n.clone()))), heard)
    }
    fn events(next: u64, list: Vec<(u64, E)>) -> rpc::Events {
        rpc::Events { next, gap: false, events: list.into_iter().map(|(ms, what)| rpc::Event { seq: ms, ms, what }).collect() }
    }
    fn vote(round: u32, who: &str, step: &str, block: &str) -> E {
        E::Vote { height: 7, round, step: step.into(), validator: who.into(), weight: Micro(1), block: Some(block.into()) }
    }
    fn block() -> rpc::Block {
        rpc::Block {
            height: 7, hash: "B".into(), parent: String::new(), time_ms: 0, proposer: "v1".into(), state_root: String::new(),
            txs: vec![], signers: vec!["v1".into(), "v2".into()], round: 1, raw: String::new(), commit: None,
        }
    }
    fn names(l: &Live, id: &str) -> Vec<String> {
        l.steps(id).iter().map(|s| serde_json::to_value(s).unwrap()["what"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn a_payment_is_shown_as_it_happened() {
        let (l, heard) = live();
        l.follow(true, Some("me".into()));
        {
            let mut i = l.lock();
            i.set = Set { list: vec![Voter { who: "v1".into(), weight: 1 }, Voter { who: "v2".into(), weight: 1 }],
                owner: [("v1".to_string(), "me".to_string())].into(), needed: 2 };
        }
        l.take(events(3, vec![
            (110, E::TxHanded { tx: "t".into(), peers: 1, quiet: true }),
            (120, E::TxSeenBack { tx: "t".into() }), (121, E::TxSeenBack { tx: "t".into() }),
            (130, E::Proposed { height: 7, round: 0, proposer: "v2".into(), block: "A".into(), txs: vec!["t".into()] }),
            (140, vote(0, "v1", "prevote", "A")),
            (150, E::RoundFailed { height: 7, round: 0 }),
            // The vote overtakes the block; one for another block is not ours.
            (160, vote(1, "v2", "prevote", "B")), (161, vote(1, "v1", "prevote", "X")),
            (170, E::Proposed { height: 7, round: 1, proposer: "v1".into(), block: "B".into(), txs: vec!["t".into()] }),
            (180, E::Quorum { height: 7, round: 1, step: "prevote".into(), weight: Micro(2), needed: Micro(2), total: Micro(2) }),
            (190, vote(1, "v1", "precommit", "B")),
            (200, E::Quorum { height: 7, round: 1, step: "precommit".into(), weight: Micro(2), needed: Micro(2), total: Micro(2) }),
        ]), |_| None);
        // The wallet reports after the node: the order is still right.
        l.signed("t", 50, 100, true);
        l.signed("t", 50, 100, true);
        l.take(events(4, vec![(300, E::Final { height: 7, round: Some(1), block: "B".into(), txs: vec!["t".into()], took_ms: Some(999) })]), |_| Some(block()));
        assert_eq!(names(&l, "t"), ["proving", "proved", "signed", "handed", "open", "included", "vote", "again", "included", "vote", "vote", "passed", "final"]);
        let all = l.steps("t");
        assert!(matches!(&all[6].what, What::Vote { mine: true, stage: 1, .. }));
        assert!(matches!(&all[12].what, What::Final { took_ms: 200, signers, .. } if signers.len() == 2));
        let last = serde_json::to_value(&all[12]).unwrap();
        assert_eq!((last["ms"].as_u64(), last["what"].as_str(), last["tookMs"].as_u64()), (Some(300), Some("final"), Some(200)));
        assert_eq!(l.pulses(), vec![Pulse { ms: 300, what: Beat::Block { height: 7, txs: 0, signers: vec!["v1".into(), "v2".into()], total: 2, took_ms: Some(130) } }]);
        assert_eq!(heard.lock().unwrap().len(), 11, "every step but the wallet's own three, and the block");
        assert_eq!(l.lock().after, 4);
        l.refused("t", 400, "no");
        assert_eq!(names(&l, "t").len(), 13, "final is final");
        l.forget();
        assert!(l.steps("t").is_empty() && l.pulses().len() == 1);
    }

    /// Votes travel faster than blocks: all of it may be there first.
    #[test]
    fn a_block_that_comes_last_still_shows_its_votes() {
        let (l, _) = live();
        l.follow(true, None);
        l.take(events(5, vec![
            (1, vote(0, "v1", "precommit", "A")),
            (2, E::Quorum { height: 7, round: 0, step: "precommit".into(), weight: Micro(1), needed: Micro(1), total: Micro(1) }),
            (3, E::Proposed { height: 7, round: 0, proposer: "v1".into(), block: "A".into(), txs: vec!["t".into()] }),
        ]), |_| None);
        assert_eq!(names(&l, "t"), ["included", "vote", "passed"]);
    }

    #[test]
    fn catching_up_does_not_ask_for_every_block() {
        let (l, _) = live();
        l.follow(true, None);
        let asked = Mutex::new(0);
        let list = (1..=100).map(|n| (n, E::Final { height: n, round: None, block: String::new(), txs: vec![], took_ms: None })).collect();
        l.take(events(100, list), |h| { *asked.lock().unwrap() += 1; Some(rpc::Block { height: h, ..block() }) });
        assert_eq!((*asked.lock().unwrap(), l.pulses().len()), (LATEST, LATEST));
        // The node was restarted with another circle.
        l.take(events(101, vec![(200, E::PeerJoined { id: "a".into(), inbound: true }), (201, E::PeerJoined { id: "b".into(), inbound: true })]), |_| None);
        let peer = |id: &str| rpc::Peer { id: id.into(), inbound: false, address: None, connected_secs: 1, height: 1, rtt_ms: None };
        l.peers(300, &rpc::Peers { count: 2, peers: vec![peer("b"), peer("c")], me: None });
        let last: Vec<Beat> = l.pulses().into_iter().skip(LATEST + 2).map(|p| p.what).collect();
        assert_eq!(last, vec![Beat::Left { peer: "a".into() }, Beat::Joined { peer: "c".into() }]);
        // A payment nobody here made has no steps to refuse.
        l.refused("t", 1, "no");
        assert!(l.steps("t").is_empty());
        l.follow(false, None);
        assert!(l.pulses().is_empty(), "another node knows nothing of these");
    }
}
