//! The rules of this crate on a network that lives in memory, inside a
//! process in which the kernel refuses every internet socket. If any of
//! this code reached for the real network, in any library, its test would
//! fail or the kernel would say so.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use axum::extract::{Json, State as Keep};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use bhram_privnet::host::{serve, Door, HostLimits, Visitor};
use bhram_privnet::{
    Carrier, Consent, Direct, Fault, Isolation, Later, Limits, Outcome, Privnet, Route, State,
    Stream, SwitchError, Target,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch};

/// From here on, `socket()` for IPv4, IPv6 and raw packets answers
/// "permission denied" in every thread of this process.
fn seal() {
    use seccompiler::{
        SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let socket = if cfg!(target_arch = "x86_64") { 41 } else { 198 };
        // AF_INET, AF_INET6, AF_PACKET.
        let rules = [2u64, 10, 17]
            .into_iter()
            .map(|family| {
                let c = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, family);
                SeccompRule::new(vec![c.unwrap()]).unwrap()
            })
            .collect();
        let filter = SeccompFilter::new(
            [(socket, rules)].into_iter().collect(),
            SeccompAction::Allow,
            SeccompAction::Errno(1),
            std::env::consts::ARCH.try_into().unwrap(),
        )
        .unwrap();
        let program: seccompiler::BpfProgram = filter.try_into().unwrap();
        seccompiler::apply_filter_all_threads(&program).unwrap();
    });
    let e = std::net::TcpStream::connect("127.0.0.1:9").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "the seal does not hold");
    assert!(std::net::UdpSocket::bind("0.0.0.0:0").is_err());
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mood {
    Good,
    /// Never gets ready.
    Stuck,
    Refuses,
    /// Takes the whole request, hands it to the node, loses the answer.
    LosesAnswers(u32),
    /// The node cannot be reached.
    Unreachable,
    /// Connects and then says nothing.
    Silent,
}

/// A pretend Tor or Nym. Circuits are made as a real one makes them: one
/// for each isolation value.
struct Fake {
    route: Route,
    mood: Mutex<Mood>,
    state: watch::Sender<State>,
    doors: Mutex<HashMap<String, mpsc::Sender<Visitor>>>,
    circuits: Mutex<HashMap<Isolation, u64>>,
    next: AtomicU64,
    dials: Mutex<Vec<(String, Isolation)>>,
}
impl Fake {
    fn new(route: Route) -> Arc<Self> {
        Arc::new(Self {
            route,
            mood: Mutex::new(Mood::Good),
            state: watch::Sender::new(State::Off),
            doors: Mutex::default(),
            circuits: Mutex::default(),
            next: AtomicU64::new(1),
            dials: Mutex::default(),
        })
    }
    fn mood(&self, m: Mood) {
        *self.mood.lock().unwrap() = m;
    }
    fn dials(&self) -> usize {
        self.dials.lock().unwrap().len()
    }
}
struct FakeDoor(mpsc::Receiver<Visitor>);
impl Door for FakeDoor {
    fn next(&mut self) -> Later<'_, Option<Visitor>> {
        Box::pin(self.0.recv())
    }
}
impl Carrier for Fake {
    fn route(&self) -> Route {
        self.route
    }
    fn state(&self) -> watch::Receiver<State> {
        self.state.subscribe()
    }
    fn start(&self) -> Later<'_, Result<(), Fault>> {
        Box::pin(async {
            let half = State::Connecting { percent: 50, what: "directory".into() };
            self.state.send_replace(half);
            let mood = *self.mood.lock().unwrap();
            match mood {
                Mood::Stuck => std::future::pending().await,
                Mood::Refuses => {
                    self.state.send_replace(State::Failed("blocked".into()));
                    Err(Fault::NotSent("blocked".into()))
                }
                _ => {
                    self.state.send_replace(State::Ready);
                    Ok(())
                }
            }
        })
    }
    fn dial<'a>(&'a self, to: &'a Target, apart: Isolation) -> Later<'a, Result<Stream, Fault>> {
        Box::pin(async move {
            self.dials.lock().unwrap().push((to.to_string(), apart));
            let mood = *self.mood.lock().unwrap();
            if mood == Mood::Unreachable {
                return Err(Fault::NotSent("no such service".into()));
            }
            let (near, far) = tokio::io::duplex(64 * 1024);
            if mood == Mood::Silent {
                tokio::spawn(async move {
                    let _keep = far;
                    std::future::pending::<()>().await
                });
                return Ok(Box::new(near) as Stream);
            }
            let circuit = *self
                .circuits
                .lock()
                .unwrap()
                .entry(apart)
                .or_insert_with(|| self.next.fetch_add(1, Ordering::Relaxed));
            let door = self.doors.lock().unwrap().get(&to.to_string()).cloned();
            let door = door.ok_or_else(|| Fault::NotSent("no such service".into()))?;
            let io: Stream = match mood {
                Mood::LosesAnswers(n) if n > 0 => {
                    self.mood(Mood::LosesAnswers(n - 1));
                    let (a, mut b) = tokio::io::duplex(64 * 1024);
                    let (mut from_us, _to_us) = tokio::io::split(far);
                    tokio::spawn(async move {
                        let mut buf = vec![0; 32 * 1024];
                        let n = from_us.read(&mut buf).await.unwrap();
                        b.write_all(&buf[..n]).await.unwrap();
                        let mut answer = Vec::new();
                        let _ = b.read_to_end(&mut answer).await;
                        assert!(!answer.is_empty());
                    });
                    Box::new(a)
                }
                _ => Box::new(far),
            };
            let _ = door.send(Visitor { io, circuit }).await;
            Ok(Box::new(near) as Stream)
        })
    }
    fn stop(&self) -> Later<'_, ()> {
        self.state.send_replace(State::Off);
        Box::pin(async {})
    }
}

/// What a node saw: everything it could use against the sender.
#[derive(Clone, Debug)]
struct Seen {
    path: String,
    circuit: String,
    headers: Vec<String>,
    body: Vec<u8>,
}
type Log = Arc<Mutex<Vec<Seen>>>;

fn node(log: Log) -> axum::Router {
    type Who = axum::extract::ConnectInfo<std::net::SocketAddr>;
    async fn note(
        Keep(log): Keep<Log>,
        who: Who,
        req: axum::extract::Request,
    ) -> axum::response::Response {
        let (h, b) = req.into_parts();
        let body = axum::body::to_bytes(b, 1 << 20).await.unwrap().to_vec();
        let path = h.uri.to_string();
        let mut headers: Vec<String> =
            h.headers.iter().map(|(k, v)| format!("{k}: {}", v.to_str().unwrap())).collect();
        headers.sort();
        log.lock().unwrap().push(Seen { path: path.clone(), circuit: who.0.ip().to_string(), headers, body });
        if path.contains("busy") {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        Json(serde_json::json!({ "path": path })).into_response()
    }
    axum::Router::new()
        .route("/v1/tx", post(note))
        .fallback(get(note))
        .with_state(log)
}

struct World {
    net: Privnet,
    tor: Arc<Fake>,
    nym: Arc<Fake>,
    log: Log,
    dir: tempfile::TempDir,
}
fn onion() -> String {
    format!("{}.onion", "b".repeat(56))
}
fn mixed() -> String {
    let k = "F".repeat(43);
    format!("{k}.{k}@{k}")
}
fn quick() -> Limits {
    Limits {
        start: Duration::from_millis(300),
        dial: Duration::from_millis(300),
        answer: Duration::from_millis(400),
        tries: 3,
        pause: Duration::from_millis(5),
        max_answer: 10_000,
    }
}
fn world() -> World {
    seal();
    let (tor, nym) = (Fake::new(Route::Tor), Fake::new(Route::Nym));
    let log = Log::default();
    for (f, a) in [(&tor, onion()), (&nym, mixed())] {
        let (tx, rx) = mpsc::channel(8);
        f.doors.lock().unwrap().insert(a, tx);
        tokio::spawn(serve(FakeDoor(rx), node(log.clone()), HostLimits::default()));
    }
    let dir = tempfile::tempdir().unwrap();
    let net = open(&dir, &tor, &nym);
    World { net, tor, nym, log, dir }
}
fn open(dir: &tempfile::TempDir, tor: &Arc<Fake>, nym: &Arc<Fake>) -> Privnet {
    let nodes = [onion(), mixed(), "127.0.0.1:9".into()];
    Privnet::open(
        Some(dir.path().join("route.json")),
        nodes.iter().map(|s| s.parse().unwrap()).collect(),
        vec![Arc::new(Direct::default()), tor.clone(), nym.clone()],
        quick(),
    )
    .unwrap()
}
impl World {
    async fn on(route: Route) -> Self {
        let w = world();
        w.net.switch(route, Consent::No).await.unwrap();
        w.net.start().await.unwrap();
        w
    }
    fn seen(&self) -> Vec<Seen> {
        self.log.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn everything_works_with_the_real_network_sealed_off() {
    for (route, other) in [(Route::Tor, Route::Nym), (Route::Nym, Route::Tor)] {
        let w = World::on(route).await;
        assert_eq!(w.net.state(), State::Ready);
        let r = w.net.general().unwrap().get("/v1/status").await.unwrap();
        assert_eq!((r.status, r.body), (200, br#"{"path":"/v1/status"}"#.to_vec()));
        assert!(matches!(w.net.pay(&[7; 5000]).await, Outcome::Answered(r) if r.status == 200));
        let used = |r| if r == Route::Tor { w.tor.dials() } else { w.nym.dials() };
        assert_eq!((used(route), used(other)), (2, 0));
    }
}

#[tokio::test]
async fn the_normal_route_is_the_only_one_that_touches_a_socket() {
    let w = world();
    assert_eq!(w.net.route(), Route::Normal);
    w.net.start().await.unwrap();
    // The seal is what stops it: this route really does open a socket.
    let e = w.net.general().unwrap().get("/v1/status").await.unwrap_err();
    assert!(e.to_string().contains("not permitted"), "{e}");
    assert_eq!(w.tor.dials() + w.nym.dials(), 0);
}

#[tokio::test]
async fn a_failed_route_never_becomes_another_one() {
    for route in [Route::Tor, Route::Nym] {
        for mood in [Mood::Refuses, Mood::Stuck] {
            let w = world();
            let (mine, other) =
                if route == Route::Tor { (&w.tor, &w.nym) } else { (&w.nym, &w.tor) };
            w.net.switch(route, Consent::No).await.unwrap();
            mine.mood(mood);
            let e = w.net.start().await.unwrap_err();
            assert!(!e.maybe_sent());
            assert!(matches!(w.net.state(), State::Failed(_)), "{:?}", w.net.state());
            let e = w.net.general().unwrap().get("/v1/status").await.unwrap_err();
            assert!(matches!(e, Fault::NotSent(_)));
            // A normal try would say "not permitted" here.
            assert!(!e.to_string().contains("not permitted"), "{e}");
            assert!(matches!(w.net.pay(b"money").await, Outcome::NotSent(_)));
            assert_eq!((w.net.route(), other.dials(), w.seen().len()), (route, 0, 0));
            // It can recover on the same route.
            mine.mood(Mood::Good);
            w.net.start().await.unwrap();
            assert!(matches!(w.net.pay(b"money").await, Outcome::Answered(_)));
        }
        let w = World::on(route).await;
        let mine = if route == Route::Tor { &w.tor } else { &w.nym };
        mine.mood(Mood::Unreachable);
        assert!(matches!(w.net.pay(b"money").await, Outcome::NotSent(_)));
        assert_eq!((mine.dials(), w.tor.dials() + w.nym.dials()), (3, 3));
    }
}

#[tokio::test]
async fn nothing_is_sent_before_the_route_is_ready() {
    let w = world();
    w.net.switch(Route::Tor, Consent::No).await.unwrap();
    assert_eq!(w.net.state(), State::Off);
    let ask = w.net.general().unwrap();
    assert!(matches!(ask.get("/v1/status").await, Err(Fault::NotSent(_))));
    w.tor.mood(Mood::Stuck);
    let net = w.net.clone();
    let starting = tokio::spawn(async move { net.start().await });
    let mut state = w.net.watch();
    let connecting = |s: &State| matches!(s, State::Connecting { percent: 50, .. });
    state.wait_for(connecting).await.unwrap();
    let e = ask.get("/v1/status").await.unwrap_err();
    assert!(e.to_string().contains("50%"), "{e}");
    starting.await.unwrap().unwrap_err();
    assert_eq!(w.tor.dials(), 0);
}

#[tokio::test]
async fn a_lost_route_is_shown_and_stops_requests() {
    let w = World::on(Route::Tor).await;
    w.tor.state.send_replace(State::Failed("network gone".into()));
    let mut state = w.net.watch();
    state.wait_for(|s| matches!(s, State::Failed(_))).await.unwrap();
    assert!(matches!(w.net.pay(b"x").await, Outcome::NotSent(_)));
    assert_eq!(w.tor.dials(), 0);
}

#[tokio::test]
async fn payments_and_accounts_do_not_share_circuits() {
    for route in [Route::Tor, Route::Nym] {
        let w = World::on(route).await;
        let (alice, bob) = (w.net.account("alice").unwrap(), w.net.account("bob").unwrap());
        for _ in 0..3 {
            alice.get("/v1/address/a/notes").await.unwrap();
            bob.get("/v1/address/b/notes").await.unwrap();
            w.net.general().unwrap().get("/v1/status").await.unwrap();
        }
        w.net.account("alice").unwrap().get("/v1/address/a/history").await.unwrap();
        for n in 0..5u8 {
            w.net.pay(&[n]).await;
        }
        alice.post("/v1/tx", r#"{"raw":"ff"}"#).await.unwrap();
        for _ in 0..2 {
            alice.get("/v1/tx/aa").await.unwrap();
        }
        let mut by: HashMap<String, Vec<String>> = HashMap::new();
        for s in w.seen() {
            by.entry(s.circuit).or_default().push(s.path);
        }
        let mut sizes: Vec<_> = by.values().map(Vec::len).collect();
        sizes.sort();
        // 3 accounts-or-general circuits, and 8 used exactly once.
        assert_eq!(sizes, [1, 1, 1, 1, 1, 1, 1, 1, 3, 3, 4], "{by:?}");
        for paths in by.values() {
            let mut whose: Vec<_> = paths.iter().map(|p| &p[..p.len().min(13)]).collect();
            whose.dedup();
            assert_eq!(whose.len(), 1, "mixed circuit: {paths:?}");
        }
        // Coming back later is a new visitor.
        let before = w.net.account("alice").unwrap();
        w.net.switch(Route::Normal, Consent::NewPayments).await.unwrap();
        w.net.switch(route, Consent::No).await.unwrap();
        w.net.start().await.unwrap();
        let after = w.net.account("alice").unwrap();
        before.get("/v1/before").await.unwrap();
        after.get("/v1/after").await.unwrap();
        let s = w.seen();
        assert_ne!(s[s.len() - 1].circuit, s[s.len() - 2].circuit);
    }
}

#[tokio::test]
async fn a_request_says_nothing_about_the_sender() {
    let w = World::on(Route::Tor).await;
    w.net.general().unwrap().get("/v1/status").await.unwrap();
    w.net.pay(b"x").await;
    let s = w.seen();
    assert_eq!(s[0].headers, ["connection: close", "host: localhost"]);
    let sent = ["connection: close", "content-length: 12", "content-type: application/json", "host: localhost"];
    assert_eq!(s[1].headers, sent);
    // Neither a header nor another host can be slipped into a path.
    for p in ["/a b", "/a\r\nx: y", "http://evil/", "//é", "", "/a#b", "/@"] {
        let r = w.net.general().unwrap().get(p).await;
        assert!(matches!(r, Err(Fault::NotSent(_))), "{p:?}");
    }
    assert_eq!(w.seen().len(), 2);
}

#[tokio::test]
async fn a_nodes_answer_does_not_show_its_clock() {
    let w = world();
    let to: Target = onion().parse().unwrap();
    let mut io = w.tor.dial(&to, Isolation::fresh().unwrap()).await.unwrap();
    io.write_all(b"GET /v1/status HTTP/1.1\r\nhost: localhost\r\n\r\n").await.unwrap();
    let mut all = String::new();
    io.read_to_string(&mut all).await.unwrap();
    let all = all.to_ascii_lowercase();
    assert!(all.starts_with("http/1.1 200") && !all.contains("date:"), "{all}");
}

#[tokio::test]
async fn a_lost_answer_is_retried_with_the_same_bytes_on_a_new_circuit() {
    let w = World::on(Route::Tor).await;
    w.tor.mood(Mood::LosesAnswers(2));
    assert!(matches!(w.net.pay(b"\x00\xffpay").await, Outcome::Answered(_)));
    let s = w.seen();
    assert_eq!(s.len(), 3);
    assert!(s.iter().all(|x| x.body == br#"{"raw":"00ff706179"}"#));
    assert!(s[0].circuit != s[1].circuit && s[1].circuit != s[2].circuit);
    // All answers lost: pending, not failed.
    w.tor.mood(Mood::LosesAnswers(9));
    assert!(matches!(w.net.pay(b"b").await, Outcome::Pending(Fault::NoAnswer(_))));
    // A silent node cannot hold the wallet, and is not a "no".
    w.tor.mood(Mood::Silent);
    assert!(matches!(w.net.pay(b"c").await, Outcome::Pending(Fault::NoAnswer(_))));
    // Lost first, unreachable later: still pending.
    w.tor.mood(Mood::LosesAnswers(1));
    let net = w.net.clone();
    let paying = tokio::spawn(async move { net.pay(b"d").await });
    while w.seen().len() < 7 {
        tokio::task::yield_now().await;
    }
    w.tor.mood(Mood::Unreachable);
    assert!(matches!(paying.await.unwrap(), Outcome::Pending(_)));
}

#[tokio::test]
async fn a_private_payment_is_not_repeated_in_the_open() {
    let w = World::on(Route::Tor).await;
    w.tor.mood(Mood::Silent);
    assert!(matches!(w.net.pay(b"\xabsecret").await, Outcome::Pending(_)));
    let no = w.net.switch(Route::Normal, Consent::No).await;
    assert!(matches!(no, Err(SwitchError::NeedsConsent)));
    assert_eq!(w.net.route(), Route::Tor);

    w.net.switch(Route::Normal, Consent::NewPayments).await.unwrap();
    // Also after a restart, and also through the wallet's own call.
    let net = open(&w.dir, &w.tor, &w.nym);
    assert_eq!(net.route(), Route::Normal);
    net.start().await.unwrap();
    let held = Outcome::NotSent(Fault::NeedsConsent(Route::Tor));
    assert_eq!(net.pay(b"\xabsecret").await, held);
    let e = net.general().unwrap().post("/v1/tx", r#"{"raw":"AB736563726574"}"#).await;
    assert_eq!(e, Err(Fault::NeedsConsent(Route::Tor)));
    // A new payment may go, as agreed. (The seal is what stops it.)
    let Outcome::NotSent(e) = net.pay(b"new").await else { panic!() };
    assert!(e.to_string().contains("not permitted"));

    // The other private route may take it.
    net.switch(Route::Nym, Consent::No).await.unwrap();
    net.start().await.unwrap();
    assert!(matches!(net.pay(b"\xabsecret").await, Outcome::Answered(_)));
    // Settled, or agreed to: not guarded any more.
    net.settled(b"\xabsecret").unwrap();
    net.switch(Route::Normal, Consent::NewPayments).await.unwrap();
    net.start().await.unwrap();
    let Outcome::NotSent(e) = net.pay(b"\xabsecret").await else { panic!() };
    assert!(e.to_string().contains("not permitted"));
}

#[tokio::test]
async fn an_unreadable_choice_is_not_taken_for_normal() {
    let w = World::on(Route::Tor).await;
    let file = w.dir.path().join("route.json");
    assert_eq!(open(&w.dir, &w.tor, &w.nym).route(), Route::Tor);
    std::fs::write(&file, b"{\"route\":\"to").unwrap();
    let r = Privnet::open(Some(file.clone()), vec![], vec![], quick());
    assert!(r.is_err());
    // A choice this build cannot follow fails; it does not turn normal.
    std::fs::write(&file, b"{\"route\":\"nym\"}").unwrap();
    let net = Privnet::open(Some(file), vec![], vec![Arc::new(Direct::default())], quick()).unwrap();
    assert!(net.start().await.unwrap_err().to_string().contains("no nym route"));
    assert!(matches!(net.pay(b"x").await, Outcome::NotSent(_)));
    let no = net.switch(Route::Tor, Consent::No).await;
    assert!(matches!(no, Err(SwitchError::NotInThisBuild(Route::Tor))));
}

#[tokio::test]
async fn a_choice_that_cannot_be_saved_is_not_made() {
    let w = World::on(Route::Tor).await;
    // A folder in the way: writing fails even for an administrator.
    std::fs::create_dir(w.dir.path().join("route.new")).unwrap();
    let r = w.net.switch(Route::Normal, Consent::NewPayments).await;
    assert!(matches!(r, Err(SwitchError::NotSaved(_))));
    assert_eq!(w.net.route(), Route::Tor);
    // And a payment that cannot be remembered as private is not sent.
    assert!(matches!(w.net.pay(b"x").await, Outcome::NotSent(_)));
    assert_eq!(w.tor.dials(), 0);
}

#[tokio::test]
async fn busy_is_not_an_answer_and_size_is_bounded() {
    let w = World::on(Route::Tor).await;
    let r = w.net.general().unwrap().get("/v1/busy").await.unwrap();
    assert_eq!(r.status, 503);
    // A node that floods the wallet is cut off.
    let (tx, mut rx) = mpsc::channel::<Visitor>(1);
    w.tor.doors.lock().unwrap().insert(onion(), tx);
    tokio::spawn(async move {
        while let Some(mut v) = rx.recv().await {
            let _ = v.io.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
            while v.io.write_all(&[b'x'; 4096]).await.is_ok() {}
        }
    });
    let e = w.net.general().unwrap().get("/v1/status").await.unwrap_err();
    assert!(e.maybe_sent());
}

#[tokio::test]
async fn one_circuit_cannot_take_all_of_a_nodes_seats() {
    seal();
    let (tx, rx) = mpsc::channel(64);
    let limits = HostLimits { visitors: 8, per_circuit: 2, visit: Duration::from_millis(500) };
    tokio::spawn(serve(FakeDoor(rx), node(Log::default()), limits));
    let mut held = vec![];
    for _ in 0..6 {
        let (near, far) = tokio::io::duplex(1024);
        tx.send(Visitor { io: Box::new(far), circuit: 1 }).await.unwrap();
        held.push(near);
    }
    // Someone else is still served at once.
    let (mut near, far) = tokio::io::duplex(1024);
    tx.send(Visitor { io: Box::new(far), circuit: 2 }).await.unwrap();
    near.write_all(b"GET /v1/status HTTP/1.1\r\nhost: localhost\r\n\r\n").await.unwrap();
    let mut s = String::new();
    let read = near.read_to_string(&mut s);
    tokio::time::timeout(Duration::from_millis(400), read).await.unwrap().unwrap();
    assert!(s.starts_with("HTTP/1.1 200"));
    // Visits that say nothing end by themselves.
    let mut b = [0; 1];
    for mut h in held {
        let n = tokio::time::timeout(Duration::from_secs(5), h.read(&mut b)).await.unwrap().unwrap();
        assert_eq!(n, 0);
    }
}
