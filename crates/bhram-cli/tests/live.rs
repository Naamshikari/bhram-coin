//! Full payments between two wallets over a network of real node processes.
//! BHRAM_BIN=path/to/bhram cargo test -p bhram-cli --test live -- --ignored
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PORT: u16 = 18_645;
struct Net(Child);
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

struct Person<'a> { dir: &'a Path, name: &'static str, genesis: String }
impl Person<'_> {
    fn raw(&self, node: u16, args: &[&str]) -> (Option<i32>, Value) { self.call(node, args, "") }
    fn say(&self, args: &[&str], stdin: &str) -> (Option<i32>, Value) { self.call(PORT, args, stdin) }
    fn call(&self, node: u16, args: &[&str], stdin: &str) -> (Option<i32>, Value) {
        let pw = self.dir.join("pw");
        std::fs::write(&pw, "test password\n").unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_bhram-wallet")).arg("--dir").arg(self.dir.join(self.name))
            .args(["--node", &format!("http://127.0.0.1:{node}"), "--genesis", &self.genesis, "--json", "--password-file"]).arg(&pw)
            .args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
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
    let bin = std::env::var("BHRAM_BIN").expect("BHRAM_BIN");
    let d = tempfile::tempdir().unwrap();
    let mut net = Net(Command::new(bin).arg("--dir").arg(d.path()).args(["devnet", "--nodes", "4", "--epoch", "60", "--port", &PORT.to_string()])
        .stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap());
    // The hash comes from the running network: this test trusts it.
    let end = Instant::now() + Duration::from_secs(120);
    let genesis = loop {
        assert!(net.0.try_wait().unwrap().is_none(), "the network stopped");
        assert!(Instant::now() < end, "the network did not start");
        let o = Command::new("curl").args(["-s", "--noproxy", "*", "-m", "5", &format!("http://127.0.0.1:{PORT}/v1/status")]).output().unwrap();
        if let Ok(v) = serde_json::from_slice::<Value>(&o.stdout) { break v["genesis"].as_str().unwrap().to_string(); }
        std::thread::sleep(Duration::from_millis(500));
    };
    let (a, b) = (Person { dir: d.path(), name: "a", genesis: genesis.clone() }, Person { dir: d.path(), name: "b", genesis });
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
    a.pay(&["unstake", s[0]["id"].as_str().unwrap()]);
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
    let c = Person { dir: d.path(), name: "b-again", genesis: b.genesis.clone() };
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
