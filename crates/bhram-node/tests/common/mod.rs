//! Drives real `bhram` processes the way a person would: through the
//! command line, the config file and the API.
#![allow(dead_code)]
use bhram_core::*;
use bhram_rpc as rpc;
use serde::de::DeserializeOwned;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::str::FromStr;
use std::time::{Duration, Instant};

pub const BIN: &str = env!("CARGO_BIN_EXE_bhram");

pub struct Node {
    pub dir: PathBuf,
    pub api: u16,
    child: Option<Child>,
    pub env: Vec<(String, String)>,
}
pub struct Net {
    pub root: tempfile::TempDir,
    pub nodes: Vec<Node>,
}

pub fn free_base(n: u16) -> u16 {
    // A run of free ports for the API and, 1000 higher, for peers. Tests
    // run side by side and start their nodes later, so what one was given
    // no other gets. Below the ports systems give to outgoing connections.
    static GIVEN: std::sync::Mutex<Vec<u16>> = std::sync::Mutex::new(Vec::new());
    let mut given = GIVEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for _ in 0..200 {
        let p = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let base = 10_000 + p % 20_000;
        // No test asks for more than 40.
        let apart = |a: u16, b: u16| a.abs_diff(b) >= 40;
        if given.iter().any(|b| [*b, b + 1000].iter().any(|b| !apart(base, *b) || !apart(base + 1000, *b))) {
            continue;
        }
        let ok = (0..n).all(|i| {
            TcpListener::bind(("127.0.0.1", base + i)).is_ok()
                && std::net::UdpSocket::bind(("127.0.0.1", base + 1000 + i)).is_ok()
        });
        if ok {
            given.push(base);
            return base;
        }
    }
    panic!("no free ports");
}

pub fn bhram(args: &[&str]) -> Output {
    Command::new(BIN).args(args).stdin(Stdio::null()).output().unwrap()
}
pub fn ok(args: &[&str]) -> String {
    let o = bhram(args);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(o.status.success(), "{args:?}\n{out}\n{}", String::from_utf8_lossy(&o.stderr));
    out
}

impl Net {
    /// Folders for `n` validators plus one spare port.
    pub fn new(n: u8, epoch_s: u64) -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = free_base(u16::from(n) + 3);
        ok(&["devnet", "--prepare", "--dir", root.path().to_str().unwrap(), "--nodes",
            &n.to_string(), "--epoch", &epoch_s.to_string(), "--port", &base.to_string()]);
        let nodes = (0..u16::from(n))
            .map(|i| Node {
                dir: root.path().join(format!("devnet/node-{}", i + 1)),
                api: base + i,
                child: None,
                env: vec![],
            })
            .collect();
        Self { root, nodes }
    }
    pub fn start_all(&mut self) {
        for n in &mut self.nodes {
            n.start();
        }
    }
    /// A node that is not a validator and knows one peer.
    pub fn follower(&self, name: &str, with_peer: &Node) -> Node {
        let dir = self.root.path().join(name);
        let api = self.nodes.last().unwrap().api + 1 + self.root.path().read_dir().unwrap().count() as u16 - 1;
        let pass = self.root.path().join(format!("{name}-pass"));
        std::fs::write(&pass, "follower passphrase").unwrap();
        let peers: rpc::Peers = with_peer.get("/v1/peers").unwrap();
        let genesis = self.nodes[0].dir.join("genesis.bhram");
        ok(&["init", "--dir", dir.to_str().unwrap(), "--genesis", genesis.to_str().unwrap(),
            "--seed", &peers.me.unwrap(), "--passphrase-file", pass.to_str().unwrap()]);
        std::fs::copy(&pass, dir.join("passphrase")).unwrap();
        let conf = dir.join("config.toml");
        let text = std::fs::read_to_string(&conf).unwrap()
            .replace("\"0.0.0.0:8644\"", &format!("\"127.0.0.1:{}\"", api + 1000))
            .replace("    \"[::]:8644\",\n", "")
            .replace("relays = \"public\"", "relays = \"off\"")
            .replace("lan = true", "lan = false")
            .replace("127.0.0.1:8645", &format!("127.0.0.1:{api}"));
        std::fs::write(&conf, text).unwrap();
        Node { dir, api, child: None, env: vec![] }
    }
    pub fn heights(&self) -> Vec<Option<u64>> {
        self.nodes.iter().map(|n| n.status().map(|s| s.height)).collect()
    }
    pub fn genesis(&self) -> GenesisHash {
        self.genesis_of(0)
    }
    pub fn genesis_of(&self, i: usize) -> GenesisHash {
        GenesisHash::from_str(&self.nodes[i].status().unwrap().genesis).unwrap()
    }
}

impl Node {
    pub fn start(&mut self) {
        assert!(self.child.is_none());
        let log = std::fs::OpenOptions::new().create(true).append(true)
            .open(self.dir.join("node.log")).unwrap();
        self.child = Some(
            Command::new(BIN).args(["run", "--stop-with-stdin", "--dir"]).arg(&self.dir)
                .arg("--passphrase-file").arg(self.dir.join("passphrase"))
                .envs(self.env.iter().cloned())
                .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(log)
                .spawn().unwrap(),
        );
    }
    pub fn running(&self) -> bool {
        self.child.is_some()
    }
    /// Power cut: no chance to tidy up.
    pub fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            c.kill().unwrap();
            c.wait().unwrap();
        }
    }
    /// Asked to stop, as the desktop app asks it on every system: its input
    /// closes. Returns whether it ended by itself, cleanly.
    pub fn stop(&mut self) -> bool {
        if let Some(c) = &mut self.child {
            drop(c.stdin.take());
        }
        self.ended()
    }
    /// Asked by the signal a service manager on Unix sends.
    #[cfg(unix)]
    pub fn terminate(&mut self) -> bool {
        if let Some(c) = &self.child {
            Command::new("kill").args(["-TERM", &c.id().to_string()]).status().unwrap();
        }
        self.ended()
    }
    fn ended(&mut self) -> bool {
        let Some(mut c) = self.child.take() else { return false };
        let end = Instant::now() + Duration::from_secs(40);
        while Instant::now() < end {
            if let Some(s) = c.try_wait().unwrap() {
                return s.success();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        c.kill().unwrap();
        c.wait().unwrap();
        false
    }
    pub fn exited(&mut self) -> Option<std::process::ExitStatus> {
        self.child.as_mut().and_then(|c| c.try_wait().unwrap())
    }
    pub fn http(&self, method: &str, path: &str, body: &str) -> Option<(u16, Vec<u8>)> {
        let mut s = TcpStream::connect(("127.0.0.1", self.api)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(20))).ok()?;
        write!(s, "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\
            content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).ok()?;
        let mut out = vec![];
        s.read_to_end(&mut out).ok()?;
        let at = out.windows(4).position(|w| w == b"\r\n\r\n")?;
        let code = std::str::from_utf8(out.get(9..12)?).ok()?.parse().ok()?;
        Some((code, out[at + 4..].to_vec()))
    }
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Option<T> {
        let (code, body) = self.http("GET", path, "")?;
        (code == 200).then(|| serde_json::from_slice(&body).unwrap())
    }
    pub fn status(&self) -> Option<rpc::Status> {
        self.get("/v1/status")
    }
    pub fn submit(&self, tx: &Tx) -> Option<rpc::Submitted> {
        let body = format!("{{\"raw\":\"{}\"}}", hex::encode(tx.to_bytes()));
        let (code, body) = self.http("POST", "/v1/tx", &body)?;
        if code != 200 {
            eprintln!("submit: {code} {}", String::from_utf8_lossy(&body));
            return None;
        }
        Some(serde_json::from_slice(&body).unwrap())
    }
    #[cfg(target_os = "linux")]
    pub fn memory_mb(&self) -> u64 {
        let id = self.child.as_ref().unwrap().id();
        let text = std::fs::read_to_string(format!("/proc/{id}/status")).unwrap();
        let line = text.lines().find(|l| l.starts_with("VmRSS:")).unwrap();
        line.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024
    }
    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("node.log")).unwrap_or_default()
    }
}
impl Drop for Node {
    fn drop(&mut self) {
        self.kill();
    }
}
impl Drop for Net {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for n in &self.nodes {
                let log = n.log();
                let tail: Vec<_> = log.lines().rev().take(12).collect();
                eprintln!("--- {} ({:?})", n.dir.display(), n.status().map(|s| (s.height, s.health, s.message)));
                for l in tail.iter().rev() {
                    eprintln!("{l}");
                }
            }
        }
    }
}

pub fn until<T>(what: &str, secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// An hour from now. In steps of an hour, so that the same payment made
/// again is the same transaction.
fn end() -> u64 {
    const HOUR: u64 = 3_600_000;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    (now / HOUR + 2) * HOUR
}

/// A person with a key, drawing test coins and paying.
pub struct Person(pub KeyPair);
impl Person {
    pub fn new(n: u8) -> Self {
        Self(KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap())
    }
    pub fn address(&self) -> String {
        self.0.address().to_string()
    }
    pub fn faucet(&self, net: &GenesisHash, nonce: u64) -> Tx {
        let amount = Amount::from_micro(100_000_000).unwrap();
        let p = Payload::Faucet { to: self.0.commit(), amount, nonce };
        let mut tx = Tx::new(*net, p, vec![], vec![], Amount::ZERO, end());
        tx.sign(&self.0).unwrap();
        tx
    }
    pub fn pay(&self, net: &GenesisHash, from: &rpc::Note, to: &Person, micro: u64) -> Tx {
        let a = |m| Amount::from_micro(m).unwrap();
        let fee = bhram_core::params::MIN_FEE_MICRO;
        let out = |value, owner: &Person| TxOut { value: a(value), owner: owner.0.commit(), lock: None };
        let input = TxIn { note: NoteId::from_str(&from.id).unwrap(), unlock: Unlock::Key };
        let mut tx = Tx::new(*net, Payload::Transfer, vec![input],
            vec![out(micro, to), out(from.value.0 - micro - fee, self)], a(fee), end());
        tx.sign(&self.0).unwrap();
        tx
    }
    pub fn notes(&self, n: &Node) -> Vec<rpc::Note> {
        n.get::<rpc::Notes>(&format!("/v1/address/{}/notes?limit=200", self.address())).unwrap().notes
    }
    pub fn balance(&self, n: &Node) -> u64 {
        self.notes(n).iter().map(|x| x.value.0).sum()
    }
}
pub fn state_of(n: &Node, tx: &Tx) -> Option<rpc::TxState> {
    n.get::<rpc::Tx>(&format!("/v1/tx/{}", tx.hash())).map(|t| t.state)
}
pub fn finalise(n: &Node, tx: &Tx, secs: u64) {
    until("payment is final", secs, || {
        let s = n.submit(tx)?;
        assert_ne!(s.state, rpc::TxState::Refused, "{:?}", s.reason);
        (s.state == rpc::TxState::Final).then_some(())
    });
}
pub fn root_at(n: &Node, h: u64) -> Option<(String, String)> {
    n.get::<rpc::Block>(&format!("/v1/block/{h}")).map(|b| (b.hash, b.state_root))
}
pub fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}
