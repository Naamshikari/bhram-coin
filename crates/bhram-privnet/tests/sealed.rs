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
    Carrier, Fault, Isolation, Later, Limits, OpenError, Privnet, Reply, Route, State, Stream, Target,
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
    way: Arc<Fake>,
    log: Log,
    dir: tempfile::TempDir,
}
fn at(route: Route) -> String {
    let k = "F".repeat(43);
    if route == Route::Tor { format!("{}.onion", "b".repeat(56)) } else { format!("{k}.{k}@{k}") }
}
fn quick() -> Limits {
    Limits {
        start: Duration::from_millis(300),
        dial: Duration::from_millis(300),
        answer: Duration::from_millis(400),
        again: Duration::from_millis(20),
        max_answer: 10_000,
    }
}
fn open(dir: &tempfile::TempDir, way: &Arc<Fake>) -> Result<Privnet, OpenError> {
    let node = at(way.route).parse().unwrap();
    Privnet::open(Some(dir.path().join("sent.json")), vec![node], way.clone(), quick())
}
impl World {
    fn off(route: Route) -> Self {
        seal();
        let way = Fake::new(route);
        let log = Log::default();
        let (tx, rx) = mpsc::channel(8);
        way.doors.lock().unwrap().insert(at(route), tx);
        tokio::spawn(serve(FakeDoor(rx), node(log.clone()), HostLimits::default()));
        let dir = tempfile::tempdir().unwrap();
        let net = open(&dir, &way).unwrap();
        World { net, way, log, dir }
    }
    async fn on(route: Route) -> Self {
        let w = Self::off(route);
        w.net.start().await.unwrap();
        w
    }
    fn seen(&self) -> Vec<Seen> {
        self.log.lock().unwrap().clone()
    }
    async fn pay(&self, raw: &str) -> Result<Reply, Fault> {
        self.net.general().unwrap().post("/v1/tx", format!("{{\"raw\":\"{raw}\"}}").as_bytes()).await
    }
}
fn not_sent<T>(r: Result<T, Fault>) -> bool {
    matches!(r, Err(Fault::NotSent(_)))
}

#[tokio::test]
async fn everything_works_with_the_real_network_sealed_off() {
    for route in [Route::Tor, Route::Nym] {
        let w = World::on(route).await;
        assert_eq!(w.net.state(), State::Ready);
        let r = w.net.general().unwrap().get("/v1/status").await.unwrap();
        assert_eq!((r.status, r.body), (200, br#"{"path":"/v1/status"}"#.to_vec()));
        assert_eq!(w.pay(&"07".repeat(5000)).await.unwrap().status, 200);
        assert_eq!(w.way.dials(), 2);
    }
}

#[tokio::test]
async fn a_failed_route_sends_nothing_and_recovers_by_itself() {
    for route in [Route::Tor, Route::Nym] {
        for mood in [Mood::Refuses, Mood::Stuck] {
            let w = World::off(route);
            w.way.mood(mood);
            let e = w.net.start().await.unwrap_err();
            assert!(!e.maybe_sent());
            assert!(matches!(w.net.state(), State::Failed(_)), "{:?}", w.net.state());
            assert!(not_sent(w.net.general().unwrap().get("/v1/status").await));
            assert!(not_sent(w.pay("aa").await));
            assert_eq!((w.way.dials(), w.seen().len()), (0, 0));
            let (net, mut state) = (w.net.clone(), w.net.watch());
            let keeping = tokio::spawn(async move { net.keep().await });
            tokio::time::sleep(Duration::from_millis(100)).await;
            w.way.mood(Mood::Good);
            state.wait_for(|s| *s == State::Ready).await.unwrap();
            assert_eq!(w.pay("aa").await.unwrap().status, 200);
            // Lost again, and back again.
            w.way.state.send_replace(State::Failed("network gone".into()));
            state.wait_for(|s| matches!(s, State::Failed(_))).await.unwrap();
            assert!(not_sent(w.pay("bb").await));
            state.wait_for(|s| *s == State::Ready).await.unwrap();
            keeping.abort();
        }
        let w = World::on(route).await;
        w.way.mood(Mood::Unreachable);
        assert!(not_sent(w.pay("aa").await));
        assert_eq!((w.way.dials(), w.seen().len()), (1, 0));
    }
}

#[tokio::test]
async fn nothing_is_sent_before_the_route_is_ready() {
    let w = World::off(Route::Tor);
    assert_eq!(w.net.state(), State::Off);
    let ask = w.net.general().unwrap();
    assert!(not_sent(ask.get("/v1/status").await));
    w.way.mood(Mood::Stuck);
    let net = w.net.clone();
    let starting = tokio::spawn(async move { net.start().await });
    let mut state = w.net.watch();
    let connecting = |s: &State| matches!(s, State::Connecting { percent: 50, .. });
    state.wait_for(connecting).await.unwrap();
    let e = ask.get("/v1/status").await.unwrap_err();
    assert!(e.to_string().contains("50%"), "{e}");
    starting.await.unwrap().unwrap_err();
    assert_eq!(w.way.dials(), 0);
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
        // The same payment twice as well: the second is a new visitor.
        for raw in ["00", "01", "02", "03", "03", "ff"] {
            w.pay(raw).await.unwrap();
        }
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
    }
}

#[tokio::test]
async fn a_request_says_nothing_about_the_sender() {
    let w = World::on(Route::Tor).await;
    w.net.general().unwrap().get("/v1/status").await.unwrap();
    w.pay("78").await.unwrap();
    let s = w.seen();
    assert_eq!(s[0].headers, ["connection: close", "host: localhost"]);
    let sent = ["connection: close", "content-length: 12", "content-type: application/json", "host: localhost"];
    assert_eq!((&s[1].headers[..], &s[1].body[..]), (&sent.map(String::from)[..], &br#"{"raw":"78"}"#[..]));
    // Neither a header nor another host can be slipped into a path.
    for p in ["/a b", "/a\r\nx: y", "http://evil/", "//é", "", "/a#b", "/@"] {
        assert!(not_sent(w.net.general().unwrap().get(p).await), "{p:?}");
    }
    assert_eq!(w.seen().len(), 2);
}

#[tokio::test]
async fn a_nodes_answer_does_not_show_its_clock() {
    let w = World::off(Route::Tor);
    let to: Target = at(Route::Tor).parse().unwrap();
    let mut io = w.way.dial(&to, Isolation::fresh().unwrap()).await.unwrap();
    io.write_all(b"GET /v1/status HTTP/1.1\r\nhost: localhost\r\n\r\n").await.unwrap();
    let mut all = String::new();
    io.read_to_string(&mut all).await.unwrap();
    let all = all.to_ascii_lowercase();
    assert!(all.starts_with("http/1.1 200") && !all.contains("date:"), "{all}");
}

#[tokio::test]
async fn no_answer_is_never_called_not_sent() {
    let w = World::on(Route::Tor).await;
    for mood in [Mood::LosesAnswers(1), Mood::Silent] {
        w.way.mood(mood);
        assert!(matches!(w.pay("aa").await, Err(Fault::NoAnswer(_))), "{mood:?}");
    }
}

/// `bhram` reads this list, and keeps these payments off the normal way.
#[tokio::test]
async fn a_private_payment_is_written_down_before_it_is_sent() {
    let w = World::on(Route::Tor).await;
    let list = || -> Vec<(String, String)> {
        serde_json::from_slice(&std::fs::read(w.dir.path().join("sent.json")).unwrap()).unwrap()
    };
    w.way.mood(Mood::Silent);
    assert!(w.pay("AB736563726574").await.is_err());
    // SHA3-256 of the lower-case text, worked out with Python's hashlib.
    let id = "2f8f2668ebdeb164505b29a74354af2641731d30519ac2b4faae6ef550b85c09";
    assert_eq!(list(), [(id.into(), "tor".into())]);
    // Again, after a restart: once is enough.
    let net = open(&w.dir, &w.way).unwrap();
    net.start().await.unwrap();
    let _ = net.general().unwrap().post("/v1/tx", br#"{"raw":"ab736563726574"}"#).await;
    assert_eq!(list().len(), 1);

    // What cannot be written down is not sent. (A folder in the way stops
    // even an administrator.)
    w.way.mood(Mood::Good);
    let dials = w.way.dials();
    std::fs::create_dir(w.dir.path().join("sent.new")).unwrap();
    assert!(not_sent(w.pay("bb").await));
    // Nor is what is not a payment.
    for bad in ["", "xy"] {
        assert!(not_sent(w.pay(bad).await));
    }
    assert_eq!(w.way.dials(), dials);
}

#[tokio::test]
async fn an_unreadable_list_or_a_wrong_address_stops_the_start() {
    let w = World::off(Route::Tor);
    std::fs::write(w.dir.path().join("sent.json"), b"[[\"aa\",\"to").unwrap();
    assert!(open(&w.dir, &w.way).is_err());
    for nodes in [vec![], vec![at(Route::Nym).parse().unwrap()]] {
        assert!(Privnet::open(None, nodes, w.way.clone(), quick()).is_err());
    }
}

#[tokio::test]
async fn busy_is_passed_on_and_size_is_bounded() {
    let w = World::on(Route::Tor).await;
    let r = w.net.general().unwrap().get("/v1/busy").await.unwrap();
    assert_eq!(r.status, 503);
    // A node that floods the wallet is cut off.
    let (tx, mut rx) = mpsc::channel::<Visitor>(1);
    w.way.doors.lock().unwrap().insert(at(Route::Tor), tx);
    tokio::spawn(async move {
        while let Some(mut v) = rx.recv().await {
            let _ = v.io.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
            while v.io.write_all(&[b'x'; 4096]).await.is_ok() {}
        }
    });
    let e = w.net.general().unwrap().get("/v1/status").await.unwrap_err();
    assert!(e.maybe_sent());
}

/// With a key nobody else gets a word through, however old the browser.
#[tokio::test]
async fn with_a_key_only_its_owner_is_answered() {
    use bhram_privnet::door::{Key, ASK, TOLD};
    let w = World::on(Route::Tor).await;
    let key = Key::new([5; 32]);
    let app = bhram_privnet::front::router(w.net.clone(), Some(key.clone()));
    let ask = |head: String| {
        let app = app.clone();
        async move {
            let (mut near, far) = tokio::io::duplex(64 * 1024);
            let (tx, rx) = mpsc::channel(1);
            tx.send(Visitor { io: Box::new(far), circuit: 1 }).await.unwrap();
            drop(tx);
            tokio::spawn(serve(FakeDoor(rx), app, HostLimits::default()));
            near.write_all(format!("GET /v1/block/1?x=mark HTTP/1.1\r\nhost: 127.0.0.1:8655\r\n{head}\r\n").as_bytes()).await.unwrap();
            let mut s = String::new();
            near.read_to_string(&mut s).await.unwrap();
            s
        }
    };
    let n = w.seen().len();
    assert!(ask(String::new()).await.contains(" 403 "));
    let other = Key::new([6; 32]).ask([1; 16], "GET", "/v1/block/1?x=mark");
    assert!(ask(format!("{ASK}: {other}\r\n")).await.contains(" 403 "));
    assert_eq!(w.seen().len(), n, "nothing went out");
    let right = key.ask([1; 16], "GET", "/v1/block/1?x=mark");
    let s = ask(format!("{ASK}: {right}\r\n")).await;
    let (head, body) = s.split_once("\r\n\r\n").unwrap();
    let told = head.lines().find_map(|l| l.strip_prefix(&format!("{TOLD}: "))).unwrap();
    assert!(key.is_answer(&right, told, head[9..12].parse().unwrap(), body.as_bytes()), "{s}");
}

/// What a wallet on this computer meets.
#[tokio::test]
async fn the_local_side_answers_only_programs_here_and_never_decides_a_payment() {
    let w = World::off(Route::Tor);
    let app = bhram_privnet::front::router(w.net.clone(), None);
    let ask = |head: &str, body: &str| {
        let (app, text) = (app.clone(), format!("{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len()));
        async move {
            let (mut near, far) = tokio::io::duplex(64 * 1024);
            let (tx, rx) = mpsc::channel(1);
            tx.send(Visitor { io: Box::new(far), circuit: 1 }).await.unwrap();
            drop(tx);
            tokio::spawn(serve(FakeDoor(rx), app, HostLimits::default()));
            near.write_all(text.as_bytes()).await.unwrap();
            let mut s = String::new();
            near.read_to_string(&mut s).await.unwrap();
            let (code, body) = (s[9..12].to_string(), s.split_once("\r\n\r\n").unwrap().1.to_string());
            (code, body)
        }
    };
    let here = "\r\nhost: 127.0.0.1:8655";
    let (code, body) = ask(&format!("GET /route HTTP/1.1{here}"), "").await;
    assert_eq!(code, "200");
    assert!(body.contains(r#""way":"tor","state":"connecting""#), "{body}");
    // Not connected: no decision about the payment, in no known form.
    let pay = format!("POST /v1/tx HTTP/1.1{here}\r\ncontent-type: application/json");
    let (code, body) = ask(&pay, r#"{"raw":"aa"}"#).await;
    assert!(code == "503" && body.contains(r#""maybe_sent":false"#) && !body.contains("\"error\""), "{body}");

    w.net.start().await.unwrap();
    assert_eq!(ask(&pay, r#"{"raw":"aa"}"#).await.0, "200");
    w.way.mood(Mood::Silent);
    let (code, body) = ask(&pay, r#"{"raw":"bb"}"#).await;
    assert!(code == "504" && body.contains(r#""maybe_sent":true"#), "{body}");
    w.way.mood(Mood::Good);

    // A web page in this computer's browser gets nothing.
    let n = w.seen().len();
    for head in [
        "GET /v1/status HTTP/1.1\r\nhost: evil.example:8655".to_string(),
        format!("GET /v1/status HTTP/1.1{here}\r\norigin: https://evil.example"),
        format!("{pay}\r\norigin: https://evil.example"),
        // A picture: no origin at all, and this computer's own host.
        format!("GET /v1/block/1?x=mark HTTP/1.1{here}\r\nsec-fetch-site: cross-site\r\nsec-fetch-mode: no-cors"),
        "GET /v1/status HTTP/1.0".into(),
    ] {
        assert_eq!(ask(&head, "").await.0, "403", "{head}");
    }
    assert_eq!(ask(&format!("GET /elsewhere HTTP/1.1{here}"), "").await.0, "404");
    assert_eq!(ask(&format!("DELETE /v1/tx HTTP/1.1{here}"), "").await.0, "405");
    assert_eq!(w.seen().len(), n);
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
