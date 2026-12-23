//! Asking a node, and turning its answers into what the window shows.
use crate::view::{Micro, NetworkView, NodeView, Phase};
use bhram_rpc as rpc;
use bhram_wallet::host::{Node, Reply, Unreachable};
use serde::de::DeserializeOwned;
use std::io::Read;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Largest answer read. A page of history is far below this.
const MAX_ANSWER: u64 = 16 * 1024 * 1024;

/// Where the node is and the only way it may be reached. Clones share the
/// target, so a changed setting reaches the wallet's copy at once.
#[derive(Clone, Default)]
pub struct Http {
    to: Arc<RwLock<Option<Target>>>,
}
#[derive(Clone)]
struct Target {
    base: String,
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
    pub fn new(base: &str, socks: Option<&str>) -> Http {
        let h = Http::default();
        h.point_at(base, socks);
        h
    }

    /// Until the next `point_at` every request fails.
    pub fn disconnect(&self) {
        if let Ok(mut t) = self.to.write() {
            *t = None;
        }
    }

    /// With `socks` set every request goes through it, names included. If
    /// the proxy cannot be set up nothing is reachable; there is no direct
    /// way around it.
    pub fn point_at(&self, base: &str, socks: Option<&str>) {
        let (connect, whole) = if socks.is_some() { (30, 60) } else { (5, 15) };
        self.point(base, socks, connect, whole);
    }
    /// `base` is `bhram-route` on this computer. What it asks comes from
    /// far away; it gives up by itself a little earlier than this.
    pub fn point_at_route(&self, base: &str) {
        self.point(base, None, 5, 100);
    }

    fn point(&self, base: &str, socks: Option<&str>, connect: u64, whole: u64) {
        self.disconnect();
        let way = Way {
            socks: socks.map(Into::into),
            connect: Duration::from_secs(connect),
            whole: Duration::from_secs(whole),
        };
        let Some(agent) = way.agent("wallet") else { return };
        if let Ok(mut t) = self.to.write() {
            *t = Some(Target { base: base.trim_end_matches('/').to_string(), agent, way });
        }
    }

    fn ask(&self, path: &str, body: Option<&str>) -> Result<Reply, Unreachable> {
        let Target { base, mut agent, way } = self.to.read().map_err(|_| Unreachable)?.clone().ok_or(Unreachable)?;
        if about_a_payment(path) {
            let mut b = [0u8; 8];
            getrandom::fill(&mut b).map_err(|_| Unreachable)?;
            agent = way.agent(&format!("{:016x}", u64::from_le_bytes(b))).ok_or(Unreachable)?;
        }
        let url = format!("{base}{path}");
        let r = match body {
            None => agent.get(&url).call(),
            Some(b) => agent.post(&url).header("content-type", "application/json").send(b),
        };
        let r = r.map_err(|_| Unreachable)?;
        let status = r.status().as_u16();
        let mut out = Vec::new();
        r.into_body().into_reader().take(MAX_ANSWER + 1).read_to_end(&mut out).map_err(|_| Unreachable)?;
        if out.len() as u64 > MAX_ANSWER {
            return Err(Unreachable);
        }
        Ok(Reply { status, body: out })
    }

    pub fn read<T: DeserializeOwned>(&self, path: &str) -> Option<T> {
        let r = self.ask(path, None).ok()?;
        (r.status == 200).then(|| serde_json::from_slice(&r.body).ok()).flatten()
    }
}

impl Node for Http {
    async fn get(&self, path: &str) -> Result<Reply, Unreachable> {
        self.ask(path, None)
    }
    async fn post(&self, path: &str, json: &str) -> Result<Reply, Unreachable> {
        self.ask(path, Some(json))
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
    /// The private pool takes no payments any more.
    pub pool_stopped: bool,
    /// Owner of each validator and what its bond needs.
    pub needs: Vec<(String, rpc::BondNeed)>,
    pub lock: Option<rpc::LockNotice>,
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
    let why: String = r.message.chars().filter(|c| !c.is_control()).take(200).collect();
    let (phase, text) = match r.state.as_str() {
        "connecting" => (Phase::Looking, format!("Connecting to {way}, {}%. {why}", r.percent.min(99))),
        "ready" => (Phase::Alone, format!("{way} is connected, but the node you chose does not answer.")),
        _ => (Phase::Alone, format!("{way} cannot be reached: {why}")),
    };
    Some(NodeView { phase, message: Some(format!("{}. Nothing is sent another way.", text.trim_end_matches(['.', ' ']))), remote: true, ..Default::default() })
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
                    s.network.chars().filter(|c| !c.is_control()).take(40).collect::<String>()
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
        pool_stopped: s.private_pool_stopped.is_some(),
        needs,
        lock: s.lock_notice,
        epoch: http.read("/v1/epoch"),
        usable: !matches!(s.health, rpc::Health::Failed | rpc::Health::DiskFull),
        validator: s.validator,
    }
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
        message: (phase == Phase::Failed).then(|| s.message.clone()),
        address: peers.and_then(|p| p.me.clone()).filter(|_| !remote),
        remote,
        ..Default::default()
    }
}

/// Rewards appear in blocks without a transaction. (list, complete)
pub fn rewards(http: &Http, address: &str) -> Option<(Vec<rpc::HistoryItem>, bool)> {
    let mut out = Vec::new();
    let mut before = String::new();
    for _ in 0..10 {
        let page = http.read::<rpc::History>(&format!("/v1/address/{address}/history?limit=200{before}"))?;
        out.extend(page.items.into_iter().filter(|i| matches!(i.kind, rpc::HistoryKind::VoteReward | rpc::HistoryKind::DutyReward)));
        match page.next {
            None => return Some((out, true)),
            Some(n) if n.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_:,".contains(&b)) => before = format!("&before={n}"),
            Some(_) => return None,
        }
    }
    Some((out, false))
}

#[cfg(test)]
mod tests {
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
            state_root: String::new(), epoch: 3, peers: 2, claimed_height: 100, first_block: 0, pending_txs: 0, validator: None, private_pool_stopped: None, self_names_stopped: None, lock_notice: None,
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
            h.point_at_route(&at);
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
}
