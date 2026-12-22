//! Real Tor, small and private: three directory authorities and five more
//! relays (the `tor` program) on this computer, with our own Tor inside
//! the program as wallet and as node.
//!
//! The guard: all of it runs in a network of its own whose only interface
//! is loopback, so nothing outside can be reached, and the kernel ends our
//! process if it makes a UDP socket, which any name lookup or clock
//! request would need.
//!
//! Needs Linux, `tor`, `tor-gencert`, `python3` and `unshare`. Takes
//! about three minutes.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use axum::extract::{ConnectInfo, Request, State as Keep};
use bhram_privnet::host::{serve, HostLimits};
use bhram_privnet::tor::Tor;
use bhram_privnet::{Consent, Direct, Limits, Outcome, Privnet, Route, State, Target};
use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RELAYS: usize = 8;
const AUTHORITIES: usize = 3;

/// Runs the test again inside its own network and reports how it went.
fn outside() -> bool {
    if std::env::var_os("BHRAM_OWN_NETWORK").is_some() {
        return false;
    }
    let up = "import socket,fcntl,struct;fcntl.ioctl(socket.socket(socket.AF_INET,\
              socket.SOCK_DGRAM),0x8914,struct.pack('16sh',b'lo',0x49))";
    let ok = Command::new("unshare")
        .args(["--map-root-user", "--net", "sh", "-c", "python3 -c \"$UP\" && exec \"$0\" --nocapture"])
        .arg(std::env::current_exe().unwrap())
        .env("UP", up)
        .env("BHRAM_OWN_NETWORK", "1")
        .status()
        .unwrap();
    assert!(ok.success(), "the test failed in its own network; see above");
    true
}
fn guard() {
    let links = std::fs::read_to_string("/proc/net/dev").unwrap();
    let links: Vec<_> = links.lines().filter_map(|l| l.split_once(':')).map(|l| l.0.trim()).collect();
    assert_eq!(links, ["lo"]);
    let e = std::net::TcpStream::connect("1.1.1.1:443").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NetworkUnreachable);
}
fn no_udp() {
    use seccompiler::{
        SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };
    let is = |n, op, v| SeccompCondition::new(n, SeccompCmpArgLen::Dword, op, v).unwrap();
    let udp = |family| {
        let kind = is(1, SeccompCmpOp::MaskedEq(0xf), 2);
        SeccompRule::new(vec![is(0, SeccompCmpOp::Eq, family), kind]).unwrap()
    };
    let socket = if cfg!(target_arch = "x86_64") { 41 } else { 198 };
    let filter = SeccompFilter::new(
        [(socket, vec![udp(2), udp(10)])].into_iter().collect(),
        SeccompAction::Allow,
        SeccompAction::KillProcess,
        std::env::consts::ARCH.try_into().unwrap(),
    );
    let program: seccompiler::BpfProgram = filter.unwrap().try_into().unwrap();
    seccompiler::apply_filter_all_threads(&program).unwrap();
}

struct Net {
    dir: PathBuf,
    relays: Vec<Child>,
}
fn at(i: usize) -> String {
    format!("127.{}.0.1", 10 + i)
}
fn word(file: PathBuf, n: usize) -> String {
    std::fs::read_to_string(file).unwrap().split_whitespace().nth(n).unwrap().into()
}
impl Net {
    fn start(dir: &Path) -> Self {
        use std::os::unix::fs::DirBuilderExt;
        let mut v3 = vec![];
        let mut known = vec![];
        for i in 0..RELAYS {
            let d = dir.join(i.to_string());
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d.join("keys")).unwrap();
            if i < AUTHORITIES {
                let mut c = Command::new("tor-gencert")
                    .args(["--create-identity-key", "-m", "12", "--passphrase-fd", "0"])
                    .args(["-a", &format!("{}:7000", at(i)), "-i", "authority_identity_key"])
                    .args(["-s", "authority_signing_key", "-c", "authority_certificate"])
                    .current_dir(d.join("keys"))
                    .stdin(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                c.stdin.take().unwrap().write_all(b"x\n").unwrap();
                assert!(c.wait().unwrap().success());
                let cert = std::fs::read_to_string(d.join("keys/authority_certificate")).unwrap();
                let id = cert.lines().find_map(|l| l.strip_prefix("fingerprint ")).unwrap();
                v3.push(id.to_string());
            }
            let ok = Command::new("tor")
                .args(["--list-fingerprint", "--ignore-missing-torrc", "-f", "/nonexistent"])
                .args(["--ORPort", "1", "--Nickname", &format!("n{i}"), "--DataDirectory"])
                .arg(&d)
                .args(["--DirAuthority", &format!("x {}:1 {}", at(i), "F".repeat(40))])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(ok.success());
            if i < AUTHORITIES {
                let id = word(d.join("fingerprint"), 1);
                let (a, v) = (at(i), &v3[i]);
                known.push(format!("DirAuthority n{i} orport=5000 no-v2 v3ident={v} {a}:7000 {id}\n"));
            }
        }
        let relays = (0..RELAYS).map(|i| {
            let (d, a) = (dir.join(i.to_string()), at(i));
            let dd = d.display();
            let mut c = format!(
                "TestingTorNetwork 1\nDataDirectory {dd}\nNickname n{i}\nAddress {a}\n\
                 ORPort {a}:5000\nOutboundBindAddress {a}\nSocksPort 0\nAssumeReachable 1\n\
                 ExitRelay 1\nExitPolicy accept *:*\nExitPolicyRejectPrivate 0\n\
                 ServerDNSResolvConfFile /dev/null\nServerDNSAllowBrokenConfig 1\n\
                 ServerDNSDetectHijacking 0\nServerDNSTestAddresses\nLog notice file {dd}/log\n\
                 ContactInfo t@t.invalid\nShutdownWaitLength 0\nMaxMemInQueues 64 MB\nNumCPUs 1\n{}",
                known.concat()
            );
            if i < AUTHORITIES {
                c += &format!(
                    "AuthoritativeDirectory 1\nV3AuthoritativeDirectory 1\nDirPort {a}:7000\n\
                     V3AuthVotingInterval 20\nV3AuthVoteDelay 4\nV3AuthDistDelay 4\n\
                     TestingV3AuthInitialVotingInterval 20\nTestingV3AuthInitialVoteDelay 4\n\
                     TestingV3AuthInitialDistDelay 4\nTestingDirAuthVoteExit *\n\
                     TestingDirAuthVoteHSDir *\nTestingDirAuthVoteGuard *\n\
                     TestingMinExitFlagThreshold 0\nMinUptimeHidServDirectoryV2 0\n"
                );
            }
            std::fs::write(d.join("torrc"), c).unwrap();
            Command::new("tor").arg("-f").arg(d.join("torrc")).stdout(Stdio::null()).spawn().unwrap()
        });
        let net = Self { relays: relays.collect(), dir: dir.into() };
        let since = Instant::now();
        loop {
            let last = dir.join(format!("{}/cached-microdesc-consensus", RELAYS - 1));
            let c = std::fs::read_to_string(last).unwrap_or_default();
            if c.lines().filter(|l| l.starts_with("s ") && l.contains(" HSDir ")).count() == RELAYS {
                println!("own Tor network ready after {} s", since.elapsed().as_secs());
                return net;
            }
            assert!(since.elapsed() < Duration::from_secs(150), "no consensus");
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    /// Arti, told to know this network and no other.
    fn tor(&self, dir: &Path) -> Tor {
        let id = |i: usize, f: &str| word(self.dir.join(format!("{i}/{f}")), 1);
        let relays: Vec<_> = (0..RELAYS)
            .map(|i| serde_json::json!({
                "rsa_identity": id(i, "fingerprint"), "ed_identity": id(i, "fingerprint-ed25519"),
                "orports": [format!("{}:5000", at(i))],
            }))
            .collect();
        let v3: Vec<_> = (0..AUTHORITIES)
            .map(|i| {
                let c = self.dir.join(format!("{i}/keys/authority_certificate"));
                let c = std::fs::read_to_string(c).unwrap();
                c.lines().find_map(|l| l.strip_prefix("fingerprint ")).unwrap().to_string()
            })
            .collect();
        let c = serde_json::json!({
            "tor_network": { "fallback_caches": relays, "authorities": { "v3idents": v3 } },
            "storage": { "state_dir": dir.join("state"), "cache_dir": dir.join("cache"),
                         "permissions": { "dangerously_trust_everyone": true } },
        });
        let c: arti_client::config::TorClientConfigBuilder = serde_json::from_value(c).unwrap();
        Tor::with_config(c.build().unwrap())
    }
}
impl Drop for Net {
    fn drop(&mut self) {
        for r in &mut self.relays {
            let _ = r.kill();
            let _ = r.wait();
        }
    }
}

type Log = Arc<Mutex<Vec<(String, String)>>>;
fn node(log: Log) -> axum::Router {
    async fn note(Keep(log): Keep<Log>, who: ConnectInfo<SocketAddr>, req: Request) -> String {
        let path = req.uri().path().to_string();
        let body = axum::body::to_bytes(req.into_body(), 1 << 20).await.unwrap();
        let what = format!("{path} {}", String::from_utf8_lossy(&body));
        log.lock().unwrap().push((who.0.ip().to_string(), what));
        "x".repeat(200_000)
    }
    axum::Router::new().fallback(note).with_state(log)
}

#[test]
fn real_tor_on_a_network_of_our_own() {
    if outside() {
        return;
    }
    guard();
    let dir = tempfile::tempdir().unwrap();
    let mut net = Net::start(dir.path());
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    no_udp();
    rt.block_on(run(&mut net, dir.path()));
}

async fn run(net: &mut Net, dir: &Path) {
    let since = Instant::now();
    let say = |s: &str| println!("{:>4} s  {s}", since.elapsed().as_secs());

    // A node that also listens in the open: the bait for a fallback.
    let bait = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let open_node: Target = bait.local_addr().unwrap().to_string().parse().unwrap();
    let bitten = Arc::new(AtomicUsize::new(0));
    let b = bitten.clone();
    tokio::spawn(async move {
        while bait.accept().await.is_ok() {
            b.fetch_add(1, Ordering::SeqCst);
        }
    });

    let log = Log::default();
    let (onion, door) = net.tor(&dir.join("node")).host(80).await.unwrap();
    assert_eq!(onion.route(), Route::Tor);
    let reachable = door.reachable();
    tokio::spawn(serve(door, node(log.clone()), HostLimits::default()));
    tokio::time::timeout(Duration::from_secs(120), reachable).await.unwrap();
    say("onion service published");

    let tor = Arc::new(net.tor(&dir.join("wallet")));
    let limits = Limits { tries: 2, dial: Duration::from_secs(60), ..Limits::default() };
    let w = Privnet::open(
        Some(dir.join("route.json")),
        vec![open_node, onion.clone()],
        vec![Arc::new(Direct::default()), tor],
        limits,
    )
    .unwrap();
    w.switch(Route::Tor, Consent::No).await.unwrap();
    assert!(w.general().unwrap().get("/v1/early").await.is_err());
    let mut states = w.watch();
    let seen = tokio::spawn(async move {
        let mut all = vec![];
        while states.changed().await.is_ok() {
            let s = states.borrow_and_update().clone();
            all.push(s.clone());
            if s == State::Ready {
                break;
            }
        }
        all
    });
    w.start().await.unwrap();
    say("wallet connected to Tor");
    let seen = seen.await.unwrap();
    assert!(seen.iter().any(|s| matches!(s, State::Connecting { .. })), "{seen:?}");

    let r = w.general().unwrap().get("/v1/status").await.unwrap();
    assert_eq!((r.status, r.body.len()), (200, 200_000));
    say("first answer through six relays");
    let (alice, bob) = (w.account("alice").unwrap(), w.account("bob").unwrap());
    for _ in 0..2 {
        alice.get("/v1/alice").await.unwrap();
        bob.get("/v1/bob").await.unwrap();
    }
    for n in 0..3u8 {
        assert!(matches!(w.pay(&[n; 6000]).await, Outcome::Answered(r) if r.status == 200));
        say("a payment, on a circuit of its own");
    }
    let mut by: HashMap<String, Vec<String>> = HashMap::new();
    for (circuit, what) in log.lock().unwrap().clone() {
        assert!(!circuit.contains("127."), "the node saw an address");
        by.entry(circuit).or_default().push(what);
    }
    // general, alice twice, bob twice, three payments.
    let mut sizes: Vec<_> = by.values().map(Vec::len).collect();
    sizes.sort();
    assert_eq!(sizes, [1, 1, 1, 1, 2, 2], "{:?}", by.keys());
    for w in by.values() {
        assert!(w.iter().all(|x| x == &w[0]), "two people on one circuit");
    }

    // Tor goes away in the middle: no request finds another way out.
    for r in &mut net.relays {
        r.kill().unwrap();
        r.wait().unwrap();
    }
    let n = log.lock().unwrap().len();
    let paid = tokio::time::timeout(Duration::from_secs(200), w.pay(b"after")).await.unwrap();
    assert!(!matches!(paid, Outcome::Answered(_)), "{paid:?}");
    say(&format!("without Tor: {paid:?}"));
    assert_eq!((log.lock().unwrap().len(), bitten.load(Ordering::SeqCst)), (n, 0));
    assert_eq!(w.route(), Route::Tor);

    // The bait does work, so its silence above means something.
    w.switch(Route::Normal, Consent::NewPayments).await.unwrap();
    w.start().await.unwrap();
    let ask = w.general().unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(2), ask.get("/v1/status")).await;
    assert_eq!(bitten.load(Ordering::SeqCst), 1);
}
