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
    finalise(&net.nodes[0], &ann.faucet(&g, 0), 60);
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
        let h = net.nodes.iter().filter_map(|n| n.status()).map(|s| s.height).min()?;
        (net.nodes.iter().all(|n| n.status().is_some()) && new.status()?.height >= h && h > 0)
            .then_some(h)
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
    until("voting again", 90, || {
        let v = net.nodes[0].status()?.validator?;
        (v.active && v.silent_because.is_none()).then_some(())
    });

    // The epoch ends (60 s) and voters are paid; the sum still adds up.
    let s = until("a new epoch", 150, || {
        let s = net.nodes[0].status()?;
        (s.epoch >= 1 && s.health == Health::Ok).then_some(s)
    });
    let supply: bhram_rpc::Supply = net.nodes[0].get("/v1/supply").unwrap();
    assert!(supply.balanced && supply.issued.0 > 100_000_000, "{supply:?} {s:?}");
    for n in &net.nodes {
        for v in n.get::<bhram_rpc::Validators>("/v1/validators").unwrap().validators {
            assert!(!v.banned, "an honest validator was punished");
        }
    }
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
}
