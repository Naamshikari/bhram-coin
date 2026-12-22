use crate::carrier::{Carrier, Fault, Isolation, State};
use crate::http::{self, Reply};
use crate::route::{Route, Target};
use bytes::Bytes;
use serde::Deserialize;
use sha3::{Digest, Sha3_256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

const MAX_ACCOUNTS: usize = 1024;
const MAX_SENT: usize = 4096;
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
    /// Wait before connecting again after a failure; doubles up to five
    /// minutes.
    pub again: Duration,
    pub max_answer: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(180),
            dial: Duration::from_secs(45),
            answer: Duration::from_secs(45),
            again: Duration::from_secs(5),
            max_answer: 24 * 1024 * 1024,
        }
    }
}

/// The list of payments sent privately cannot be read. Going on without
/// it could let one of them out into the open, so nothing starts.
#[derive(Debug, thiserror::Error)]
#[error("the list of privately sent payments cannot be read: {0}")]
pub struct OpenError(pub String);

/// Payments given to Tor or Nym, newest last: SHA3-256 of the raw bytes in
/// lower-case hex, and the route. `bhram` reads the file, and never sends
/// one of these the normal way.
type Sent = VecDeque<(String, Route)>;

struct Inner {
    carrier: Arc<dyn Carrier>,
    nodes: Vec<Target>,
    limits: Limits,
    file: Option<PathBuf>,
    sent: Mutex<Sent>,
    accounts: Mutex<HashMap<[u8; 32], Isolation>>,
    state: watch::Sender<State>,
    follow: Mutex<Option<JoinHandle<()>>>,
    /// Starting and stopping never overlap.
    turn: tokio::sync::Mutex<()>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        self.unfollow();
    }
}

/// The wallet's connection to the network over one route. There is no
/// other route in here that a request could take. Cheap to clone.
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
    /// `file` keeps which payments were sent. Every node must have an
    /// address on the carrier's route.
    pub fn open(
        file: Option<PathBuf>,
        nodes: Vec<Target>,
        carrier: Arc<dyn Carrier>,
        limits: Limits,
    ) -> Result<Self, OpenError> {
        let route = carrier.route();
        if nodes.is_empty() || nodes.iter().any(|n| n.route() != route) {
            return Err(OpenError(format!("give the {route} address of at least one node")));
        }
        let sent = match &file {
            Some(p) => load(p)?,
            None => Sent::default(),
        };
        Ok(Self(Arc::new(Inner {
            carrier,
            nodes,
            limits,
            file,
            sent: Mutex::new(sent),
            accounts: Mutex::default(),
            state: watch::Sender::new(State::Off),
            follow: Mutex::default(),
            turn: tokio::sync::Mutex::default(),
        })))
    }

    pub fn route(&self) -> Route {
        self.0.carrier.route()
    }
    pub fn state(&self) -> State {
        self.0.state.borrow().clone()
    }
    /// For a screen that follows along.
    pub fn watch(&self) -> watch::Receiver<State> {
        self.0.state.subscribe()
    }

    /// Connect, or fail within [`Limits::start`].
    pub async fn start(&self) -> Result<(), Fault> {
        let _turn = self.0.turn.lock().await;
        let i = &self.0;
        let c = &i.carrier;
        i.follow();
        let r = match timeout(i.limits.start, c.start()).await {
            Ok(r) => r,
            Err(_) => {
                let waited = i.limits.start.as_secs_f32();
                let doing = match &*c.state().borrow() {
                    State::Connecting { percent, what } => format!(" ({percent}%, {what})"),
                    _ => String::new(),
                };
                Err(Fault::NotSent(format!("{} was not ready after {waited} s{doing}", c.route())))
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

    /// Keep the route up for as long as this runs. While it is down,
    /// requests fail; that is all that happens.
    pub async fn keep(&self) {
        let mut pause = self.0.limits.again;
        loop {
            let way = self.route();
            match self.start().await {
                Err(e) => tracing::warn!(%way, error = %e, "not connected, trying again"),
                Ok(()) => {
                    tracing::info!(%way, "connected");
                    pause = self.0.limits.again;
                    let mut state = self.watch();
                    // The carrier reconnects by itself unless it says failed.
                    let over = |s: &State| matches!(s, State::Failed(_) | State::Off);
                    if state.wait_for(over).await.is_err() {
                        return;
                    }
                    tracing::warn!(%way, "the connection was lost");
                }
            }
            tokio::time::sleep(pause).await;
            pause = pause.saturating_mul(2).min(Duration::from_secs(300));
        }
    }

    pub async fn stop(&self) {
        let _turn = self.0.turn.lock().await;
        self.0.unfollow();
        let _ = timeout(Duration::from_secs(5), self.0.carrier.stop()).await;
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
}

fn load(p: &std::path::Path) -> Result<Sent, OpenError> {
    use std::io::Read;
    let f = match std::fs::File::open(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Sent::default()),
        r => r.map_err(|e| OpenError(e.to_string()))?,
    };
    let mut b = Vec::new();
    f.take(MAX_FILE).read_to_end(&mut b).map_err(|e| OpenError(e.to_string()))?;
    serde_json::from_slice(&b).map_err(|e| OpenError(e.to_string()))
}

impl Inner {
    fn unfollow(&self) {
        if let Some(t) = lock(&self.follow).take() {
            t.abort();
        }
    }
    /// Show what the carrier reports.
    fn follow(&self) {
        self.unfollow();
        let (mut from, to) = (self.carrier.state(), self.state.clone());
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
    /// Written down before it is sent, so a crash cannot lose it.
    fn note(&self, id: String) -> Result<(), String> {
        let mut s = lock(&self.sent);
        if s.iter().any(|(h, _)| *h == id) {
            return Ok(());
        }
        let mut new = s.clone();
        new.push_back((id, self.carrier.route()));
        while new.len() > MAX_SENT {
            new.pop_front();
        }
        if let Some(p) = &self.file {
            let b = serde_json::to_vec(&new).map_err(|e| e.to_string())?;
            crate::write_private(p, &b).map_err(|e| e.to_string())?;
        }
        *s = new;
        Ok(())
    }

    /// Send one signed payment, on a circuit of its own.
    async fn submit(&self, body: Bytes) -> Result<Reply, Fault> {
        #[derive(Deserialize)]
        struct Raw {
            raw: String,
        }
        let raw = serde_json::from_slice::<Raw>(&body)
            .ok()
            .map(|r| r.raw.to_ascii_lowercase())
            .filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| Fault::NotSent("that is not a payment".into()))?;
        self.ready()?;
        self.note(hex(&sha(raw.as_bytes()))).map_err(|e| Fault::NotSent(format!("cannot save: {e}")))?;
        self.ask(Isolation::fresh()?, SUBMIT, Some(body)).await
    }

    fn ready(&self) -> Result<(), Fault> {
        let route = self.carrier.route();
        let state = self.state.borrow().clone();
        Err(Fault::NotSent(match state {
            State::Ready => return Ok(()),
            State::Off => format!("{route} is not started"),
            State::Connecting { percent, .. } => format!("{route} is still connecting ({percent}%)"),
            State::Failed(why) => why,
        }))
    }

    async fn ask(&self, apart: Isolation, path: &str, json: Option<Bytes>) -> Result<Reply, Fault> {
        self.ready()?;
        let not = |m: String| Fault::NotSent(m);
        // The same node for the same circuit, and another one for others.
        let n = u128::try_from(self.nodes.len()).unwrap_or(1).max(1);
        let pick = usize::try_from(apart.0 % n).unwrap_or(0);
        let node = self.nodes.get(pick).ok_or_else(|| not("no node address".into()))?;
        let io = timeout(self.limits.dial, self.carrier.dial(node, apart))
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
        self.net.ask(apart, path, None).await
    }
    /// A payment is recognised by its path and goes on its own circuit.
    pub async fn post(&self, path: &str, json: &[u8]) -> Result<Reply, Fault> {
        let body = Bytes::copy_from_slice(json);
        if path == SUBMIT {
            return self.net.submit(body).await;
        }
        self.net.ask(self.apart, path, Some(body)).await
    }
}
