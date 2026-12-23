//! Power cuts, wrong clocks, liars and floods against real processes.
mod common;
use bhram_consensus::Msg;
use bhram_core::*;
use bhram_net::{Config, Handler, Network, PeerId, Seed};
use bhram_rpc::{Health, TxState};
use common::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn up(net: &Net) {
    let n = net.nodes.len() as u32;
    until("everyone is linked", 90, || {
        net.nodes.iter().all(|x| x.status().is_some_and(|s| s.peers == n - 1)).then_some(())
    });
}
fn env(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or)
}

/// Kill a random node at a random moment, again and again, while
/// payments flow. Every block any node ever reported stays exactly as it
/// was, on every node, and nobody signs twice.
/// `BHRAM_KILLS=500` for a long run.
#[test]
fn power_cuts_at_random_moments() {
    let kills = env("BHRAM_KILLS", 40);
    let mut rng = env("BHRAM_SEED", 7);
    let mut rand = |n: u64| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (rng >> 33) % n
    };
    let mut net = Net::new(4, 60);
    net.start_all();
    up(&net);
    let g = net.genesis();
    let mut seen: BTreeMap<u64, (String, String)> = BTreeMap::new();
    let mut sent = vec![];
    let mut dead: Vec<(usize, Instant)> = vec![];
    let (mut done, mut caught_up, mut slowest) = (0u64, 0u64, Duration::ZERO);
    while done < kills {
        // Remember what each running node says is final.
        for n in &net.nodes {
            if let Some(h) = n.status().map(|s| s.height).filter(|h| *h > 0) {
                if let Some(b) = root_at(n, h) {
                    let first = seen.entry(h).or_insert_with(|| b.clone());
                    assert_eq!(*first, b, "two different blocks at {h}");
                }
            }
        }
        let who = Person::new((sent.len() % 200) as u8 + 20);
        let tx = who.faucet(&g, (sent.len() / 200) as u64);
        let to = rand(4) as usize;
        if net.nodes[to].running() && net.nodes[to].submit(&tx).is_some() {
            sent.push(tx);
        }
        std::thread::sleep(Duration::from_millis(rand(900)));
        // Up to two at once: then nothing is final until one is back.
        let i = rand(4) as usize;
        if net.nodes[i].running() && dead.len() < 2 {
            net.nodes[i].kill();
            done += 1;
            dead.push((i, Instant::now() + Duration::from_millis(rand(2500))));
        }
        dead.retain(|(i, back)| {
            let wait = Instant::now() < *back;
            if !wait {
                net.nodes[*i].start();
            }
            wait
        });
        for n in &mut net.nodes {
            assert!(n.exited().is_none(), "a node gave up: {}", n.log());
        }
        // A restarted voter first asks around, so cuts every second
        // would only test an idle network. Let it work in between.
        if done.is_multiple_of(4) && done > caught_up {
            caught_up = done;
            for (i, _) in dead.drain(..) {
                net.nodes[i].start();
            }
            let begin = Instant::now();
            let last = seen.keys().last().copied().unwrap_or(0);
            let tx = Person::new((done % 200) as u8 + 20).faucet(&g, 1_000 + done);
            until("a block between the cuts", 90, || {
                let n = &net.nodes[done as usize / 4 % 4];
                n.submit(&tx);
                (n.status()?.height > last).then_some(())
            });
            slowest = slowest.max(begin.elapsed());
        }
    }
    for (i, _) in dead {
        net.nodes[i].start();
    }
    let last = *seen.keys().last().unwrap();
    assert!(last >= kills / 8, "blocks were made during all this ({last})");
    // Quiet again: a fresh payment is final and all agree on everything.
    let tx = Person::new(3).faucet(&g, 0);
    until("life goes on", 180, || {
        let n = net.nodes.iter().find(|n| n.submit(&tx).is_some())?;
        (state_of(n, &tx)? == TxState::Final).then_some(())
    });
    until("everyone is there", 120, || {
        net.nodes.iter().all(|n| n.status().is_some_and(|s| s.height > last)).then_some(())
    });
    for n in &net.nodes {
        for (h, b) in &seen {
            assert_eq!(root_at(n, *h).as_ref(), Some(b), "block {h} changed or vanished");
        }
        let top = n.status().unwrap().height;
        for h in 1..=top {
            let b: bhram_rpc::Block = n.get(&format!("/v1/block/{h}")).unwrap();
            assert!(b.txs.iter().all(|t| t.kind != "evidence"), "an honest node signed twice");
        }
    }
    eprintln!("{kills} power cuts, slowest recovery {slowest:?}, {} blocks checked, {} payments", seen.len(), sent.len());
}

/// Two of seven clocks are minutes wrong, one each way.
#[test]
fn wrong_clocks() {
    let mut net = Net::new(7, 60);
    net.nodes[0].env = vec![("BHRAM_TEST_CLOCK_OFFSET_MS".into(), "240000".into())];
    net.nodes[1].env = vec![("BHRAM_TEST_CLOCK_OFFSET_MS".into(), "-240000".into())];
    net.start_all();
    up(&net);
    let g = net.genesis();
    for i in 0..5 {
        // Handed to a node with a wrong clock.
        finalise(&net.nodes[i % 2], &Person::new(10 + i as u8).faucet(&g, 0), 90);
    }
    let b: bhram_rpc::Status = net.nodes[4].status().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    let off = (now.as_millis() as i64 - b.block_time_ms as i64).abs();
    assert!(off < 60_000, "block time follows the majority, not the wrong clock ({off} ms)");
    until("the two keep up", 60, || {
        let top = net.nodes[4].status()?.height;
        net.nodes[..2].iter().all(|n| n.status().is_some_and(|s| s.height >= top)).then_some(())
    });
}

struct Mute;
impl Handler for Mute {
    fn answer(&self, _: PeerId, _: &[u8]) -> bhram_net::Answer {
        bhram_net::Answer::Nothing
    }
}

/// Three attackers at once: one lies about heights and forges votes and
/// blocks, one floods with payments, one sends rubbish.
#[test]
fn hostile_peers_do_no_harm() {
    let mut net = Net::new(4, 60);
    net.start_all();
    up(&net);
    let g = net.genesis();
    finalise(&net.nodes[0], &Person::new(1).faucet(&g, 0), 60);
    let seeds: Vec<Seed> = net
        .nodes
        .iter()
        .map(|n| n.get::<bhram_rpc::Peers>("/v1/peers").unwrap().me.unwrap().parse().unwrap())
        .collect();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mallory = Person::new(66);
    let join = |key: u8| {
        let mut c = Config::new(NETWORK_ID, g.0, [key; 32]);
        c.listen = vec!["127.0.0.1:0".parse().unwrap()];
        c.seeds = seeds.clone();
        rt.block_on(Network::start(c, Arc::new(Mute))).unwrap()
    };
    let (liar, _a) = join(101);
    let (flood, _b) = join(102);
    let (junk, _c) = join(103);
    std::thread::sleep(Duration::from_secs(3));
    assert!(!liar.peers().is_empty());

    let tasks = [
        rt.spawn({
            let me = mallory.0.commit();
            let key = KeyPair::from_seed(&[66; 32], KeyRole::Validator).unwrap();
            async move {
                // N1, N3: a height nobody can check, and votes for it.
                liar.set_status(bhram_net::Status { height: u64::MAX, hash: [9; 32] });
                for h in 1u64.. {
                    for (height, round) in [(u64::MAX, 0), (h, 0), (h, 9), (h + 1, u32::MAX)] {
                        let block = Some(BlockHash([h as u8; 32]));
                        for kind in [VoteKind::Prevote, VoteKind::Precommit] {
                            let v = Vote::sign(&key, &g, kind, height, round, block, None).unwrap();
                            let _ = liar.repeat_consensus(&Msg::Vote(v).to_bytes());
                        }
                    }
                    let _ = liar.repeat_consensus(&Msg::Status { height: u64::MAX }.to_bytes());
                    let _ = liar.repeat_consensus(
                        &Msg::Probe { validator: me, nonce: [h as u8; 32] }.to_bytes(),
                    );
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        }),
        rt.spawn(async move {
            // Well-formed but impossible payments, as fast as they go.
            let key = Person::new(67);
            for n in 0u64.. {
                let mut id = [0; 32];
                id[..8].copy_from_slice(&n.to_le_bytes());
                let note = bhram_rpc::Note {
                    version: 0,
                    id: NoteId(id).to_string(),
                    owner: String::new(),
                    value: bhram_rpc::Micro(5_000_000),
                    lock: None,
                };
                let tx = key.pay(&g, &note, &key, 1_000);
                let _ = flood.broadcast_tx(&tx.to_bytes());
                if n % 50 == 0 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        }),
        rt.spawn(async move {
            for n in 0u64.. {
                let bytes = vec![n as u8; (n % 5000) as usize + 1];
                let _ = junk.broadcast_consensus(&bytes);
                let _ = junk.broadcast_tx(&bytes);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }),
    ];
    // Under fire, payments still become final.
    for i in 0..6u8 {
        let t = Instant::now();
        finalise(&net.nodes[usize::from(i % 4)], &Person::new(70 + i).faucet(&g, 0), 90);
        eprintln!("final after {:?}", t.elapsed());
    }
    for n in &mut net.nodes {
        assert!(n.exited().is_none());
    }
    for n in &net.nodes {
        let s = n.status().unwrap();
        assert_eq!(s.health, Health::Ok, "{}", s.message);
        assert!(s.height < 1_000 && s.pending_txs < 100);
        // Resident memory stays small.
        #[cfg(target_os = "linux")]
        {
            let mb = n.memory_mb();
            assert!(mb < 600, "{mb} MiB");
        }
    }
    for t in tasks {
        t.abort();
    }
    // The network remembers none of it.
    let h = net.nodes.iter().filter_map(|n| n.status()).map(|s| s.height).min().unwrap();
    let want = root_at(&net.nodes[0], h);
    assert!(net.nodes.iter().all(|n| root_at(n, h) == want));
}

/// A validator put back to an old copy of its folder must notice that it
/// has voted since, and stay silent instead of voting twice (N7).
#[test]
fn a_validator_restored_from_an_old_copy_stays_silent_at_first() {
    let mut net = Net::new(4, 60);
    net.start_all();
    up(&net);
    let g = net.genesis();
    finalise(&net.nodes[0], &Person::new(1).faucet(&g, 0), 60);
    assert!(net.nodes[3].stop());
    let (dir, old) = (net.nodes[3].dir.clone(), net.root.path().join("old"));
    copy_dir(&dir, &old);
    net.nodes[3].start();
    up(&net);
    for i in 0..4 {
        finalise(&net.nodes[3], &Person::new(30 + i).faucet(&g, 0), 60);
    }
    net.nodes[3].kill();
    std::fs::remove_dir_all(&dir).unwrap();
    copy_dir(&old, &dir);
    net.nodes[3].start();
    // It catches up, votes again later, and nobody has proof against it.
    let top = net.nodes[0].status().unwrap().height;
    until("caught up", 90, || (net.nodes[3].status()?.height >= top).then_some(()));
    for i in 0..4 {
        finalise(&net.nodes[1], &Person::new(40 + i).faucet(&g, 0), 90);
    }
    until("voting again", 120, || {
        let v = net.nodes[3].status()?.validator?;
        v.silent_because.is_none().then_some(())
    });
    for v in net.nodes[0].get::<bhram_rpc::Validators>("/v1/validators").unwrap().validators {
        assert!(!v.banned);
    }
}
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}
