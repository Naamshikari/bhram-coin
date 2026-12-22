use crate::carrier::{Carrier, Fault, Isolation, State};
use crate::http::{self, Reply};
use crate::route::{Route, Target};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

const MAX_ACCOUNTS: usize = 1024;
const MAX_HELD: usize = 4096;
const MAX_FILE: u64 = 1024 * 1024;
const SUBMIT: &str = "/v1/tx";

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Until the route is ready.
    pub start: Duration,
    /// Until the node is connected.
    pub dial: Duration,
    /// From connected until the whole answer is here.
    pub answer: Duration,
    /// How often [`Privnet::pay`] sends the same bytes.
    pub tries: u32,
    /// Wait after the first try; doubles each time, plus a random part.
    pub pause: Duration,
    pub max_answer: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(180),
            dial: Duration::from_secs(90),
            answer: Duration::from_secs(120),
            tries: 4,
            pause: Duration::from_secs(2),
            max_answer: 24 * 1024 * 1024,
        }
    }
}

/// What the person said yes to when leaving Tor or Nym.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    No,
    /// Use the normal route from now on. Payments already handed to Tor
    /// or Nym still never go out the normal way.
    NewPayments,
    /// Those too.
    WaitingPaymentsToo,
}

#[derive(Debug, thiserror::Error)]
pub enum SwitchError {
    #[error("the normal route shows your internet address to the node; the person must agree first")]
    NeedsConsent,
    #[error("this version of the app has no {0} route")]
    NotInThisBuild(Route),
    #[error("the choice could not be saved: {0}")]
    NotSaved(String),
}
/// The saved choice cannot be read. Assuming "normal" could expose
/// someone who chose Tor, so nothing starts.
#[derive(Debug, thiserror::Error)]
#[error("the saved connection choice cannot be read: {0}")]
pub struct OpenError(pub String);

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The node decided; its answer says how.
    Answered(Reply),
    /// The node may have it. Pending, never failed: send the same bytes
    /// again later.
    Pending(Fault),
    /// Certain that nothing was sent. Sending the same bytes later is
    /// still the right thing.
    NotSent(Fault),
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    route: Route,
    /// Payments sent by Tor or Nym and not yet settled, newest last.
    #[serde(default)]
    held: VecDeque<(String, Route)>,
}

struct Inner {
    carriers: Vec<Arc<dyn Carrier>>,
    nodes: Vec<Target>,
    limits: Limits,
    file: Option<PathBuf>,
    saved: Mutex<Saved>,
    accounts: Mutex<HashMap<[u8; 32], Isolation>>,
    state: watch::Sender<State>,
    follow: Mutex<Option<JoinHandle<()>>>,
    /// Starting and switching never overlap.
    turn: tokio::sync::Mutex<()>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(t) = lock(&self.follow).take() {
            t.abort();
        }
    }
}

/// The wallet's connection to the network. Cheap to clone.
#[derive(Clone)]
pub struct Privnet(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
fn sha(b: &[u8]) -> [u8; 32] {
    Sha3_256::digest(b).into()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
fn no_answer_in(d: Duration) -> String {
    format!("nothing for {} s", d.as_secs_f32())
}

impl Privnet {
    /// `file` keeps the chosen route. `carriers` are the routes this
    /// build has; a node is used only on the route its address is for.
    pub fn open(
        file: Option<PathBuf>,
        nodes: Vec<Target>,
        carriers: Vec<Arc<dyn Carrier>>,
        limits: Limits,
    ) -> Result<Self, OpenError> {
        let saved = match &file {
            Some(p) => load(p)?,
            None => Saved::default(),
        };
        Ok(Self(Arc::new(Inner {
            carriers,
            nodes,
            limits,
            file,
            saved: Mutex::new(saved),
            accounts: Mutex::default(),
            state: watch::Sender::new(State::Off),
            follow: Mutex::default(),
            turn: tokio::sync::Mutex::default(),
        })))
    }

    pub fn route(&self) -> Route {
        lock(&self.0.saved).route
    }
    pub fn state(&self) -> State {
        self.0.state.borrow().clone()
    }
    /// For a screen that follows along.
    pub fn watch(&self) -> watch::Receiver<State> {
        self.0.state.subscribe()
    }

    /// Connect the chosen route, or fail within [`Limits::start`]. A
    /// failure changes nothing about which route is chosen.
    pub async fn start(&self) -> Result<(), Fault> {
        let _turn = self.0.turn.lock().await;
        let i = &self.0;
        let route = self.route();
        let Some(c) = i.carrier(route) else {
            let why = format!("this version of the app has no {route} route");
            i.state.send_replace(State::Failed(why.clone()));
            return Err(Fault::NotSent(why));
        };
        i.follow(&c);
        let r = match timeout(i.limits.start, c.start()).await {
            Ok(r) => r,
            Err(_) => {
                let waited = i.limits.start.as_secs_f32();
                let doing = match &*c.state().borrow() {
                    State::Connecting { percent, what } => format!(" ({percent}%, {what})"),
                    _ => String::new(),
                };
                Err(Fault::NotSent(format!("{route} was not ready after {waited} s{doing}")))
            }
        };
        match &r {
            Ok(()) => drop(i.state.send_replace(State::Ready)),
            Err(e) => {
                i.unfollow();
                let _ = timeout(Duration::from_secs(5), c.stop()).await;
                i.state.send_replace(State::Failed(e.to_string()));
            }
        }
        r
    }

    /// Choose another route. The only way a route ever changes. Call
    /// [`Privnet::start`] afterwards.
    pub async fn switch(&self, to: Route, consent: Consent) -> Result<(), SwitchError> {
        let _turn = self.0.turn.lock().await;
        let i = &self.0;
        let from = self.route();
        if i.carrier(to).is_none() {
            return Err(SwitchError::NotInThisBuild(to));
        }
        if from.hides_address() && !to.hides_address() && consent == Consent::No {
            return Err(SwitchError::NeedsConsent);
        }
        i.save(|s| {
            s.route = to;
            if consent == Consent::WaitingPaymentsToo {
                s.held.clear();
            }
        })
        .map_err(SwitchError::NotSaved)?;
        if from != to {
            i.unfollow();
            i.state.send_replace(State::Off);
            lock(&i.accounts).clear();
            if let Some(c) = i.carrier(from) {
                let _ = timeout(Duration::from_secs(5), c.stop()).await;
            }
        }
        Ok(())
    }

    pub async fn stop(&self) {
        let _turn = self.0.turn.lock().await;
        self.0.unfollow();
        if let Some(c) = self.0.carrier(self.route()) {
            let _ = timeout(Duration::from_secs(5), c.stop()).await;
        }
        self.0.state.send_replace(State::Off);
    }

    /// Questions about one account. Every account has its own circuit.
    pub fn account(&self, address: &str) -> Result<Session, Fault> {
        let mut all = lock(&self.0.accounts);
        let key = sha(address.as_bytes());
        let apart = match all.get(&key) {
            Some(a) => *a,
            None => {
                if all.len() >= MAX_ACCOUNTS {
                    all.clear();
                }
                let a = Isolation::fresh()?;
                all.insert(key, a);
                a
            }
        };
        Ok(Session { net: self.0.clone(), apart })
    }
    /// Questions that belong to no account.
    pub fn general(&self) -> Result<Session, Fault> {
        self.account("")
    }

    /// Send one signed transaction, trying again with the identical
    /// bytes on a new circuit until the node answers or the tries are
    /// used up.
    pub async fn pay(&self, raw: &[u8]) -> Outcome {
        let body = Bytes::from(format!("{{\"raw\":\"{}\"}}", hex(raw)));
        let mut last = Fault::NotSent("no try was allowed".into());
        let mut maybe = false;
        let mut pause = self.0.limits.pause;
        for n in 0..self.0.limits.tries {
            if n > 0 {
                tokio::time::sleep(pause + jitter(pause)).await;
                pause = pause.saturating_mul(2);
            }
            match self.0.submit(body.clone()).await {
                Ok(r) if r.status == 200 || decided(r.status) => return Outcome::Answered(r),
                Ok(r) => {
                    maybe = true;
                    last = Fault::NoAnswer(format!("the node is busy ({})", r.status));
                }
                Err(e @ Fault::NeedsConsent(_)) => {
                    return if maybe { Outcome::Pending(e) } else { Outcome::NotSent(e) }
                }
                Err(e) => {
                    maybe |= e.maybe_sent();
                    last = e;
                }
            }
        }
        if maybe {
            Outcome::Pending(last)
        } else {
            Outcome::NotSent(last)
        }
    }

    /// The payment is final or refused: it needs no guarding any more.
    pub fn settled(&self, raw: &[u8]) -> Result<(), String> {
        let id = hex(&sha(hex(raw).as_bytes()));
        if !lock(&self.0.saved).held.iter().any(|(h, _)| *h == id) {
            return Ok(());
        }
        self.0.save(|s| s.held.retain(|(h, _)| *h != id))
    }
}

/// Client errors are decisions, except "wait" and "too slow".
fn decided(status: u16) -> bool {
    (400..500).contains(&status) && status != 408 && status != 429
}
fn jitter(max: Duration) -> Duration {
    let mut b = [0u8; 2];
    let _ = getrandom::fill(&mut b);
    max.mul_f32(f32::from(u16::from_le_bytes(b)) / f32::from(u16::MAX))
}

fn load(p: &std::path::Path) -> Result<Saved, OpenError> {
    use std::io::Read;
    let f = match std::fs::File::open(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Saved::default()),
        r => r.map_err(|e| OpenError(e.to_string()))?,
    };
    let mut b = Vec::new();
    f.take(MAX_FILE).read_to_end(&mut b).map_err(|e| OpenError(e.to_string()))?;
    serde_json::from_slice(&b).map_err(|e| OpenError(e.to_string()))
}

impl Inner {
    fn carrier(&self, r: Route) -> Option<Arc<dyn Carrier>> {
        self.carriers.iter().find(|c| c.route() == r).cloned()
    }
    /// Write first, then believe it.
    fn save(&self, change: impl FnOnce(&mut Saved)) -> Result<(), String> {
        let mut s = lock(&self.saved);
        let mut new = Saved { route: s.route, held: s.held.clone() };
        change(&mut new);
        if let Some(p) = &self.file {
            let b = serde_json::to_vec(&new).map_err(|e| e.to_string())?;
            crate::write_private(p, &b).map_err(|e| e.to_string())?;
        }
        *s = new;
        Ok(())
    }
    fn unfollow(&self) {
        if let Some(t) = lock(&self.follow).take() {
            t.abort();
        }
    }
    /// Show what the carrier reports.
    fn follow(&self, c: &Arc<dyn Carrier>) {
        self.unfollow();
        let (mut from, to) = (c.state(), self.state.clone());
        let first = State::Connecting { percent: 0, what: "starting".into() };
        if *to.borrow() != State::Ready {
            to.send_replace(first);
        }
        *lock(&self.follow) = Some(tokio::spawn(async move {
            while from.changed().await.is_ok() {
                let s = from.borrow_and_update().clone();
                to.send_replace(s);
            }
        }));
    }

    async fn submit(&self, body: Bytes) -> Result<Reply, Fault> {
        #[derive(Deserialize)]
        struct Raw {
            raw: String,
        }
        let raw = serde_json::from_slice::<Raw>(&body)
            .map_err(|_| Fault::NotSent("that is not a payment".into()))?
            .raw
            .to_ascii_lowercase();
        let id = hex(&sha(raw.as_bytes()));
        let (route, held) = {
            let s = lock(&self.saved);
            (s.route, s.held.iter().find(|(h, _)| *h == id).map(|(_, r)| *r))
        };
        match (route.hides_address(), held) {
            (false, Some(first)) => return Err(Fault::NeedsConsent(first)),
            // Written down before it is sent, so a crash cannot lose it.
            (true, None) => self
                .save(|s| {
                    s.held.push_back((id, route));
                    while s.held.len() > MAX_HELD {
                        s.held.pop_front();
                    }
                })
                .map_err(|e| Fault::NotSent(format!("cannot save: {e}")))?,
            _ => {}
        }
        self.ask(route, Isolation::fresh()?, SUBMIT, Some(body)).await
    }

    /// `route` is what the caller checked against; if it changed since,
    /// nothing is sent.
    async fn ask(
        &self,
        route: Route,
        apart: Isolation,
        path: &str,
        json: Option<Bytes>,
    ) -> Result<Reply, Fault> {
        let not = |m: String| Fault::NotSent(m);
        let state = self.state.borrow().clone();
        match state {
            State::Ready => {}
            State::Off => return Err(not(format!("{route} is not started"))),
            State::Connecting { percent, .. } => {
                return Err(not(format!("{route} is still connecting ({percent}%)")))
            }
            State::Failed(why) => return Err(not(why)),
        }
        if lock(&self.saved).route != route {
            return Err(not("the route was just changed".into()));
        }
        let c = self.carrier(route).ok_or_else(|| not(format!("no {route} route")))?;
        let nodes: Vec<&Target> = self.nodes.iter().filter(|t| t.route() == route).collect();
        // The same node for the same circuit, and another one for others.
        let n = u128::try_from(nodes.len()).unwrap_or(1).max(1);
        let pick = usize::try_from(apart.0 % n).unwrap_or(0);
        let node = nodes
            .get(pick)
            .ok_or_else(|| not(format!("no node address for the {route} route")))?;
        let io = timeout(self.limits.dial, c.dial(node, apart))
            .await
            .map_err(|_| not(format!("cannot reach the node: {}", no_answer_in(self.limits.dial))))??;
        timeout(self.limits.answer, http::ask(io, path, json, self.limits.max_answer))
            .await
            .map_err(|_| Fault::NoAnswer(no_answer_in(self.limits.answer)))?
    }
}

/// Requests that may be linked with each other, and with nothing else.
/// Has the same two calls as the wallet's `Node` trait.
#[derive(Clone)]
pub struct Session {
    net: Arc<Inner>,
    apart: Isolation,
}
impl Session {
    pub async fn get(&self, path: &str) -> Result<Reply, Fault> {
        // Asking about one payment must not tie it to the account.
        let apart = if path.starts_with("/v1/tx/") {
            Isolation::fresh()?
        } else {
            self.apart
        };
        let route = lock(&self.net.saved).route;
        self.net.ask(route, apart, path, None).await
    }
    /// A payment is recognised by its path and goes on its own circuit.
    pub async fn post(&self, path: &str, json: &str) -> Result<Reply, Fault> {
        let body = Bytes::copy_from_slice(json.as_bytes());
        if path == SUBMIT {
            return self.net.submit(body).await;
        }
        let route = lock(&self.net.saved).route;
        self.net.ask(route, self.apart, path, Some(body)).await
    }
}
