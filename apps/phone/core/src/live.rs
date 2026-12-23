//! A payment on its way, from what the node really saw: who has it, which
//! block it stands in, which validator accepted and signed that block. The
//! node says all this; whether the payment is final, the wallet proves for
//! itself. Nothing is made up: what nobody told stays dark.
//!
//! A node of one's own tells every step (`/v1/events`). A public one keeps
//! that to itself; then only the state and the finished block are asked for.
use crate::types::PaymentState;
use crate::route::Link;
use crate::{broken, short_address, PhoneWallet, Result};
use serde::{Deserialize, Deserializer};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// Seconds the node may keep a question open.
const WAIT: u32 = 8;
const MAX_STEPS: usize = 2_000;
const MAX_PILLARS: usize = 120;
/// Steps that come too fast are shown in their order, a moment later.
const LONGEST_GAP_MS: u64 = 1_500;

// ---- what the node says ----

pub(crate) fn micro<'de, D: Deserializer<'de>>(d: D) -> core::result::Result<u64, D::Error> {
    String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
}
#[derive(Deserialize)]
struct Events { next: u64, #[serde(default)] gap: bool, events: Vec<Event> }
#[derive(Deserialize)]
struct Event { ms: u64, #[serde(flatten)] what: Kind }
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Kind {
    TxHanded { tx: String, peers: u32 },
    TxSeenBack { tx: String },
    Proposed { height: u64, round: u32, block: String, txs: Vec<String> },
    Vote { height: u64, round: u32, step: String, validator: String, #[serde(deserialize_with = "micro")] weight: u64, block: Option<String> },
    Quorum { height: u64, round: u32, step: String, #[serde(deserialize_with = "micro")] needed: u64 },
    Final { height: u64, txs: Vec<String>, took_ms: Option<u64> },
    RoundFailed { height: u64, round: u32 },
    #[serde(other)] Else,
}
#[derive(Deserialize)]
struct Set { #[serde(deserialize_with = "micro")] quorum: u64, validators: Vec<Member> }
#[derive(Deserialize)]
struct Member { id: String, #[serde(deserialize_with = "micro")] weight: u64 }
#[derive(Deserialize)]
struct Block { signers: Vec<String> }
#[derive(Deserialize)]
struct Tx { state: String, height: Option<u64> }

// ---- what is kept ----

#[derive(Clone, Debug, PartialEq)]
enum What {
    Signed,
    Handed(u32),
    Everywhere,
    /// In a proposed block.
    Included(u64),
    Accepts(String),
    Signs(String),
    TwoThirds,
    Again,
    Final { height: u64, took_ms: Option<u64>, signers: Vec<String> },
}
#[derive(Clone, Debug, PartialEq)]
struct Step { ms: u64, what: What }
struct Offer { round: u32, block: String, mine: bool }

#[derive(Default)]
struct State {
    after: u64,
    /// None: not asked yet. False: this node does not tell.
    tells: Option<bool>,
    voters: Vec<(String, u64)>,
    needed: u64,
    height: u64,
    offers: Vec<Offer>,
    /// Votes and two thirds can arrive before the block they are for.
    votes: Vec<(u32, String, Step)>,
    passed: Vec<(u32, u64)>,
    steps: Vec<Step>,
    // Playing.
    at: usize,
    shown_ms: u64,
    slow: bool,
}

/// Follows one payment. `listen` belongs on a thread of its own, `look` can
/// be called for every picture.
#[derive(uniffi::Object)]
pub struct Passage { payment: String, to: String, link: Link, state: Mutex<State> }

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WayPoint { Signed, Handed, InBlock, Agreed, Again, Final, Refused }
/// One validator. `width`: against the heaviest one, 0 to 1.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Pillar { pub who: String, pub width: f32, pub accepts: bool, pub signed: bool }
/// A step at its real time; `at`: 0 to 1 on the line. No name: one vote.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Mark { pub at: f32, pub name: Option<String> }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PassageView {
    pub scene: WayPoint,
    pub height: Option<u64>,
    /// Computers that have it, and whether it came back from someone else.
    pub peers: u32,
    pub everywhere: bool,
    pub pillars: Vec<Pillar>,
    /// Share of the vote that signed, and the share that is needed.
    pub signed: f32,
    pub needed: Option<f32>,
    pub marks: Vec<Mark>,
    /// Three lines: this phone, the validators, the other end.
    pub here: String,
    pub middle: String,
    pub there: String,
    pub took: Option<String>,
    /// Nothing more will come and all of it was shown.
    pub over: bool,
}

#[uniffi::export]
impl Passage {
    #[uniffi::constructor]
    pub fn new(wallet: Arc<PhoneWallet>, payment: &str, to: &str) -> Self {
        Self { payment: payment.into(), to: to.into(), link: wallet.link.clone(), state: Mutex::new(State::default()) }
    }
    /// Asks the node once and waits up to ten seconds. False: nothing more
    /// will come. Call again until then, with a short pause if it took no
    /// time.
    pub fn listen(&self) -> Result<bool> {
        let (tells, after, known) = { let s = self.lock()?; (s.tells, s.after, !s.voters.is_empty()) };
        if !known {
            if let Some(v) = self.get::<Set>("/v1/validators") { self.lock()?.set(v); }
        }
        if tells != Some(false) {
            // The first question only collects what is there already.
            let wait = if tells.is_none() { 0 } else { WAIT };
            match self.link.0.get(format!("/v1/events?after={after}&wait={wait}")) {
                Ok(r) if r.status == 200 => if let Ok(e) = serde_json::from_slice::<Events>(&r.body) {
                    let done = e.events.iter().find_map(|x| match &x.what { Kind::Final { height, txs, .. } if txs.contains(&self.payment) => Some(*height), _ => None });
                    let signers = done.and_then(|h| self.get::<Block>(&format!("/v1/block/{h}"))).map(|b| b.signers).unwrap_or_default();
                    let mut s = self.lock()?;
                    s.tells = Some(true);
                    s.take(&self.payment, e, &signers);
                    return Ok(!s.finished());
                },
                Ok(r) if r.status == 404 => self.lock()?.tells = Some(false),
                _ => return Ok(true),
            }
        }
        // A public node: only what anyone may ask.
        let Some(t) = self.get::<Tx>(&format!("/v1/tx/{}", self.payment)) else { return Ok(true) };
        if t.state != "final" { return Ok(true); }
        let Some(h) = t.height else { return Ok(true) };
        let signers = self.get::<Block>(&format!("/v1/block/{h}")).map(|b| b.signers).unwrap_or_default();
        let mut s = self.lock()?;
        // Nobody told when; the line of times stays empty.
        s.add(Step { ms: 0, what: What::Included(h) });
        s.add(Step { ms: 0, what: What::Final { height: h, took_ms: None, signers } });
        Ok(false)
    }
    /// The picture for this moment. `state`: what the wallet itself knows.
    pub fn look(&self, now_ms: u64, state: PaymentState) -> Result<PassageView> { Ok(self.lock()?.look(now_ms, state, &self.to)) }
    /// From the start, slowly.
    pub fn again(&self, now_ms: u64) -> Result<()> { let mut s = self.lock()?; s.at = 0; s.shown_ms = now_ms; s.slow = true; Ok(()) }
}
impl Passage {
    fn lock(&self) -> Result<MutexGuard<'_, State>> { self.state.lock().map_err(broken) }
    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Option<T> {
        let r = self.link.0.get(path.into()).ok().filter(|r| r.status == 200)?;
        serde_json::from_slice(&r.body).ok()
    }
}

impl State {
    fn set(&mut self, v: Set) {
        self.needed = v.quorum;
        self.voters = v.validators.into_iter().filter(|m| m.weight > 0).map(|m| (m.id, m.weight)).collect();
    }
    fn add(&mut self, s: Step) {
        if self.steps.is_empty() && s.what != What::Signed { self.steps.push(Step { ms: s.ms, what: What::Signed }); }
        if self.steps.len() < MAX_STEPS && !self.finished() { self.steps.push(s); }
    }
    fn finished(&self) -> bool { matches!(self.steps.last(), Some(Step { what: What::Final { .. }, .. })) }
    fn at(&mut self, height: u64) {
        if height > self.height { self.height = height; self.offers.clear(); self.votes.clear(); self.passed.clear(); }
    }
    fn mine(&self, round: u32, block: Option<&str>) -> bool { self.offers.iter().any(|o| o.mine && o.round == round && block.is_none_or(|b| b == o.block)) }

    fn take(&mut self, id: &String, e: Events, signers: &[String]) {
        for x in e.events {
            let ms = x.ms;
            match x.what {
                Kind::TxHanded { tx, peers } if tx == *id => self.add(Step { ms, what: What::Handed(peers) }),
                Kind::TxSeenBack { tx } if tx == *id && !self.steps.iter().any(|s| s.what == What::Everywhere) => self.add(Step { ms, what: What::Everywhere }),
                Kind::Proposed { height, round, block, txs } => {
                    self.at(height);
                    if height != self.height { continue; }
                    let mine = txs.contains(id);
                    if mine {
                        self.add(Step { ms, what: What::Included(height) });
                        let early: Vec<Step> = self.votes.iter().filter(|v| v.0 == round && v.1 == block).map(|v| v.2.clone()).collect();
                        for s in early { self.add(s); }
                        if let Some(ms) = self.passed.iter().find(|p| p.0 == round).map(|p| p.1) { self.add(Step { ms, what: What::TwoThirds }); }
                    }
                    self.offers.push(Offer { round, block, mine });
                }
                Kind::Vote { height, round, step, validator, weight, block: Some(b) } => {
                    self.at(height);
                    if height != self.height { continue; }
                    // A validator this phone did not know yet.
                    if !self.voters.iter().any(|v| v.0 == validator) && weight > 0 { self.voters.push((validator.clone(), weight)); }
                    let s = Step { ms, what: if step == "prevote" { What::Accepts(validator) } else { What::Signs(validator) } };
                    if self.mine(round, Some(&b)) { self.add(s.clone()); }
                    self.votes.push((round, b, s));
                }
                // Two thirds accepting is only half the way.
                Kind::Quorum { height, round, step, needed } if step == "precommit" => {
                    self.at(height);
                    if height != self.height { continue; }
                    self.needed = needed;
                    if self.mine(round, None) { self.add(Step { ms, what: What::TwoThirds }); }
                    self.passed.push((round, ms));
                }
                Kind::RoundFailed { height, round } if height == self.height && self.mine(round, None) => self.add(Step { ms, what: What::Again }),
                Kind::Final { height, txs, took_ms } => {
                    self.at(height);
                    if txs.contains(id) {
                        self.add(Step { ms, what: What::Final { height, took_ms, signers: signers.to_vec() } });
                    }
                }
                _ => {}
            }
        }
        // After a gap some steps are simply missing; the end still comes.
        let _ = e.gap;
        self.after = e.next;
    }

    fn look(&mut self, now: u64, state: PaymentState, to: &str) -> PassageView {
        while let Some(next) = self.steps.get(self.at) {
            let before = self.at.checked_sub(1).and_then(|i| self.steps.get(i));
            let gap = before.map_or(0, |b| next.ms.saturating_sub(b.ms).min(LONGEST_GAP_MS)).saturating_mul(if self.slow { 5 } else { 2 }) / 2;
            if before.is_some() && now.saturating_sub(self.shown_ms) < gap { break; }
            self.shown_ms = if before.is_some() { self.shown_ms.saturating_add(gap).min(now) } else { now };
            self.at = self.at.saturating_add(1);
        }
        let shown = self.steps.get(..self.at).unwrap_or_default();
        let (mut scene, mut height, mut peers, mut everywhere) = (WayPoint::Signed, None, 0, false);
        let (mut accepts, mut signed): (BTreeSet<&str>, BTreeSet<&str>) = (BTreeSet::new(), BTreeSet::new());
        let mut took = None;
        for s in shown {
            match &s.what {
                What::Signed => {}
                What::Handed(n) => { peers = *n; if scene == WayPoint::Signed { scene = WayPoint::Handed; } }
                What::Everywhere => everywhere = true,
                What::Included(h) => { height = Some(*h); accepts.clear(); signed.clear(); scene = WayPoint::InBlock; }
                What::Accepts(w) => { accepts.insert(w); }
                What::Signs(w) => { accepts.insert(w); signed.insert(w); }
                What::TwoThirds => scene = WayPoint::Agreed,
                What::Again => { accepts.clear(); signed.clear(); scene = WayPoint::Again; }
                What::Final { height: h, took_ms, signers } => {
                    height = Some(*h); took = *took_ms; scene = WayPoint::Final;
                    // The block's own signatures, for votes nobody told of.
                    for w in signers { accepts.insert(w); signed.insert(w); }
                }
            }
        }
        // The wallet's own proof comes before anything a node says.
        let told = self.steps.len() == self.at;
        if state == PaymentState::Refused { scene = WayPoint::Refused; } else if state == PaymentState::Final && told { scene = WayPoint::Final; }
        let weights: BTreeMap<&str, u64> = self.voters.iter().map(|(w, n)| (w.as_str(), *n)).collect();
        let all: u64 = weights.values().fold(0, |a, b| a.saturating_add(*b));
        let yes: u64 = signed.iter().filter_map(|w| weights.get(w)).fold(0, |a, b| a.saturating_add(*b));
        #[allow(clippy::cast_precision_loss)]
        let part = |n: u64, of: u64| if of == 0 { 0.0 } else { (n as f64 / of as f64) as f32 };
        let most = weights.values().copied().max().unwrap_or(1);
        let pillars: Vec<Pillar> = self.voters.iter().take(MAX_PILLARS).map(|(w, n)| Pillar { who: w.clone(), width: part(*n, most).sqrt(), accepts: accepts.contains(w.as_str()), signed: signed.contains(w.as_str()) }).collect();
        let n = self.voters.len();
        let even = self.voters.windows(2).all(|p| p.first().map(|a| a.1) == p.last().map(|b| b.1));
        let of = if even { format!("{} of {n} signed", signed.len()) } else { format!("{}% of the vote signed", yes.saturating_mul(100).checked_div(all).unwrap_or(0)) };
        let middle = match scene {
            WayPoint::Refused => "Refused".into(),
            WayPoint::Agreed | WayPoint::Final if !signed.is_empty() => format!("{of}, more than two thirds of the vote"),
            WayPoint::Agreed | WayPoint::Final => "More than two thirds of the vote agreed".into(),
            WayPoint::Again => "Not enough agreed on that block. The next one is on its way".into(),
            WayPoint::InBlock if !signed.is_empty() => of,
            WayPoint::InBlock if !accepts.is_empty() => format!("{} of {n} accept the block", accepts.len()),
            WayPoint::InBlock => height.map_or_else(String::new, |h| format!("In block {h}")),
            _ if n > 1 => format!("{n} validators: more than two thirds of the vote must agree"),
            _ if n == 1 => "1 validator must agree".into(),
            _ => "Waiting for validators".into(),
        };
        let here = match peers { 0 => "Signed by you".into(), 1 => "Signed by you. One computer has it".into(), n => format!("Signed by you. {n} computers have it") };
        let over = told && (self.finished() || matches!(state, PaymentState::Final | PaymentState::Refused));
        PassageView { scene, height, peers, everywhere, pillars, signed: part(yes, all), needed: (self.needed > 0 && all > 0).then(|| part(self.needed, all)),
            marks: marks(shown, over), here, middle, there: short_address(to),
            took: took.filter(|_| over).map(|ms| format!("Final {}.{:02} seconds after it was handed in", ms / 1000, ms % 1000 / 10)), over }
    }
}
fn marks(shown: &[Step], over: bool) -> Vec<Mark> {
    let (Some(a), Some(z)) = (shown.first(), shown.last()) else { return Vec::new() };
    if a.ms == 0 { return Vec::new(); }
    let span = z.ms.saturating_sub(a.ms).max(1_000).saturating_mul(if over { 100 } else { 120 }) / 100;
    shown.iter().map(|s| {
        #[allow(clippy::cast_precision_loss)]
        let at = (s.ms.saturating_sub(a.ms) as f32 / span as f32).min(1.0);
        let name = match &s.what {
            What::Signed => "Signed", What::Handed(_) => "Handed on", What::Everywhere => "Known everywhere", What::Included(_) => "In a block",
            What::TwoThirds => "Two thirds", What::Again => "New round", What::Final { .. } => "Final",
            What::Accepts(_) | What::Signs(_) => return Mark { at, name: None },
        };
        Mark { at, name: Some(name.into()) }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceError, NodeLink, NodeReply};

    struct Told(Mutex<Vec<(&'static str, u16, String)>>);
    impl NodeLink for Told {
        fn get(&self, path: String) -> core::result::Result<NodeReply, DeviceError> {
            let all = self.0.lock().unwrap();
            let (_, status, body) = all.iter().find(|(p, ..)| path.starts_with(p)).ok_or(DeviceError::Failed { reason: "nothing".into() })?;
            Ok(NodeReply { status: *status, body: body.clone().into_bytes() })
        }
        fn post(&self, _: String, _: String) -> core::result::Result<NodeReply, DeviceError> { Err(DeviceError::Failed { reason: "no".into() }) }
    }
    const SET: &str = r#"{"height":7,"total_weight":"3","quorum":"3","validators":[{"id":"a","weight":"1","bond":null},{"id":"b","weight":"1"},{"id":"c","weight":"1"},{"id":"out","weight":"0"}],"raw":""}"#;
    fn passage(answers: Vec<(&'static str, u16, String)>) -> Passage {
        Passage { payment: "p".into(), to: "bhr1zzzzzzzzzzzzzzzzzzzzzzzzz".into(), link: Link::new(Arc::new(Told(Mutex::new(answers)))), state: Mutex::new(State::default()) }
    }

    #[test]
    fn a_payment_is_shown_as_it_happened() {
        let vote = |ms: u64, step: &str, who: &str| format!(r#"{{"seq":1,"ms":{ms},"kind":"vote","height":7,"round":0,"step":"{step}","validator":"{who}","weight":"1","block":"B"}}"#);
        let events = [r#"{"seq":1,"ms":1000,"kind":"tx_handed","tx":"p","peers":3,"quiet":false}"#.into(), r#"{"seq":1,"ms":1010,"kind":"peer_joined","id":"x","inbound":true}"#.into(),
            r#"{"seq":1,"ms":1050,"kind":"tx_seen_back","tx":"p"}"#.into(),
            // This vote is here before the block it is for.
            vote(1090, "prevote", "a"), r#"{"seq":1,"ms":1100,"kind":"proposed","height":7,"round":0,"proposer":"a","block":"B","txs":["p"]}"#.into(),
            vote(1200, "prevote", "b"), vote(1300, "precommit", "a"), vote(1310, "precommit", "b"),
            r#"{"seq":1,"ms":1320,"kind":"quorum","height":7,"round":0,"step":"precommit","weight":"3","needed":"3","total":"3"}"#.into(),
            r#"{"seq":1,"ms":1400,"kind":"final","height":7,"round":0,"block":"B","txs":["p"],"took_ms":412}"#.into()].join(",");
        let p = passage(vec![("/v1/validators", 200, SET.into()), ("/v1/events", 200, format!(r#"{{"next":9,"gap":false,"events":[{events}]}}"#)),
            ("/v1/block/7", 200, r#"{"signers":["a","b","c"],"height":7}"#.into())]);
        assert!(!p.listen().unwrap(), "it is over");
        let first = p.look(50_000, PaymentState::Pending).unwrap();
        assert_eq!((first.scene, first.peers, first.pillars.len(), first.over), (WayPoint::Handed, 3, 3, false));
        let mut seen = vec![first.scene];
        let mut t = 50_000;
        let end = loop { t += 10; let v = p.look(t, PaymentState::Pending).unwrap(); if seen.last() != Some(&v.scene) { seen.push(v.scene); } if v.over { break v; } assert!(t < 60_000); };
        assert_eq!(seen, [WayPoint::Handed, WayPoint::InBlock, WayPoint::Agreed, WayPoint::Final]);
        assert_eq!((end.height, end.everywhere, end.signed, end.took.as_deref()), (Some(7), true, 1.0, Some("Final 0.41 seconds after it was handed in")));
        assert_eq!(end.middle, "3 of 3 signed, more than two thirds of the vote");
        assert!(end.marks.iter().filter(|m| m.name.is_none()).count() == 4 && end.marks.last().unwrap().at <= 1.0);
        p.again(t).unwrap();
        assert!(!p.look(t + 1, PaymentState::Final).unwrap().over, "played once more");
    }
    #[test]
    fn a_node_that_keeps_quiet_shows_only_the_end() {
        let p = passage(vec![("/v1/validators", 200, SET.into()), ("/v1/events", 404, String::new()), ("/v1/tx/p", 200, r#"{"state":"pending","height":null}"#.into())]);
        assert!(p.listen().unwrap());
        let v = p.look(5, PaymentState::Pending).unwrap();
        assert_eq!((v.scene, v.signed, v.marks.len(), v.over), (WayPoint::Signed, 0.0, 0, false));
        // The wallet's proof counts also when the node never says it.
        assert_eq!(p.look(6, PaymentState::Final).unwrap().scene, WayPoint::Final);
        assert_eq!(p.look(6, PaymentState::Refused).unwrap().scene, WayPoint::Refused);
        let p = passage(vec![("/v1/events", 404, String::new()), ("/v1/tx/p", 200, r#"{"state":"final","height":4}"#.into()), ("/v1/block/4", 200, r#"{"signers":["a"]}"#.into())]);
        assert!(!p.listen().unwrap());
        let v = p.look(5, PaymentState::Pending).unwrap();
        assert_eq!((v.scene, v.height, v.marks.len(), v.over), (WayPoint::Final, Some(4), 0, true));
    }
    #[test]
    fn a_failed_round_is_said() {
        let e = r#"{"next":3,"gap":false,"events":[{"seq":1,"ms":5,"kind":"proposed","height":7,"round":0,"proposer":"a","block":"B","txs":["p"]},{"seq":2,"ms":6,"kind":"round_failed","height":7,"round":0}]}"#;
        let p = passage(vec![("/v1/validators", 200, SET.into()), ("/v1/events", 200, e.into())]);
        assert!(p.listen().unwrap());
        p.look(1, PaymentState::Pending).unwrap();
        assert_eq!(p.look(3_000, PaymentState::Pending).unwrap().scene, WayPoint::Again);
    }
}
