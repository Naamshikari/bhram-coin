//! The app with "Tor" chosen, against a real network of nodes and a real
//! Tor network of our own. Start it with `tests/tor.sh`.
use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

const PW: &str = "tulip arcade 58 mill";
const API: u16 = 28_745;

/// Ends when its input closes, or, having none, when it is asked to.
struct Runs(Child);
impl Drop for Runs {
    fn drop(&mut self) {
        // It takes its relays with it, which it would not when killed.
        if self.0.stdin.take().is_some() {
            let _ = self.0.wait();
            return;
        }
        let _ = rustix::process::kill_process(rustix::process::Pid::from_child(&self.0), rustix::process::Signal::TERM);
        let _ = self.0.wait();
    }
}
#[track_caller]
fn until(c: &mut Core, what: &str, ok: impl Fn(&View) -> bool) -> View {
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        c.tick();
        let v = c.view();
        if ok(&v) { return v; }
        assert!(Instant::now() < end, "{what} did not happen: {:#?}", v);
        std::thread::sleep(Duration::from_millis(300));
    }
}
fn state_of(v: &View, id: &str) -> Option<PaymentState> { v.payments.iter().find(|p| p.id == id).map(|p| p.state) }

#[test]
#[ignore = "needs a Tor network of our own; run tests/tor.sh"]
fn a_wallet_lives_behind_tor() {
    let var = |n| PathBuf::from(std::env::var_os(n).unwrap_or_else(|| panic!("run tests/tor.sh: {n} is missing")));
    var("BHRAM_OWN_NETWORK");
    let program = var("BHRAM_PROGRAM");
    let d = tempfile::tempdir().unwrap();
    let mut tor = Runs(Command::new(var("BHRAM_OWN_TOR")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap());
    let mut known = String::new();
    BufReader::new(tor.0.stdout.take().unwrap()).read_line(&mut known).unwrap();
    std::fs::write(d.path().join("network.json"), known).unwrap();
    std::env::set_var("BHRAM_TEST_TOR_NETWORK", d.path().join("network.json"));

    // Four nodes; the first is open for visitors who come by Tor.
    let net = |more: &[&str]| Command::new(&program).args(["devnet", "--nodes", "4", "--epoch", "600", "--port", &API.to_string(), "--dir"])
        .arg(d.path()).args(more).stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
    assert!(net(&["--prepare"]).wait().unwrap().success());
    let one = d.path().join("devnet/node-1");
    let conf = std::fs::read_to_string(one.join("config.toml")).unwrap();
    assert!(conf.contains("visitors = []"));
    std::fs::write(one.join("config.toml"), conf.replace("visitors = []", "visitors = [\"tor\"]")).unwrap();
    let _net = Runs(net(&[]));
    let end = Instant::now() + Duration::from_secs(120);
    let onion = loop {
        if let Ok(a) = std::fs::read_to_string(one.join("route/tor-address")) { break a; }
        assert!(Instant::now() < end, "no onion address");
        std::thread::sleep(Duration::from_millis(300));
    };

    // The person chooses Tor before anything else was sent.
    let mut c = Core::new(&d.path().join("app"), Some(program.clone()), Some(one.join("genesis.bhram")), UpdateView::default(), Box::new(|_| {}), Live::new(Box::new(|_| {}))).unwrap();
    assert!(c.view().ready.nym);
    // The switch for visitors, with the own node running.
    assert!(c.view().node.visitors.is_empty());
    c.save(c.settings.with(crate::settings::Change { visitors: Some(vec![Route::Tor]), ..Default::default() }).unwrap()).unwrap();
    let v = until(&mut c, "an onion address of its own", |v| !v.node.hidden_addresses.is_empty());
    assert!(v.node.hidden_addresses[0].0 == "tor" && v.node.hidden_addresses[0].1.contains(".onion") && v.node.hidden_addresses[0].1 != onion);
    c.save(c.settings.with(crate::settings::Change { route: Some(Route::Tor), remote: Some(onion), ..Default::default() }).unwrap()).unwrap();
    let (words, ask) = c.desk.words().unwrap();
    c.desk.check_words(&ask.map(|i| words[i].clone())).unwrap();
    c.desk.create(PW).unwrap();
    let v = until(&mut c, "a balance through Tor", |v| v.node.phase == Phase::Synced && v.balance.is_some());
    assert!(v.node.remote && v.node.address.is_none() && v.node.hidden_addresses.is_empty());
    // Only the program for Tor runs, and no socket of it could reach a
    // peer: it has none for UDP, which the network of nodes uses.
    let id = c.runner.as_ref().unwrap().id().unwrap();
    let exe = std::fs::read_link(format!("/proc/{id}/exe")).unwrap();
    assert!(exe.ends_with("bhram-route"), "{exe:?}");
    let udp = std::fs::read_to_string("/proc/net/udp").unwrap() + &std::fs::read_to_string("/proc/net/udp6").unwrap_or_default();
    assert!(udp.lines().count() > 1, "the nodes have some");
    for f in std::fs::read_dir(format!("/proc/{id}/fd")).unwrap().flatten() {
        let to = std::fs::read_link(f.path()).unwrap_or_default().display().to_string();
        if let Some(n) = to.strip_prefix("socket:[").and_then(|t| t.strip_suffix(']')) {
            assert!(!udp.split_whitespace().any(|w| w == n), "a UDP socket");
        }
    }
    c.desk.faucet(link::FAUCET).unwrap();
    until(&mut c, "test coins through Tor", |v| v.balance.as_ref().is_some_and(|b| b.spendable.0 == link::FAUCET));
    let me = c.desk_address().unwrap();
    let pay = |c: &mut Core, n: &str| {
        let p = c.prepare(&Act::Send { to: me.clone(), amount: n.into() }).unwrap();
        c.desk.confirm(&p.draft).unwrap()
    };
    let p = pay(&mut c, "3");
    until(&mut c, "a payment through Tor", |v| state_of(v, &p.id) == Some(PaymentState::Final));

    // Tor stops: the app says so, and the payment waits.
    drop(tor);
    let q = pay(&mut c, "4");
    let v = until(&mut c, "noticing", |v| v.node.phase != Phase::Synced);
    assert!(v.node.message.as_ref().is_some_and(|m| m.contains("Tor") && m.contains("Nothing is sent another way")));
    assert_eq!(state_of(&v, &q.id), Some(PaymentState::Pending));

    // Back to the normal connection. A node of its own again, and the
    // payment that was meant for Tor still waits.
    let peers: Vec<String> = conf.split('"').filter(|t| t.contains("@127.0.0.1:")).map(String::from).collect();
    let go = |c: &mut Core, open| c.save(c.settings.with(crate::settings::Change { route: Some(Route::Direct), peers: Some(peers.clone()), open_waiting: Some(open), ..Default::default() }).unwrap()).unwrap();
    go(&mut c, false);
    until(&mut c, "the own node", |v| v.node.phase == Phase::Synced && !v.node.remote && v.node.peers > 0);
    let r = Instant::now();
    while r.elapsed() < Duration::from_secs(40) {
        c.tick();
        assert_eq!(state_of(&c.view(), &q.id), Some(PaymentState::Pending));
        std::thread::sleep(Duration::from_millis(500));
    }
    // With a yes to exactly that it goes.
    go(&mut c, true);
    until(&mut c, "the waiting payment", |v| state_of(v, &q.id) == Some(PaymentState::Final));
    c.close();
}
