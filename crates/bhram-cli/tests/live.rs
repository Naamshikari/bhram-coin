//! Full payments between two wallets over a network of real node processes.
//! BHRAM_BIN=path/to/bhram cargo test -p bhram-cli --test live -- --ignored --test-threads 1
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PORT: u16 = 18_645;
struct Net(Child);
/// The tests use the same ports.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
impl Drop for Net {
    fn drop(&mut self) {
        // Ask first, so that its own children stop too.
        let _ = Command::new("kill").arg("-INT").arg(self.0.id().to_string()).status();
        for _ in 0..150 {
            if matches!(self.0.try_wait(), Ok(Some(_))) { return; }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Four validators as four programs. The genesis hash comes from the
/// running network: these tests trust it.
fn network(dir: &Path, clock: Option<&Clock>) -> (Net, String) {
    let bin = std::env::var("BHRAM_BIN").expect("BHRAM_BIN");
    let mut c = Command::new(bin);
    c.arg("--dir").arg(dir).args(["devnet", "--nodes", "4", "--epoch", "60", "--port", &PORT.to_string()]).stdin(Stdio::null()).stdout(Stdio::null());
    if let Some(k) = clock { k.on(&mut c); }
    let mut net = Net(c.spawn().unwrap());
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        assert!(net.0.try_wait().unwrap().is_none(), "the network stopped");
        assert!(Instant::now() < end, "the network did not start");
        if let Some(v) = status() { let g = v["genesis"].as_str().unwrap().to_string(); return (net, g); }
        std::thread::sleep(Duration::from_millis(500));
    }
}
fn status() -> Option<Value> {
    let o = Command::new("curl").args(["-s", "--noproxy", "*", "-m", "5", &format!("http://127.0.0.1:{PORT}/v1/status")]).output().unwrap();
    serde_json::from_slice(&o.stdout).ok()
}

/// One wall clock for nodes and wallets that can be moved ahead (clock.c).
struct Clock { lib: PathBuf, file: PathBuf }
impl Clock {
    fn new(dir: &Path) -> Self {
        let (lib, file) = (dir.join("clock.so"), dir.join("clock"));
        let ok = Command::new("cc").args(["-O2", "-shared", "-fPIC", "-o"]).arg(&lib).arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/clock.c")).status().unwrap();
        assert!(ok.success());
        std::fs::write(&file, 0i64.to_ne_bytes()).unwrap();
        Self { lib, file }
    }
    fn on(&self, c: &mut Command) { c.env("LD_PRELOAD", &self.lib).env("BHRAM_CLOCK", &self.file); }
    /// Moves everybody's clock, then waits for a block with the new time.
    fn pass(&self, ms: u64) {
        let old = i64::from_ne_bytes(std::fs::read(&self.file).unwrap().try_into().unwrap());
        let goal = status().unwrap()["block_time_ms"].as_u64().unwrap() + ms;
        // In place: the programs have this file mapped.
        let mut f = std::fs::OpenOptions::new().write(true).open(&self.file).unwrap();
        f.write_all(&(old + ms as i64).to_ne_bytes()).unwrap();
        let end = Instant::now() + Duration::from_secs(240);
        while status().is_none_or(|v| v["block_time_ms"].as_u64().unwrap() < goal) {
            assert!(Instant::now() < end, "no block after the clock moved: {:?}", status());
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

struct Person<'a> { dir: &'a Path, name: &'static str, genesis: String, clock: Option<&'a Clock> }
impl Person<'_> {
    fn raw(&self, node: u16, args: &[&str]) -> (Option<i32>, Value) { self.call(node, args, "") }
    fn say(&self, args: &[&str], stdin: &str) -> (Option<i32>, Value) { self.call(PORT, args, stdin) }
    fn command(&self, node: u16, args: &[&str]) -> Command {
        let pw = self.dir.join("pw");
        // Once: another command may be reading it.
        if !pw.exists() { std::fs::write(&pw, "test password\n").unwrap(); }
        let mut c = Command::new(env!("CARGO_BIN_EXE_bhram-wallet"));
        c.arg("--dir").arg(self.dir.join(self.name))
            .args(["--node", &format!("http://127.0.0.1:{node}"), "--genesis", &self.genesis, "--json", "--password-file"]).arg(&pw)
            .args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c.env("BHRAM_COUNTER_FILE", self.dir.join(format!("{}.counter", self.name)));
        if let Some(k) = self.clock { k.on(&mut c); }
        c
    }
    fn call(&self, node: u16, args: &[&str], stdin: &str) -> (Option<i32>, Value) {
        let mut c = self.command(node, args).spawn().unwrap();
        // It may end without reading.
        let _ = c.stdin.take().unwrap().write_all(stdin.as_bytes());
        let o = c.wait_with_output().unwrap();
        if !o.stderr.is_empty() { eprintln!("{} {args:?}: {}", self.name, String::from_utf8_lossy(&o.stderr)); }
        let text = if o.stdout.is_empty() { &o.stderr } else { &o.stdout };
        (o.status.code(), serde_json::from_slice(text).unwrap_or_else(|_| panic!("{args:?}: {}", String::from_utf8_lossy(text))))
    }
    fn run(&self, args: &[&str]) -> Value {
        let (c, v) = self.raw(PORT, args);
        assert_eq!(c, Some(0), "{} {args:?}: {v}", self.name);
        v
    }
    /// Makes a payment and waits for its block.
    fn pay(&self, args: &[&str]) -> Value {
        let v = self.run(&[args, &["--yes", "--wait", "90"]].concat());
        assert_eq!(v["state"], "final", "{args:?}: {v}");
        v
    }
    fn has(&self, what: &str) -> u64 { self.run(&["balance"])[what].as_str().unwrap().parse().unwrap() }
}

#[test]
#[ignore = "needs BHRAM_BIN, several processes and about five minutes"]
fn two_people_on_a_real_network() {
    let _one = ONE.lock();
    let d = tempfile::tempdir().unwrap();
    let (_net, genesis) = network(d.path(), None);
    let (a, b) = (Person { dir: d.path(), name: "a", genesis: genesis.clone(), clock: None }, Person { dir: d.path(), name: "b", genesis, clock: None });
    a.run(&["create"]);
    let to = b.run(&["create"])["address"].as_str().unwrap().to_string();

    a.pay(&["faucet", "100"]);
    assert_eq!(a.has("available"), 100_000_000);
    let p = a.pay(&["send", &to, "12.5"]);
    let fee: u64 = p["fee"].as_str().unwrap().parse().unwrap();
    // B looks through another node.
    let (c, _) = b.raw(PORT + 2, &["sync"]);
    assert_eq!(c, Some(0));
    assert_eq!((b.has("available"), a.has("available")), (12_500_000, 87_500_000 - fee));
    let h = a.run(&["history"]);
    assert_eq!((h.as_array().unwrap().len(), &h[0]["with"][0]), (2, &Value::from(to.clone())));

    // The node is gone at the worst moment: pending, then the same bytes.
    let (c, x) = a.raw(9, &["send", &to, "1", "--yes"]);
    assert_eq!((c, x["state"].as_str()), (Some(0), Some("pending")), "{x}");
    let (c, y) = a.raw(9, &["payments"]);
    assert_eq!((c, &y[0]["raw"]), (Some(0), &x["raw"]));
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        a.run(&["sync"]);
        let p = a.run(&["payments"]);
        if p[0]["state"] == "final" { assert_eq!((&p[0]["id"], &p[0]["raw"]), (&x["id"], &x["raw"])); break; }
        assert!(Instant::now() < end, "{p}");
        std::thread::sleep(Duration::from_secs(1));
    }
    b.run(&["sync"]);
    assert_eq!(b.has("available"), 13_500_000, "paid once");

    // A lock with a secret, a stake, and an allowance.
    let hash = Command::new(env!("CARGO_BIN_EXE_bhram-wallet")).args(["secret-hash", "746561"]).output().unwrap();
    a.pay(&["lock", "hash", &to, "3", String::from_utf8(hash.stdout).unwrap().trim(), "--refund-seconds", "3600"]);
    b.run(&["sync"]);
    let l = b.run(&["locks"]);
    b.pay(&["release", l[0]["id"].as_str().unwrap(), "claim", "746561"]);
    assert_eq!(b.has("available"), 16_500_000 - fee);
    a.pay(&["stake", "20"]);
    assert_eq!(a.has("staked"), 20_000_000);
    let s = a.run(&["positions"]);
    let stake = s[0]["id"].as_str().unwrap();
    // From the owner's one yes to a reward, without its key again.
    assert!(s[0]["duty"]["key"].is_null());
    a.pay(&["duty", stake]);
    let before = a.has("available");
    let mine = a.run(&["positions"]);
    assert_eq!(mine[0]["duty"]["key"], mine[0]["duty"]["node_key"]);
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        a.run(&["sync"]);
        if a.has("available") > before { break; }
        assert!(Instant::now() < end, "no reward for the duty");
        std::thread::sleep(Duration::from_secs(5));
    }
    a.pay(&["unstake", stake]);
    assert_eq!(a.has("unbonding"), 20_000_000);

    // Every node tells B the same.
    for i in 0..4 {
        let (c, _) = b.raw(PORT + i, &["sync", "--all"]);
        assert_eq!((c, b.has("available")), (Some(0), 16_500_000 - fee), "node {i}");
    }

    // Private: in, across without anyone seeing the amount, and out.
    let private = d.path().join("b-private");
    std::fs::write(&private, b.run(&["private", "address"]).as_str().unwrap()).unwrap();
    let p = a.pay(&["private", "in", "10"]);
    let pool_fee: u64 = p["fee"].as_str().unwrap().parse().unwrap();
    assert_eq!(a.has("private"), 10_000_000);
    a.pay(&["private", "send", &format!("@{}", private.display()), "4"]);
    assert_eq!(a.has("private"), 6_000_000 - pool_fee);
    let (c, r) = b.raw(PORT + 3, &["sync"]);
    assert_eq!((c, &r["private_error"]), (Some(0), &Value::Null));
    assert_eq!(b.has("private"), 4_000_000);
    b.pay(&["private", "out", "1"]);
    assert_eq!((b.has("private"), b.has("available")), (3_000_000 - pool_fee, 17_500_000 - fee));

    // B's 24 words alone, on a new device, find public and private money.
    let words = b.run(&["words"]).as_str().unwrap().to_string();
    let c = Person { dir: d.path(), name: "b-again", genesis: b.genesis.clone(), clock: None };
    assert_eq!(c.say(&["restore"], &words).1["address"], to.as_str());
    c.run(&["sync"]);
    assert_eq!((c.has("private"), c.has("available")), (b.has("private"), b.has("available")));

    // A takes B over with B's words; B is warned and stops it.
    let (code, x) = a.say(&["recover", "--yes", "--wait", "90"], &words);
    assert_eq!((code, &x["state"]), (Some(0), &Value::from("final")), "{x}");
    assert_eq!(a.run(&["recoveries"])["others"][0]["state"], "waiting");
    let r = b.run(&["sync"]);
    assert_eq!((&r["taken_over"]["state"], &r["recovery_error"]), (&Value::from("waiting"), &Value::Null));
    b.pay(&["cancel-recovery"]);
    assert_eq!(b.run(&["sync"])["taken_over"], Value::Null);
    assert_eq!(a.run(&["recoveries"])["others"][0]["state"], "none");
}

const HOUR: u64 = 3_600_000;

#[test]
#[ignore = "needs BHRAM_BIN, cc and several processes; a few minutes"]
fn an_offline_note_on_a_real_network() {
    let _one = ONE.lock();
    let d = tempfile::tempdir().unwrap();
    let k = Clock::new(d.path());
    let (_net, genesis) = network(d.path(), Some(&k));
    let (a, b) = (Person { dir: d.path(), name: "a", genesis: genesis.clone(), clock: Some(&k) }, Person { dir: d.path(), name: "b", genesis, clock: Some(&k) });
    a.run(&["create"]);
    b.run(&["create"]);
    a.pay(&["faucet", "100"]);
    b.pay(&["faucet", "1"]);

    // The bond is five times the note without a security chip. A new
    // offline account waits seven days before its first note.
    a.pay(&["offline", "deposit", "60"]);
    a.pay(&["offline", "register"]);
    // Nothing is signed before: it would wait and then happen by itself.
    let (c, early) = a.raw(PORT, &["offline", "make", "10", "--yes"]);
    assert!(c != Some(0) && early["error"].to_string().contains("seven days"), "{early}");
    assert!(a.run(&["payments"]).as_array().unwrap().iter().all(|p| p["state"] == "final"));
    // In two steps: a wallet follows the validators at least once a week.
    for _ in 0..2 { k.pass(84 * HOUR + 60_000); a.run(&["sync"]); }
    a.pay(&["offline", "make", "10"]);
    let n = a.run(&["offline", "notes"])["notes"][0].clone();
    assert_eq!((n["role"].as_str(), n["state"].as_str()), (Some("ready"), Some("draft")), "{n}");
    b.run(&["offline", "notes"]);
    assert_eq!(b.run(&["sync"])["offline_error"], Value::Null);

    // Hand to hand, with no node in reach of either.
    let mut take = b.command(9, &["offline", "take", "10", "--yes"]).spawn().unwrap();
    let mut give = a.command(9, &["offline", "give", "--yes"]).spawn().unwrap();
    let (mut from_b, mut to_a) = (take.stdout.take().unwrap(), give.stdin.take().unwrap());
    let (mut from_a, mut to_b) = (give.stdout.take().unwrap(), take.stdin.take().unwrap());
    let one = std::thread::spawn(move || { let _ = std::io::copy(&mut from_b, &mut to_a); });
    let two = std::thread::spawn(move || { let _ = std::io::copy(&mut from_a, &mut to_b); });
    let (give, take) = (give.wait_with_output().unwrap(), take.wait_with_output().unwrap());
    one.join().unwrap();
    two.join().unwrap();
    let said = |o: &std::process::Output| String::from_utf8_lossy(&o.stderr).to_string();
    eprintln!("giver: {}\nreceiver: {}", said(&give), said(&take));
    assert!(give.status.success() && take.status.success());
    let digits = |t: String| t.split("must show ").nth(1).unwrap()[..6].to_string();
    assert_eq!(digits(said(&give)), digits(said(&take)));
    for (w, role) in [(&a, "given"), (&b, "received")] {
        let n = w.run(&["offline", "notes"])["notes"][0].clone();
        assert_eq!((n["role"].as_str(), n["state"].as_str()), (Some(role), Some("bonded")), "{n}");
    }
    let (c, _) = a.raw(9, &["offline", "give", "--yes"]);
    assert_ne!(c, Some(0), "nothing left to give");

    // B is online again and shows it to the chain; six hours later it is paid.
    let before = b.has("available");
    let id = n["id"].as_str().unwrap();
    let p = b.pay(&["offline", "claim", id]);
    let fee: u64 = p["fee"].as_str().unwrap().parse().unwrap();
    assert_eq!(b.run(&["offline", "notes"])["notes"][0]["state"], "settling");
    k.pass(6 * HOUR + 120_000);
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        for w in [&a, &b] { assert_eq!(w.run(&["sync"])["offline_error"], Value::Null); }
        let s = [&a, &b].map(|w| w.run(&["offline", "notes"])["notes"][0]["state"].clone());
        if s.iter().all(|s| s == "final") { break; }
        assert!(Instant::now() < end, "{s:?}");
        std::thread::sleep(Duration::from_secs(2));
    }
    assert_eq!(b.has("available"), before + 10_000_000 - fee, "paid once");
    let h = b.run(&["history"]);
    assert_eq!((h[0]["kind"].as_str(), h[0]["received"].as_str()), (Some("offline_paid"), Some("10000000")), "{h}");
}

/// The keepers are asked over a radio that is only this function.
#[test]
#[ignore = "needs BHRAM_BIN with islands and several processes; some minutes"]
fn an_island_payment_on_a_real_network() {
    let _one = ONE.lock();
    let d = tempfile::tempdir().unwrap();
    let (_net, genesis) = network(d.path(), None);
    let person = |name| Person { dir: d.path(), name, genesis: genesis.clone(), clock: None };
    let keepers = ["k0", "k1", "k2", "k3", "k4", "k5", "k6"].map(person);
    let (a, b) = (person("a"), person("b"));
    let mut open = vec!["island".to_string(), "open".into()];
    for k in &keepers {
        k.run(&["create"]);
        for _ in 0..2 { k.pay(&["faucet", "100"]); }
        open.push(k.run(&["island", "keeper-key"]).as_str().unwrap().into());
    }
    open.extend(["--bond", "100", "--cap", "300", "--fee-ppm", "1000"].map(String::from));
    keepers[0].pay(&open.iter().map(String::as_str).collect::<Vec<_>>());
    let island = keepers[0].run(&["island", "list"])[0].as_str().unwrap().to_string();
    for (n, k) in keepers.iter().enumerate() { k.pay(&["island", "join", &island, &n.to_string()]); }
    a.run(&["create"]);
    b.run(&["create"]);
    a.pay(&["faucet", "100"]);
    a.pay(&["island", "lock", &island, "10", "--minutes", "600"]);
    let n = a.run(&["island", "notes"])[0].clone();
    assert_eq!((n["state"].as_str(), n["value"].as_str()), (Some("ready"), Some("10000000")), "{n}");
    b.run(&["island", "approve", &island]);
    for p in keepers.iter().chain([&b]) { assert_eq!(p.run(&["sync"])["island_error"], Value::Null); }

    // No node in reach of anybody.
    let off = |p: &Person, args: &[&str], stdin: &str| {
        let (c, v) = p.call(9, args, stdin);
        assert_eq!(c, Some(0), "{} {args:?}: {v}", p.name);
        v
    };
    let line = |v: &Value| format!("{}\n", v["send"].as_str().unwrap());
    let sold = off(&b, &["island", "sell", "10"], "");
    let sale = sold["sale"]["id"].as_str().unwrap().to_string();
    let paid = off(&a, &["island", "pay", "-", "--yes"], &line(&sold));
    assert_eq!(off(&b, &["island", "receive", "-"], &line(&paid))["step"]["state"], "waiting");
    let mut last = Value::Null;
    for k in &keepers[..5] {
        let round = off(&b, &["island", "round", &sale], "");
        let unknown = off(k, &["island", "receive", "-"], &line(&round));
        let full = off(&b, &["island", "receive", "-"], &line(&unknown));
        let vote = off(k, &["island", "receive", "-"], &line(&full));
        assert_eq!(vote["step"]["step"], "voted", "{vote}");
        last = off(&b, &["island", "receive", "-"], &line(&vote))["step"].clone();
    }
    assert_eq!((last["state"].as_str(), last["votes"].as_u64()), (Some("island_final"), Some(5)), "{last}");

    // B never had any money: the note pays the fee.
    let p = b.pay(&["island", "claim", &sale]);
    let fee: u64 = p["fee"].as_str().unwrap().parse().unwrap();
    assert_eq!(b.has("available"), 10_000_000 - fee);
    assert_eq!(b.run(&["island", "sales"])[0]["state"], "paid");
    assert_eq!(keepers[0].run(&["island", "keeper"])["office"]["earned"], "2000");
}
