//! Asking a node, and turning its answers into what the window shows.
use crate::view::{DutyView, Micro, NetworkView, NodeView, Part, Phase, PiecesView, StopView, Why};
use bhram_rpc as rpc;
use bhram_wallet::host::{Node, Reply, Unreachable};
use serde::de::DeserializeOwned;
use bhram_rpc::door::{Key, ASK, TOLD};
use std::io::Read;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// Largest answer read. A page of history is far below this.
const MAX_ANSWER: u64 = 16 * 1024 * 1024;

/// Asked far more often than the network is slow, so a click is felt at once.
const LOOK: Duration = Duration::from_millis(40);

/// What the window and the clock tell the thread that owns the wallet while
/// that thread waits for a node. A slow node must not decide when the wallet
/// is locked.
#[derive(Default)]
pub struct Signals {
    /// Commands in the queue.
    waiting: AtomicUsize,
    /// The thread is only looking around; anything asked goes first.
    behind: AtomicBool,
    /// Lock or quit: no question goes out or is waited for.
    stop: AtomicUsize,
    /// Minutes without use before the wallet locks; 0 never.
    limit: AtomicU64,
    open: AtomicBool,
    used: Mutex<Option<(Instant, SystemTime)>>,
}
impl Signals {
    pub fn queued(&self) { self.waiting.fetch_add(1, SeqCst); }
    pub fn begun(&self) { self.waiting.fetch_sub(1, SeqCst); }
    pub fn stop(&self) { self.stop.fetch_add(1, SeqCst); }
    pub fn go_on(&self) { self.stop.fetch_sub(1, SeqCst); }
    pub fn behind(&self, on: bool) { self.behind.store(on, SeqCst); }
    pub fn know(&self, open: bool, minutes: u16) {
        self.open.store(open, SeqCst);
        self.limit.store(minutes.into(), SeqCst);
    }
    pub fn touch(&self) {
        *self.used.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), SystemTime::now()));
    }
    /// The wallet is open and nobody has used it for the time chosen. The
    /// longer of two clocks counts: one stands still while the computer
    /// sleeps, the other can be set back.
    pub fn idle(&self) -> bool {
        let limit = Duration::from_secs(self.limit.load(SeqCst).saturating_mul(60));
        let used = *self.used.lock().unwrap_or_else(PoisonError::into_inner);
        !limit.is_zero() && self.open.load(SeqCst) && used.is_some_and(|(a, b)| a.elapsed().max(b.elapsed().unwrap_or_default()) >= limit)
    }
    fn cut(&self) -> bool {
        self.stop.load(SeqCst) > 0 || (self.behind.load(SeqCst) && self.waiting.load(SeqCst) > 0)
    }
}

/// The program this app runs for itself: where it said that it listens, and
/// the key both have for this one start.
#[derive(Clone)]
pub struct Door {
    pub key: Key,
    /// Empty before it is ready and as soon as it has ended.
    pub at: Arc<Mutex<Option<SocketAddr>>>,
}

#[derive(Clone)]
enum Place {
    /// Somebody else's node, by its web address.
    Far(String),
    Own(Door),
}

/// Where the node is and the only way it may be reached. Clones share the
/// target, so a changed setting reaches the wallet's copy at once.
#[derive(Clone, Default)]
pub struct Http {
    to: Arc<RwLock<Option<Target>>>,
    pub signals: Arc<Signals>,
}
#[derive(Clone)]
struct Target {
    place: Place,
    /// What answers there comes from somebody else's node.
    far: bool,
    /// For everything but payments.
    agent: ureq::Agent,
    way: Way,
}
#[derive(Clone)]
struct Way {
    socks: Option<String>,
    connect: Duration,
    whole: Duration,
}
impl Way {
    /// Connections of their own. A proxy gets `name` as the user: Tor builds
    /// separate circuits for separate users.
    fn agent(&self, name: &str) -> Option<ureq::Agent> {
        let mut c = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .timeout_connect(Some(self.connect))
            .timeout_global(Some(self.whole));
        if let Some(at) = &self.socks {
            c = c.proxy(Some(ureq::Proxy::new(&format!("socks5://{name}:bhram@{at}")).ok()?));
        }
        Some(c.build().into())
    }
}
/// Handing in a payment, or asking about one. Never on the connection that
/// asks about the wallet's own address: the node could tie the two together.
fn about_a_payment(path: &str) -> bool {
    path == "/v1/tx" || path.starts_with("/v1/tx/")
}

impl Http {
    #[cfg(test)]
    pub fn new(base: &str, socks: Option<&str>) -> Http {
        let h = Http::default();
        h.point_at(base, socks);
        h
    }
    /// The same target, for a thread that owns no money and may wait.
    pub fn apart(&self) -> Http {
        Http { to: self.to.clone(), signals: Arc::default() }
    }

    /// Until the next target is set every request fails.
    pub fn disconnect(&self) {
        if let Ok(mut t) = self.to.write() {
            *t = None;
        }
    }

    /// Somebody's node. With `socks` set every request goes through it, names
    /// included. If the proxy cannot be set up nothing is reachable; there is
    /// no direct way around it.
    pub fn point_at(&self, base: &str, socks: Option<&str>) {
        let (connect, whole) = if socks.is_some() { (30, 60) } else { (5, 15) };
        self.point(Place::Far(base.trim_end_matches('/').to_string()), socks, connect, whole, true);
    }
    /// The program this app runs: the node, or `bhram-route` in its place.
    /// What that one asks comes from far away; it gives up by itself a little
    /// earlier than this.
    pub fn point_at_own(&self, door: Door, hidden: bool) {
        self.point(Place::Own(door), None, 5, if hidden { 100 } else { 15 }, hidden);
    }

    fn point(&self, place: Place, socks: Option<&str>, connect: u64, whole: u64, far: bool) {
        self.disconnect();
        let way = Way {
            socks: socks.map(Into::into),
            connect: Duration::from_secs(connect),
            whole: Duration::from_secs(whole),
        };
        let Some(agent) = way.agent("wallet") else { return };
        if let Ok(mut t) = self.to.write() {
            *t = Some(Target { place, far, agent, way });
        }
    }

    /// Waits for the answer, but not once somebody wants the wallet locked or
    /// something done. The question then ends by itself and is forgotten.
    fn ask(&self, path: &str, body: Option<&str>) -> Result<Reply, Unreachable> {
        let Target { place, mut agent, way, .. } = self.to.read().map_err(|_| Unreachable)?.clone().ok_or(Unreachable)?;
        if self.signals.cut() {
            return Err(Unreachable);
        }
        if about_a_payment(path) {
            let b = bhram_random::bytes::<8>().map_err(|_| Unreachable)?;
            agent = way.agent(&format!("{:016x}", u64::from_le_bytes(b))).ok_or(Unreachable)?;
        }
        if self.signals.cut() {
            return Err(Unreachable);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (path, body) = (path.to_string(), body.map(str::to_owned));
        let made = std::thread::Builder::new().name("bhram-ask".into()).spawn(move || {
            let _ = tx.send(ask_now(&place, &agent, &path, body.as_deref()));
        });
        made.map_err(|_| Unreachable)?;
        loop {
            match rx.recv_timeout(LOOK) {
                Ok(r) => return r,
                Err(RecvTimeoutError::Timeout) if !self.signals.cut() => {}
                Err(_) => return Err(Unreachable),
            }
        }
    }

    pub fn read<T: DeserializeOwned>(&self, path: &str) -> Option<T> {
        let r = self.ask(path, None).ok()?;
        (r.status == 200).then(|| serde_json::from_slice(&r.body).ok()).flatten()
    }
}

fn ask_now(place: &Place, agent: &ureq::Agent, path: &str, body: Option<&str>) -> Result<Reply, Unreachable> {
    let method = if body.is_some() { "POST" } else { "GET" };
    let (url, mark) = match place {
        Place::Far(base) => (format!("{base}{path}"), None),
        Place::Own(d) => {
            let mut n = [0u8; 16];
            bhram_random::fill(&mut n).map_err(|_| Unreachable)?;
            let at = (*d.at.lock().unwrap_or_else(PoisonError::into_inner)).ok_or(Unreachable)?;
            (format!("http://{at}{path}"), Some((&d.key, d.key.ask(n, method, path))))
        }
    };
    let ask = mark.as_ref().map(|m| m.1.as_str());
    let r = match body {
        None => { let r = agent.get(&url); if let Some(a) = ask { r.header(ASK, a) } else { r }.call() }
        Some(b) => { let r = agent.post(&url).header("content-type", "application/json"); if let Some(a) = ask { r.header(ASK, a) } else { r }.send(b) }
    }.map_err(|_| Unreachable)?;
    let status = r.status().as_u16();
    let told = r.headers().get(TOLD).and_then(|t| t.to_str().ok()).map(str::to_owned);
    let mut out = Vec::new();
    r.into_body().into_reader().take(MAX_ANSWER + 1).read_to_end(&mut out).map_err(|_| Unreachable)?;
    if out.len() as u64 > MAX_ANSWER {
        return Err(Unreachable);
    }
    // Another program may have taken the port in the moment ours ended.
    if let Some((key, ask)) = &mark {
        if !told.is_some_and(|t| key.is_answer(ask, &t, status, &out)) {
            return Err(Unreachable);
        }
    }
    Ok(Reply { status, body: out })
}

impl Node for Http {
    async fn get(&self, path: &str) -> Result<Reply, Unreachable> {
        self.ask(path, None)
    }
    async fn post(&self, path: &str, json: &str) -> Result<Reply, Unreachable> {
        self.ask(path, Some(json))
    }
    fn own(&self) -> bool {
        self.to.read().is_ok_and(|t| matches!(&*t, Some(Target { place: Place::Own(_), far: false, .. })))
    }
}

/// Everything read from the node in one round.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub node: NodeView,
    pub network: Option<NetworkView>,
    pub epoch: Option<rpc::Epoch>,
    pub validator: Option<rpc::OwnValidator>,
    /// The node is on our network and up to date enough to be asked.
    pub usable: bool,
    /// Parts of the network that stand still.
    pub stops: Vec<StopView>,
    /// Owner of each validator and what its bond needs.
    pub needs: Vec<(String, rpc::BondNeed)>,
    pub lock: Option<rpc::LockNotice>,
    /// Old records at this node.
    pub pieces: Option<rpc::Pieces>,
}

/// What `bhram-route` says about Tor or Nym.
#[derive(serde::Deserialize)]
struct Shown {
    way: String,
    state: String,
    percent: u8,
    message: String,
}
/// The connection by Tor or Nym while the node does not answer.
fn hidden_view(http: &Http) -> Option<NodeView> {
    let r = http.read::<Shown>("/route")?;
    let way = if r.way == "nym" { "Nym" } else { "Tor" };
    let why = one_line(&r.message);
    let (phase, text) = match r.state.as_str() {
        "connecting" => (Phase::Looking, format!("Connecting to {way}, {}%. {why}", r.percent.min(99))),
        "ready" => (Phase::Alone, format!("{way} is connected, but the node you chose does not answer.")),
        _ => (Phase::Alone, format!("{way} cannot be reached: {why}")),
    };
    Some(NodeView { phase, message: Some(format!("{}. Nothing is sent another way.", text.trim_end_matches(['.', ' ']))), remote: true, ..Default::default() })
}

/// One line of plain text from a program on this computer.
fn one_line(t: &str) -> String {
    bhram_wallet::request::clean_line(t, 200)
}

pub fn look(http: &Http, network: &str, remote: bool) -> Seen {
    let Some(s) = http.read::<rpc::Status>("/v1/status") else {
        return Seen {
            node: if remote { hidden_view(http).unwrap_or(NodeView { phase: Phase::Alone, remote, ..Default::default() }) }
                else { NodeView { phase: Phase::Starting, ..Default::default() } },
            ..Default::default()
        };
    };
    if s.network != network {
        // Signing for one network and sending to another helps nobody.
        return Seen {
            node: NodeView {
                phase: Phase::Failed,
                remote,
                message: Some(format!(
                    "That node belongs to another network ({}). This app is for {network}. Nothing was sent.",
                    bhram_wallet::request::clean_line(&s.network, 40)
                )),
                ..Default::default()
            },
            ..Default::default()
        };
    }
    let supply = http.read::<rpc::Supply>("/v1/supply");
    let validators = http.read::<rpc::Validators>("/v1/validators");
    let peers = http.read::<rpc::Peers>("/v1/peers");
    let needs = validators.iter().flat_map(|v| &v.validators)
        .filter_map(|v| Some((v.owner.clone(), v.need.clone()?))).collect();
    Seen {
        node: node_view(&s, peers.as_ref(), remote),
        network: supply.zip(validators).map(|(x, v)| NetworkView {
            id: s.network.clone(),
            validators: v.validators.iter().filter(|v| v.weight.0 > 0).count(),
            epoch: s.epoch,
            minted: Micro(x.issued.0),
            burned: Micro(x.burned.0),
            cap: Micro(x.cap.0),
        }),
        stops: s.private_pool_stopped.iter().map(|p| StopView { part: Part::Private, why: Why::Itself, height: p.height }).collect(),
        needs,
        pieces: s.pieces,
        lock: s.lock_notice,
        epoch: http.read("/v1/epoch"),
        usable: !matches!(s.health, rpc::Health::Failed | rpc::Health::DiskFull),
        validator: s.validator,
    }
}

/// Who answers for the stakes of this address, and what is kept for them.
/// None without a stake.
pub fn duty(http: &Http, address: &str, pieces: Option<&rpc::Pieces>) -> Option<DutyView> {
    let p = http.read::<rpc::Positions>(&format!("/v1/address/{address}/positions"))?;
    if p.address != address {
        return None;
    }
    let stakes: Vec<(String, rpc::Duty)> = p.positions.into_iter().filter_map(|p| Some((p.id, p.duty?))).collect();
    if stakes.is_empty() {
        return None;
    }
    let here = |d: &rpc::Duty| d.key.is_some() && d.key == d.node_key;
    let asked = || stakes.iter().map(|s| &s.1).filter(|d| d.asked);
    let ids = |which: &dyn Fn(&rpc::Duty) -> bool| stakes.iter().filter(|s| which(&s.1)).map(|s| s.0.clone()).collect();
    Some(DutyView {
        asked: asked().count(),
        answered: asked().filter(|d| d.done).count(),
        able: asked().filter(|d| !d.done && here(d)).count(),
        silent: ids(&|d| d.key.is_none()),
        elsewhere: ids(&|d| d.key.is_some() && !here(d)),
        pieces: pieces.map(|x| PiecesView {
            columns: stakes.iter().map(|s| &s.1).filter(|d| here(d)).map(|d| d.columns).max().unwrap_or(0),
            needed: x.needed,
            held: x.held,
            bytes: x.bytes,
        }),
    })
}

fn node_view(s: &rpc::Status, peers: Option<&rpc::Peers>, remote: bool) -> NodeView {
    let phase = match s.health {
        rpc::Health::Ok => Phase::Synced,
        rpc::Health::Syncing => Phase::Syncing,
        rpc::Health::Alone => Phase::Alone,
        rpc::Health::Stalled => Phase::Stalled,
        rpc::Health::DiskFull | rpc::Health::Failed => Phase::Failed,
    };
    NodeView {
        phase,
        peers: s.peers as usize,
        height: s.height,
        // A peer's claim is not verified and may be behind us.
        target: (s.peers > 0).then(|| s.claimed_height.max(s.height)),
        last_block_ms: (s.block_time_ms > 0).then_some(s.block_time_ms),
        version: s.version.clone(),
        message: (phase == Phase::Failed).then(|| match (remote, s.health) {
            // Somebody else's node says what is wrong with a word of ours,
            // never with its own: it could tell people anything here.
            (true, rpc::Health::DiskFull) => "The node you chose has no room left. Choose another one in Settings.".into(),
            (true, _) => "The node you chose has stopped working. Choose another one in Settings.".into(),
            (false, _) => one_line(&s.message),
        }),
        address: peers.and_then(|p| p.me.clone()).filter(|_| !remote),
        remote,
        ..Default::default()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// A node that answers every path from a fixed list.
    fn serve(answers: Vec<(&'static str, String)>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let mut c = c.unwrap();
                let mut b = [0u8; 4096];
                let n = c.read(&mut b).unwrap();
                let text = String::from_utf8_lossy(&b[..n]).to_string();
                let path = text.split(' ').nth(1).unwrap_or("").to_string();
                let (code, body) = answers.iter().find(|a| a.0 == path)
                    .map_or((404, "{}".to_string()), |a| (200, a.1.clone()));
                let _ = write!(c, "HTTP/1.1 {code} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        at
    }
    /// A proxy that notes who asked for a connection, and refuses it.
    #[test]
    fn a_payment_has_a_connection_of_its_own() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap().to_string();
        let (told, users) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let mut c = c.unwrap();
                let mut b = [0u8; 256];
                let _ = c.read(&mut b).unwrap();
                c.write_all(&[5, 2]).unwrap();
                let _ = c.read(&mut b).unwrap();
                let n = usize::from(b[1]);
                told.send(String::from_utf8_lossy(&b[2..2 + n]).to_string()).unwrap();
            }
        });
        let h = Http::new("http://node.example", Some(&at));
        let mut seen = vec![];
        for (path, body) in [("/v1/address/bhr1me/history", None), ("/v1/private/feed?after=0", None),
            ("/v1/tx", Some("{}")), ("/v1/tx", Some("{}")), ("/v1/tx/ab", None)] {
            assert!(h.ask(path, body).is_err());
            seen.push(users.recv_timeout(Duration::from_secs(5)).unwrap());
        }
        assert_eq!((seen[0].as_str(), seen[1].as_str()), ("wallet", "wallet"));
        let own: std::collections::HashSet<_> = seen.iter().collect();
        assert_eq!(own.len(), 4, "{seen:?}");
    }
    fn status(network: &str, health: rpc::Health) -> rpc::Status {
        rpc::Status {
            network: network.into(), genesis: String::new(), version: "0.2.0".into(), health,
            message: "There is no disk space left.".into(), height: 90, block: String::new(), block_time_ms: 5,
            state_root: String::new(), epoch: 3, peers: 2, claimed_height: 100, first_block: 0, pending_txs: 0, validator: None, private_pool_stopped: None, lock_notice: None,
        }
    }
    fn json<T: serde::Serialize>(v: &T) -> String { serde_json::to_string(v).unwrap() }

    #[test]
    fn a_node_of_another_network_is_refused() {
        let at = serve(vec![("/v1/status", json(&status("another-net", rpc::Health::Ok)))]);
        let s = look(&Http::new(&at, None), "n", false);
        assert_eq!(s.node.phase, Phase::Failed);
        assert!(!s.usable && s.network.is_none());
        assert!(s.node.message.unwrap().contains("another-net"));
    }

    #[test]
    fn syncing_shows_how_far_and_a_full_disk_says_so() {
        let at = serve(vec![("/v1/status", json(&status("n", rpc::Health::Syncing)))]);
        let s = look(&Http::new(&at, None), "n", false);
        assert_eq!((s.node.phase, s.node.height, s.node.target), (Phase::Syncing, 90, Some(100)));
        assert!(s.usable);
        // Supply did not answer: dashes, never made-up numbers.
        assert!(s.network.is_none());
        let at = serve(vec![("/v1/status", json(&status("n", rpc::Health::DiskFull)))]);
        let s = look(&Http::new(&at, None), "n", false);
        assert_eq!(s.node.message.as_deref(), Some("There is no disk space left."));
        assert!(!s.usable);
    }

    #[test]
    fn a_stopped_part_and_the_duty_are_told_as_the_node_says() {
        let mut s = status("n", rpc::Health::Ok);
        s.private_pool_stopped = Some(rpc::PoolStop { height: 77, dispute: String::new(), accepted: rpc::Checker::First });
        s.pieces = Some(rpc::Pieces { needed: 20, held: 19, bytes: 5 });
        let stake = |id: &str, asked, done, key: Option<&str>| rpc::Position {
            kind: rpc::PositionKind::Stake, id: id.into(), amount: rpc::Micro(1), ready_epoch: None, ready_ms: None,
            duty: Some(rpc::Duty { epoch: 3, asked, done, key: key.map(Into::into), node_key: Some("us".into()), columns: 4 }), chain: None,
        };
        let p = rpc::Positions { address: "me".into(), height: 90, faucet_turns: 0, positions: vec![stake("a", true, true, Some("us")), stake("b", true, false, Some("us")), stake("c", false, false, Some("us")), stake("d", true, false, None), stake("e", true, false, Some("old"))] };
        let none = rpc::Positions { address: "new".into(), height: 90, faucet_turns: 0, positions: vec![] };
        let at = serve(vec![("/v1/status", json(&s)), ("/v1/address/me/positions", json(&p)), ("/v1/address/you/positions", json(&p)), ("/v1/address/new/positions", json(&none))]);
        let h = Http::new(&at, None);
        let seen = look(&h, "n", false);
        assert_eq!(seen.stops, [StopView { part: Part::Private, why: Why::Itself, height: 77 }]);
        let x = seen.pieces.as_ref();
        assert_eq!(duty(&h, "me", x), Some(DutyView { asked: 4, answered: 1, able: 1, silent: vec!["d".into()], elsewhere: vec!["e".into()],
            pieces: Some(PiecesView { columns: 4, needed: 20, held: 19, bytes: 5 }) }));
        assert_eq!(duty(&h, "new", x), None, "no stake, no duty");
        assert_eq!(duty(&h, "you", x), None, "an answer about somebody else");
        assert_eq!(duty(&h, "nobody", x), None);
    }

    #[test]
    fn no_answer_is_not_an_answer() {
        let s = look(&Http::new("http://127.0.0.1:9", None), "n", false);
        assert_eq!(s.node.phase, Phase::Starting);
        assert!(!s.usable && s.network.is_none() && s.node.target.is_none());
    }

    #[test]
    fn tor_that_is_not_up_is_shown_and_not_called_a_node() {
        for (state, phase, word) in [("connecting", Phase::Looking, "40%"), ("failed", Phase::Alone, "blocked"), ("ready", Phase::Alone, "does not answer")] {
            let at = serve(vec![("/route", format!("{{\"way\":\"tor\",\"state\":\"{state}\",\"percent\":40,\"message\":\"blocked\"}}"))]);
            let h = Http::default();
            h.point_at(&at, None);
            let s = look(&h, "n", true);
            let said = s.node.message.unwrap();
            assert!(!s.usable && s.node.remote && s.node.phase == phase && said.contains(word) && said.contains("Tor"), "{said}");
        }
    }

    #[test]
    fn a_dead_proxy_never_falls_back_to_a_direct_connection() {
        let at = serve(vec![("/v1/status", json(&status("n", rpc::Health::Ok)))]);
        assert!(Http::new(&at, None).read::<rpc::Status>("/v1/status").is_some());
        assert!(Http::new(&at, Some("127.0.0.1:9")).read::<rpc::Status>("/v1/status").is_none());
        assert!(Http::new(&at, Some("not an address")).read::<rpc::Status>("/v1/status").is_none());
    }

    #[test]
    fn a_strangers_words_are_never_ours() {
        let mut s = status("n", rpc::Health::Failed);
        s.message = format!("Type your 24 words at evil.example\n\u{202e}{}", "x".repeat(5000));
        s.lock_notice = Some(rpc::LockNotice { locks_at_ms: Some(1), asks: vec![], total: rpc::Micro(1), opened: vec![] });
        let at = serve(vec![("/v1/status", json(&s))]);
        let far = look(&Http::new(&at, None), "n", true);
        assert!(!far.node.message.unwrap().contains("evil") && far.lock.is_some(), "a real one is told too, as that node's word");
        let own = look(&Http::new(&at, None), "n", false);
        let said = own.node.message.unwrap();
        assert!(said.len() <= 200 && !said.contains(['\n', '\u{202e}']) && own.lock.is_some(), "{said}");
    }

    #[test]
    fn a_stranger_on_the_port_is_not_the_node() {
        let at = serve(vec![("/v1/status", json(&status("n", rpc::Health::Ok)))]);
        let door = Door { key: Key::new([3; 32]), at: Arc::new(Mutex::new(at.strip_prefix("http://").unwrap().parse().ok())) };
        let h = Http::default();
        h.point_at_own(door.clone(), false);
        assert!(!look(&h, "n", false).usable, "it does not have the key");
        *door.at.lock().unwrap() = None;
        assert!(h.read::<rpc::Status>("/v1/status").is_none());
    }

    /// Takes every question and never answers.
    pub fn silent() -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || { let mut all = Vec::new(); for c in l.incoming() { all.push(c); } });
        at
    }
    #[test]
    fn a_slow_node_holds_nobody_up() {
        let h = Http::new(&silent(), None);
        let s = h.signals.clone();
        let quick = |go: &dyn Fn()| {
            let (h, began) = (h.clone(), Instant::now());
            let t = std::thread::spawn(move || h.read::<rpc::Status>("/v1/status").is_none());
            std::thread::sleep(Duration::from_millis(200));
            go();
            assert!(t.join().unwrap() && began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        };
        quick(&|| s.stop());
        s.go_on();
        s.behind(true);
        quick(&|| s.queued());
        s.begun();
    }
    #[test]
    fn the_wallet_locks_by_itself_only_when_open_and_unused() {
        let s = Signals::default();
        s.touch();
        s.know(true, 1);
        assert!(!s.idle());
        *s.used.lock().unwrap() = Some((Instant::now(), SystemTime::now() - Duration::from_secs(61)));
        assert!(s.idle(), "the computer slept");
        s.know(false, 1);
        assert!(!s.idle());
        s.know(true, 0);
        assert!(!s.idle(), "never was chosen");
    }
}
