//! A node that sends its payments through Tor, to a node that others
//! reach through Tor. Started by `tests/route.sh`.
#![cfg(target_os = "linux")]
mod common;
use bhram_core::Encode;
use bhram_rpc::TxState;
use common::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct OwnTor(Child);
impl Drop for OwnTor {
    fn drop(&mut self) {
        // It takes its relays with it when its input closes.
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}
fn change(n: &Node, route: &str) {
    let conf = n.dir.join("config.toml");
    let text = std::fs::read_to_string(&conf).unwrap();
    let old = text.find("[route]").unwrap();
    let end = text[old + 1..].find("\n[").map_or(text.len(), |e| old + 1 + e);
    std::fs::write(&conf, format!("{}[route]\n{route}\n{}", &text[..old], &text[end..])).unwrap();
}

#[test]
#[ignore = "needs a Tor network of our own; run tests/route.sh"]
fn a_payment_leaves_by_tor_or_not_at_all() {
    assert!(std::env::var_os("BHRAM_OWN_NETWORK").is_some(), "run tests/route.sh");
    let mut tor = OwnTor(
        Command::new(std::env::var_os("BHRAM_OWN_TOR").unwrap())
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap(),
    );
    let mut known = String::new();
    BufReader::new(tor.0.stdout.take().unwrap()).read_line(&mut known).unwrap();

    let mut net = Net::new(4, 600);
    let file = net.root.path().join("tor-network.json");
    std::fs::write(&file, known).unwrap();
    let env = vec![("BHRAM_TEST_TOR_NETWORK".to_string(), path(&file).to_string())];
    // The second node is open for visitors.
    net.nodes[1].env = env.clone();
    change(&net.nodes[1], "visitors = [\"tor\"]");
    net.start_all();
    until("all see three peers", 60, || {
        net.nodes.iter().all(|n| n.status().is_some_and(|s| s.peers == 3)).then_some(())
    });
    let g = net.genesis();
    let address = net.nodes[1].dir.join("route/tor-address");
    let onion = until("an onion address", 120, || std::fs::read_to_string(&address).ok());
    assert!(ok(&["status", "--dir", path(&net.nodes[1].dir), "--api", &format!("127.0.0.1:{}", net.nodes[1].api)]).contains(&onion));

    // A follower that pays by Tor. Its peers are honest nodes that would
    // take a payment from it at once if it offered one.
    let mut me = net.follower("quiet", &net.nodes[0]);
    me.env = env;
    change(&me, &format!("way = \"tor\"\nask = [\"{onion}\"]"));
    me.start();
    until("it follows the chain", 150, || me.status().filter(|s| s.peers > 0 && s.height > 0));
    let first = Person::new(1).faucet(&g, 0);
    assert_eq!(me.submit(&first).unwrap().state, TxState::Pending);
    until("final, by Tor", 240, || (state_of(&net.nodes[3], &first)? == TxState::Final).then_some(()));
    let sent = me.dir.join("route/sent.json");
    let list = || std::fs::read_to_string(&sent).unwrap_or_default();
    assert_eq!(list().matches("tor").count(), 1, "{}", list());

    // Tor is gone: the payment waits here, and no peer hears of it.
    drop(tor);
    let second = Person::new(2).faucet(&g, 0);
    assert_eq!(me.submit(&second).unwrap().state, TxState::Pending);
    until("it was given to Tor", 120, || (list().matches("tor").count() == 2).then_some(()));
    std::thread::sleep(Duration::from_secs(75));
    for n in &net.nodes {
        assert_eq!(state_of(n, &second), None, "it got out");
    }
    assert_eq!(state_of(&me, &second), Some(TxState::Pending));

    // Back on the normal way it still does not go, and says why; a new
    // one does.
    assert!(me.stop());
    change(&me, "way = \"normal\"");
    me.start();
    until("up again", 60, || me.status().filter(|s| s.peers > 0));
    let body = format!("{{\"raw\":\"{}\"}}", hex::encode(second.to_bytes()));
    let (code, why) = me.http("POST", "/v1/tx", &body).unwrap();
    assert!(code == 503 && String::from_utf8_lossy(&why).contains("consent"), "{code}");
    finalise(&me, &Person::new(3).faucet(&g, 0), 60);
    assert_eq!(state_of(&net.nodes[0], &second), None);

    // With consent it goes.
    assert!(me.stop());
    change(&me, "open_waiting = true");
    me.start();
    until("up once more", 60, || me.status().filter(|s| s.peers > 0));
    finalise(&me, &second, 60);
    assert!(!sent.exists());

    // Without the program for Tor the node does not start at all.
    assert!(me.stop());
    change(&me, "way = \"tor\"\nask = []");
    me.start();
    until("it refuses", 30, || me.exited().filter(|s| !s.success()));
}
