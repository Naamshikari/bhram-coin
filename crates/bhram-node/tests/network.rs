//! Seven real processes on this computer.
mod common;
use bhram_rpc::{Health, PositionKind, TxState};
use common::*;
use std::time::Duration;

#[test]
fn seven_validators_through_good_and_bad_days() {
    let mut net = Net::new(7, 60);
    net.start_all();
    until("all see six peers", 60, || {
        net.nodes.iter().all(|n| n.status().is_some_and(|s| s.peers == 6)).then_some(())
    });
    let g = net.genesis();
    let (ann, bob) = (Person::new(1), Person::new(2));

    // A payment, handed to one node, is final on all of them.
    let first = ann.faucet(&g, 0);
    finalise(&net.nodes[0], &first, 60);
    until("the other node has the coin", 30, || {
        (state_of(&net.nodes[3], &first)? == TxState::Final).then_some(())
    });
    let coin = ann.notes(&net.nodes[0]).remove(0);
    let pay = ann.pay(&g, &coin, &bob, 40_000_000);
    finalise(&net.nodes[3], &pay, 60);
    until("everyone knows", 30, || {
        net.nodes.iter().all(|n| state_of(n, &pay) == Some(TxState::Final)).then_some(())
    });
    for n in &net.nodes {
        assert_eq!(bob.balance(n), 40_000_000);
    }
    // The same bytes again: the same answer. The same coins again: no.
    let again = net.nodes[5].submit(&pay).unwrap();
    assert_eq!((again.state, again.hash), (TxState::Final, pay.hash().to_string()));
    let twice = ann.pay(&g, &coin, &bob, 1_000_000);
    assert_eq!(net.nodes[2].submit(&twice).unwrap().state, TxState::Refused);

    // Two lose power: life goes on.
    net.nodes[5].kill();
    net.nodes[6].kill();
    let coin = ann.notes(&net.nodes[0]).remove(0);
    let pay = ann.pay(&g, &coin, &bob, 5_000_000);
    finalise(&net.nodes[1], &pay, 90);

    // A third: it stops, and says so. Nothing is final by mistake.
    net.nodes[4].kill();
    std::thread::sleep(Duration::from_secs(4));
    let stuck = net.nodes[0].status().unwrap().height;
    let coin = ann.notes(&net.nodes[0]).remove(0);
    let waits = ann.pay(&g, &coin, &bob, 3_000_000);
    assert_eq!(net.nodes[0].submit(&waits).unwrap().state, TxState::Pending);
    std::thread::sleep(Duration::from_secs(12));
    for n in &net.nodes[..4] {
        assert!(n.status().unwrap().height <= stuck);
    }
    assert_eq!(state_of(&net.nodes[0], &waits), Some(TxState::Pending));

    // One comes back: the waiting payment goes through by itself.
    net.nodes[4].start();
    until("the waiting payment", 120, || {
        (state_of(&net.nodes[0], &waits)? == TxState::Final).then_some(())
    });
    net.nodes[5].start();
    net.nodes[6].start();

    // A new node that has nothing, and knows one address.
    let mut new = net.follower("newcomer", &net.nodes[2]);
    new.start();
    let h = until("the newcomer catches up", 90, || {
        // One that is still starting has no height: not yet.
        let all: Option<Vec<u64>> =
            net.nodes.iter().map(|n| n.status().map(|s| s.height)).collect();
        let h = all?.into_iter().min()?;
        (new.status()?.height >= h && h > 0).then_some(h)
    });
    let want = root_at(&net.nodes[0], h).unwrap();
    for n in net.nodes.iter().chain([&new]) {
        assert_eq!(root_at(n, h).as_ref(), Some(&want));
    }
    assert_eq!(bob.balance(&new), 48_000_000);

    // Backup from the running node, restored and verified elsewhere.
    let file = net.root.path().join("all.bhb");
    ok(&["backup", "--dir", path(&new.dir), path(&file)]);
    let mut copy = net.follower("restored", &net.nodes[1]);
    let said = ok(&["restore", "--dir", path(&copy.dir), path(&file)]);
    assert!(said.contains("verified and restored"), "{said}");
    copy.start();
    until("the restored node continues", 60, || {
        (copy.status()?.height >= h).then_some(())
    });
    assert_eq!(root_at(&copy, h).as_ref(), Some(&want));

    // Clean stop and start: nothing is lost, and the voter votes.
    assert!(net.nodes[0].stop(), "it stops when asked");
    net.nodes[0].start();
    votes_again(&net, 0);

    // The epoch ends (60 s) and voters are paid; the sum still adds up.
    let s = until("a new epoch", 150, || {
        let s = net.nodes[0].status()?;
        (s.epoch >= 1 && s.health == Health::Ok).then_some(s)
    });
    // A block of the finished epoch, proved under the newest state root.
    let p: bhram_rpc::BlockProof =
        until("the proof", 30, || net.nodes[1].get("/v1/block/1/proof"));
    let proof = <bhram_ledger::BlockProof as bhram_core::Decode>::from_bytes(
        &hex::decode(&p.raw).unwrap()).unwrap();
    // Node 2 may be a block behind node 1.
    let (_, root) = until("that height", 30, || root_at(&net.nodes[2], p.height));
    proof.verify(&root.parse().unwrap()).unwrap();
    assert_eq!(proof.hash.to_string(), root_at(&net.nodes[0], 1).unwrap().0);
    // The sum and the test coins drawn so far, both at one block.
    let (supply, drawn) = until("a quiet moment", 60, || {
        let supply = || net.nodes[0].get::<bhram_rpc::Supply>("/v1/supply");
        let before = supply()?;
        let extra: u64 = CLAIMERS.map(|n| Person::new(n).balance(&net.nodes[0])).sum();
        (supply()?.height == before.height).then_some((before, 100_000_000 + extra))
    });
    // The founders are paid without a bond while the start lasts, and no
    // more than the rules give for the epochs that ended (one minute of
    // 3.69 % a year is just under 25.91 coins).
    let minted = supply.issued.0 - drawn;
    let most = net.nodes[0].status().unwrap().epoch * 25_910_000;
    assert!(supply.balanced && (1..=most).contains(&minted), "{minted} {supply:?} {s:?}");
    for n in &net.nodes {
        for v in n.get::<bhram_rpc::Validators>("/v1/validators").unwrap().validators {
            assert!(!v.banned, "an honest validator was punished");
        }
    }
}

/// People who draw test coins once each, only to make blocks come.
const CLAIMERS: std::ops::RangeInclusive<u8> = 100..=u8::MAX;

/// It first listens until the others have left behind every place it may
/// have voted at; blocks have to come for that.
fn votes_again(net: &Net, i: usize) {
    let g = net.genesis_of(if i == 0 { 1 } else { 0 });
    // Somebody new each time: a first claim needs no earlier one.
    let mut people = CLAIMERS;
    until("voting again", 120, || {
        let claim = Person::new(people.next()?).faucet(&g, 0);
        net.nodes[(i + 1) % net.nodes.len()].submit(&claim);
        std::thread::sleep(Duration::from_millis(900));
        let v = net.nodes[i].status()?.validator?;
        (v.active && v.silent_because.is_none()).then_some(())
    });
}

/// Seven validators that are not all linked to each other: votes, and
/// the questions of one that restarts, travel through the others.
#[test]
fn a_sparse_network_works_through_its_neighbours() {
    let mut net = Net::new(7, 600);
    for n in &net.nodes {
        let conf = n.dir.join("config.toml");
        let text = std::fs::read_to_string(&conf).unwrap();
        let few = text.replace("max_outbound = 20", "max_outbound = 1")
            .replace("max_inbound = 32", "max_inbound = 2");
        assert_ne!(few, text);
        std::fs::write(&conf, few).unwrap();
    }
    net.start_all();
    let g = until("the first is up", 60, || net.nodes[0].status().map(|s| s.genesis));
    let g = g.parse().unwrap();
    for i in 0..4 {
        finalise(&net.nodes[i], &Person::new(10 + i as u8).faucet(&g, 0), 120);
    }
    let links: Vec<u32> = net.nodes.iter().map(|n| n.status().unwrap().peers).collect();
    assert!(links.iter().all(|l| (1..=3).contains(l)), "{links:?}");
    assert!(net.nodes[2].stop());
    net.nodes[2].start();
    votes_again(&net, 2);
}

/// The check people can run themselves.
#[test]
fn the_built_in_check_passes() {
    let d = tempfile::tempdir().unwrap();
    let port = common::free_base(9).to_string();
    let said = ok(&["devnet", "--check", "--dir", path(d.path()), "--port", &port]);
    assert!(said.contains("PASSED"), "{said}");
}

/// The owner's words, the command line, and a new validator joining.
#[test]
fn bonding_from_the_command_line() {
    let mut net = Net::new(4, 60);
    net.start_all();
    until("up", 60, || {
        net.nodes.iter().all(|n| n.status().is_some_and(|s| s.peers == 3)).then_some(())
    });
    let g = net.genesis();
    let words = net.nodes[0].dir.join("owner-words");
    let phrase = std::fs::read_to_string(&words).unwrap();
    let m = bhram_core::Mnemonic::parse(&phrase).unwrap();
    let owner = Person(
        bhram_core::KeyPair::from_mnemonic(&m, "", bhram_core::KeyRole::Wallet, 0).unwrap(),
    );
    for i in 0..10 {
        finalise(&net.nodes[1], &owner.faucet(&g, i), 60);
    }
    // 1000 minus nothing: the fee has to come from somewhere.
    let d = net.nodes[0].dir.clone();
    let pass = d.join("passphrase");
    let bond = |amount: &str| {
        bhram(&["validator", "bond", amount, "--dir", path(&d), "--words-file", path(&words),
            "--passphrase-file", path(&pass)])
    };
    let o = bond("1000");
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("not enough coins"));
    let other = Person::new(9);
    finalise(&net.nodes[1], &other.faucet(&g, 0), 60);
    let coin = other.notes(&net.nodes[1]).remove(0);
    finalise(&net.nodes[1], &other.pay(&g, &coin, &owner, 50_000_000), 60);
    let o = bond("1000");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let p: bhram_rpc::Positions = net.nodes[2]
        .get(&format!("/v1/address/{}/positions", owner.address()))
        .unwrap();
    assert!(p.positions.iter().any(|p| p.kind == PositionKind::Bond && p.amount.0 >= 1_000_000_000));
    assert_eq!(p.faucet_turns, 10);
    // Earnings follow, and the address history shows them.
    let path = format!("/v1/address/{}/history", owner.address());
    until("the first reward", 300, || {
        let h: bhram_rpc::History = net.nodes[3].get(&path)?;
        h.items.iter().any(|i| i.kind == bhram_rpc::HistoryKind::VoteReward).then_some(())
    });
    let supply: bhram_rpc::Supply = net.nodes[3].get("/v1/supply").unwrap();
    assert!(supply.balanced && supply.issued.0 > 1_100_000_000, "{supply:?}");
}

/// Seven programs, their voting keys used from the command line. Five of
/// seven decide, four do not; then the clocks go three days ahead.
#[test]
fn five_of_seven_validators_lock_the_network() {
    let mut net = Net::new(7, 60);
    net.start_all();
    until("up", 90, || {
        net.nodes.iter().all(|n| n.status().is_some_and(|s| s.peers == 6)).then_some(())
    });
    let g = net.genesis();
    let vote = |i: usize, args: &[&str]| {
        let d = path(&net.nodes[i].dir).to_string();
        let pass = format!("{d}/passphrase");
        let mut a = vec!["validator"];
        a.extend_from_slice(args);
        a.extend(["--dir", &d, "--passphrase-file", &pass]);
        let o = bhram(&a);
        let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        (o.status.success(), said)
    };
    let yes = ["lock-vote", "--confirm", "LOCK"];
    let (ok, said) = vote(0, &yes);
    assert!(!ok && said.contains("only who has weight this epoch votes"), "first epoch: {said}");
    let (ok, said) = vote(0, &["lock-vote", "--confirm", "lock"]);
    assert!(!ok && said.contains("nothing was sent") && said.contains("STOPS ORDINARY PAYMENTS"), "{said}");
    let epoch = || net.nodes[1].status().unwrap().epoch;
    // Without payments there is a block a minute; an epoch ends in one.
    let turn = std::cell::Cell::new(100u8);
    let next = |e: u64| until("the next epoch", 150, || {
        if epoch() > e { return Some(()); }
        finalise(&net.nodes[1], &Person::new(turn.replace(turn.get() + 1)).faucet(&g, 0), 60);
        std::thread::sleep(Duration::from_secs(5));
        None
    });
    let notice = |i: usize| net.nodes[i].status().unwrap().lock_notice;
    // All votes have to be in one epoch of a minute here.
    let all_vote = |n: usize| loop {
        let e = epoch();
        next(e);
        let e = epoch();
        let (ok, said) = vote(0, &yes);
        assert!(ok, "{said}");
        let rest: Vec<(bool, String)> = std::thread::scope(|s| {
            let t: Vec<_> = (1..n).map(|i| s.spawn(move || vote(i, &yes))).collect();
            t.into_iter().map(|t| t.join().unwrap()).collect()
        });
        if epoch() == e {
            assert!(rest.iter().all(|r| r.0), "{rest:?}");
            return;
        }
        eprintln!("the epoch ended meanwhile; again");
    };
    all_vote(4);
    let four = notice(6).unwrap();
    assert_eq!((four.locks_at_ms, four.asks.len(), four.asks[0].votes), (None, 1, 4), "{four:?}");
    assert_eq!(four.asks[0].weight.0 * 7, four.total.0 * 4);
    let (ok, said) = vote(3, &["lock-withdraw"]);
    assert!(ok, "{said}");
    if let Some(n) = notice(6) {
        assert_eq!((n.asks[0].votes, n.locks_at_ms), (3, None));
        assert_eq!(net.nodes[3].status().unwrap().validator.unwrap().lock_vote, Some(0));
    }
    next(epoch());
    assert_eq!(notice(6), None, "votes lapse with their epoch");

    all_vote(5);
    let set = until("the decision", 30, || notice(6)?.locks_at_ms);
    let (ok, said) = vote(0, &["lock-withdraw"]);
    assert!(!ok, "{said}");
    let p = Person::new(3);
    finalise(&net.nodes[1], &p.faucet(&g, 0), 60);

    for n in &mut net.nodes {
        n.kill();
        n.env.push(("BHRAM_TEST_CLOCK_OFFSET_MS".into(), (3 * 86_400_000u64).to_string()));
        n.start();
    }
    until("a block after the lock", 180, || {
        net.nodes.iter().all(|n| n.status().is_some_and(|s| s.block_time_ms >= set)).then_some(())
    });
    let coin = p.notes(&net.nodes[1]).remove(0);
    // Signed by the network's clock, which is three days ahead of ours.
    let mut tx = p.pay(&g, &coin, &Person::new(4), 1_000_000);
    tx.valid_until_ms = net.nodes[1].status().unwrap().block_time_ms + 3_600_000;
    tx.sign(&p.0).unwrap();
    let r = net.nodes[1].submit(&tx).unwrap();
    assert!(r.reason.clone().unwrap_or_default().contains("only backup keys count now"), "{r:?}");
}

fn with_stdin(args: &[&str], env: &[(&str, &str)], stdin: &str) -> (std::process::Child, std::process::ChildStdin) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut c = Command::new(BIN).args(args).envs(env.iter().copied())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut i = c.stdin.take().unwrap();
    i.write_all(stdin.as_bytes()).unwrap();
    (c, i)
}

/// How the desktop program drives the node: no questions, no secret in
/// the arguments, and no node left behind when the program is gone.
#[test]
fn driven_by_another_program() {
    let mut net = Net::new(4, 60);
    net.start_all();
    until("up", 60, || {
        net.nodes.iter().all(|n| n.status().is_some_and(|s| s.peers == 3)).then_some(())
    });
    let dir = net.root.path().join("app");
    let (d, g) = (path(&dir), net.nodes[0].dir.join("genesis.bhram"));
    let pass = "a passphrase of the app";
    let wait = |args: &[&str], stdin: &str| {
        let (c, i) = with_stdin(args, &[], stdin);
        drop(i);
        c.wait_with_output().unwrap()
    };
    let o = wait(&["init", "--dir", d, "--genesis", path(&g), "--passphrase-stdin"], &format!("{pass}\n"));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let seed = [42u8; 32];
    let lines = format!("{pass}\n{}\n", hex::encode(seed));
    let o = wait(&["keys", "import", "--stdin", "--dir", d, "--passphrase-stdin"], &lines);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let commit = bhram_core::KeyPair::from_seed(&seed, bhram_core::KeyRole::Validator).unwrap().commit().to_string();
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(said.contains(&commit) && !said.contains(&hex::encode(seed)), "{said}");
    // No passphrase and no terminal: an error, not a question.
    let o = wait(&["run", "--dir", d], "");
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("no passphrase"));

    // Everything else by the environment; nothing from config.toml.
    let api = net.nodes[3].api + 2;
    let me = net.nodes[0].get::<bhram_rpc::Peers>("/v1/peers").unwrap().me.unwrap();
    let at = format!("127.0.0.1:{api}");
    let env = [("BHRAM_DIR", d), ("BHRAM_API", at.as_str()), ("BHRAM_SEEDS", me.as_str()),
        ("BHRAM_NO_INBOUND", "true"), ("BHRAM_LISTEN", "127.0.0.1:0")];
    let (mut c, stdin) = with_stdin(&["run", "--passphrase-stdin", "--stop-with-stdin"], &env, &format!("{pass}\n"));
    let h = net.nodes[0].status().unwrap().height;
    let s = until("the app's node follows", 60, || {
        assert!(c.try_wait().unwrap().is_none(), "it ended");
        let o = bhram(&["status", "--json", "--api", &at, "--dir", d]);
        if !o.status.success() {
            return None;
        }
        let text = String::from_utf8(o.stdout).unwrap();
        let s: bhram_rpc::Status = serde_json::from_str(&text).unwrap();
        (s.height >= h && s.peers >= 1).then_some(s)
    });
    assert_eq!(s.validator.unwrap().key, commit);
    // The program goes away.
    drop(stdin);
    let end = std::time::Instant::now() + Duration::from_secs(30);
    let code = loop {
        if let Some(code) = c.try_wait().unwrap() {
            break code;
        }
        assert!(std::time::Instant::now() < end, "it stayed behind");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(code.success());
}

/// How systemd and launchd stop it.
#[cfg(unix)]
#[test]
fn a_signal_stops_it_cleanly() {
    let mut net = Net::new(1, 60);
    net.start_all();
    until("up", 60, || net.nodes[0].status().filter(|s| s.height > 0).map(|_| ()));
    assert!(net.nodes[0].terminate());
}

/// The settings a new folder gets, on this computer as it is: with or
/// without IPv6. Then a second node that wants the same port.
#[test]
fn default_addresses_and_a_taken_port() {
    let mut net = Net::new(1, 60);
    let one = &mut net.nodes[0];
    let port = one.api + 1000;
    let conf = one.dir.join("config.toml");
    let text = std::fs::read_to_string(&conf).unwrap();
    let both = text.replace(
        &format!("\"127.0.0.1:{port}\""),
        &format!("\"0.0.0.0:{port}\", \"[::]:{port}\""),
    );
    assert_ne!(both, text);
    std::fs::write(&conf, both).unwrap();
    one.start();
    let me = until("it starts", 60, || one.get::<bhram_rpc::Peers>("/v1/peers")?.me);
    let (listen, seed) = (format!("0.0.0.0:{port}"), me);

    let two = net.follower("two", &net.nodes[0]);
    let (d, pass) = (two.dir.clone(), two.dir.join("passphrase"));
    let run = ["run", "--dir", path(&d), "--passphrase-file", path(&pass), "--listen", &listen,
        "--seed", &seed, "--stop-with-stdin"];
    let o = bhram(&run);
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!o.status.success());
    assert!(said.contains(&format!("UDP port {port} is used by another program")), "{said}");
    // Nobody needs to reach this one: any port will do.
    let mut args = run.to_vec();
    args.push("--no-inbound");
    let (mut c, stdin) = with_stdin(&args, &[], "");
    until("it follows all the same", 60, || {
        assert!(c.try_wait().unwrap().is_none(), "it ended");
        (two.status()?.peers == 1).then_some(())
    });
    drop(stdin);
    assert!(c.wait().unwrap().success());
}
