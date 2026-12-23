//! `bhram-route` on a real Tor network of our own, as it is used: one
//! beside a node, open for visitors, and one beside a wallet.
//!
//! The guard: all of it runs in a network of its own whose only interface
//! is loopback, so nothing outside can be reached, and the kernel ends a
//! process that makes a UDP socket, which any name lookup or clock
//! request would need.
//!
//! Needs Linux, `tor`, `tor-gencert`, `python3` and `unshare`. Takes
//! about three minutes.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

mod own_network;
#[path = "own_network/tor.rs"]
mod tor_network;

use axum::extract::{Request, State as Keep};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tor_network::Net;

type Log = Arc<Mutex<Vec<(String, String)>>>;
/// The public side of a node.
fn node(log: Log) -> axum::Router {
    async fn note(Keep(log): Keep<Log>, req: Request) -> String {
        let circuit = req.headers()["x-bhram-circuit"].to_str().unwrap().to_string();
        let path = req.uri().path().to_string();
        let body = axum::body::to_bytes(req.into_body(), 1 << 20).await.unwrap();
        log.lock().unwrap().push((circuit, format!("{path} {}", String::from_utf8_lossy(&body))));
        "x".repeat(200_000)
    }
    axum::Router::new().fallback(note).with_state(log)
}

struct Route(Child);
impl Route {
    fn start(dir: &Path, config: &Value) -> (Self, BufReader<std::process::ChildStdout>) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("config.json"), config.to_string()).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_bhram-route"))
            .args(["run", "--dir"]).arg(dir).arg("--stop-with-stdin")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(c.stdout.take().unwrap());
        (Self(c), out)
    }
    /// It ends by itself when its input closes.
    fn end(mut self) {
        drop(self.0.stdin.take());
        let since = Instant::now();
        while self.0.try_wait().unwrap().is_none() {
            assert!(since.elapsed() < Duration::from_secs(10), "it did not stop");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(self.0.wait().unwrap().success());
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn ask(at: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut s = TcpStream::connect(at).unwrap();
    let (method, body) = (if body.is_some() { "POST" } else { "GET" }, body.unwrap_or_default());
    write!(s, "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut r = String::new();
    s.read_to_string(&mut r).unwrap();
    (r[9..12].parse().unwrap(), r.split_once("\r\n\r\n").unwrap().1.to_string())
}

#[test]
fn a_wallet_and_a_node_meet_through_real_tor_only() {
    if own_network::outside() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut net = Net::start(dir.path());
    let known = dir.path().join("network.json");
    std::fs::write(&known, net.known().to_string()).unwrap();
    // Read by the programs this test starts.
    std::env::set_var("BHRAM_TEST_TOR_NETWORK", &known);
    own_network::no_udp();
    let since = Instant::now();
    let say = |s: &str| println!("{:>4} s  {s}", since.elapsed().as_secs());
    let until = |what: &str, ok: &mut dyn FnMut() -> bool| {
        while !ok() {
            assert!(since.elapsed() < Duration::from_secs(240), "{what}");
            std::thread::sleep(Duration::from_secs(1));
        }
        say(what);
    };

    let rt = tokio::runtime::Runtime::new().unwrap();
    let log = Log::default();
    let api = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let to = api.local_addr().unwrap();
    let app = node(log.clone());
    rt.spawn(async move { axum::serve(api, app).await });

    let (beside_node, beside_wallet) = (dir.path().join("a"), dir.path().join("b"));
    let host = json!({ "visitors": { "ways": ["tor"], "to": to } });
    let (door, _) = Route::start(&beside_node, &host);
    let address = || std::fs::read_to_string(beside_node.join("tor-address")).unwrap_or_default();
    until("the node has an onion address", &mut || address().ends_with(".onion"));
    let onion = address();

    let config = json!({ "ask": { "way": "tor", "nodes": [onion], "api": "127.0.0.1:0" } });
    let (wallet, mut said) = Route::start(&beside_wallet, &config);
    let mut line = String::new();
    said.read_line(&mut line).unwrap();
    let at = serde_json::from_str::<Value>(&line).unwrap()["api"].as_str().unwrap().to_string();
    // Asked at once, it says so and sends nothing.
    assert_eq!(ask(&at, "/v1/early", None).0, 503);
    let shown = || serde_json::from_str::<Value>(&ask(&at, "/route", None).1).unwrap();
    assert_eq!((&shown()["way"], &shown()["state"]), (&json!("tor"), &json!("connecting")));
    until("the wallet is connected to Tor", &mut || shown()["state"] == "ready");
    until("first answer through six relays", &mut || {
        let (code, body) = ask(&at, "/v1/status", None);
        if code != 200 { println!("         not yet: {body}"); }
        code == 200 && body.len() == 200_000
    });

    for _ in 0..2 {
        assert_eq!(ask(&at, "/v1/address/alice/notes", None).0, 200);
        assert_eq!(ask(&at, "/v1/address/bob/notes", None).0, 200);
    }
    for n in 0..3u8 {
        let pay = format!("{{\"raw\":\"{}\"}}", format!("{n:02x}").repeat(6000));
        assert_eq!(ask(&at, "/v1/tx", Some(&pay)).0, 200);
        say("a payment, on a circuit of its own");
    }
    let mut by: HashMap<String, Vec<String>> = HashMap::new();
    for (circuit, what) in log.lock().unwrap().clone() {
        assert!(circuit.starts_with("fd00:"), "the node saw {circuit}");
        by.entry(circuit).or_default().push(what);
    }
    // Status, alice twice, bob twice, three payments.
    let mut sizes: Vec<_> = by.values().map(Vec::len).collect();
    sizes.sort();
    assert_eq!(sizes, [1, 1, 1, 1, 2, 2], "{:?}", by.keys());
    for w in by.values() {
        assert!(w.iter().all(|x| x == &w[0]), "two people on one circuit");
    }

    // The node's program starts again: the same address, found again.
    door.end();
    std::fs::remove_file(beside_node.join("tor-address")).unwrap();
    let (door, _) = Route::start(&beside_node, &host);
    until("the node is back", &mut || address().ends_with(".onion"));
    assert_eq!(address(), onion);

    // Tor goes away: a payment finds no other way out.
    for r in &mut net.relays {
        r.kill().unwrap();
        r.wait().unwrap();
    }
    let n = log.lock().unwrap().len();
    let (code, why) = ask(&at, "/v1/tx", Some("{\"raw\":\"ffff\"}"));
    assert!(code == 503 || code == 504, "{code}");
    say(&format!("without Tor: {why}"));
    assert_eq!(log.lock().unwrap().len(), n);
    wallet.end();
    door.end();
}
