//! Bytes from strangers: nothing panics, and whatever decodes is written
//! back as exactly the same bytes. `ISLAND_FUZZ=2000000` for a long run;
//! fuzz/fuzz_targets/island.rs does the same with coverage.
mod common;
use bhram_core::{Decode, Encode, Hash32};
use bhram_island::ledger::LockProof;
use bhram_island::module::*;
use bhram_island::*;
use common::radio::Rng;
use common::*;

fn same<T: Decode + Encode>(b: &[u8]) -> bool {
    match T::from_bytes(b) {
        Ok(v) => {
            assert_eq!(v.to_bytes(), b);
            true
        }
        Err(_) => false,
    }
}
fn read_all(b: &[u8], key: &Key) -> usize {
    let mut n = [
        same::<Message>(b),
        same::<Certificate>(b),
        same::<Lock>(b),
        same::<Roster>(b),
        same::<Vote>(b),
        same::<Spend>(b),
        same::<CopyProof>(b),
        same::<KeeperProof>(b),
        same::<LockProof>(b),
        same::<IslandRec>(b),
        same::<NoteRec>(b),
        same::<KeeperRec>(b),
        same::<PayerRec>(b),
        same::<Params>(b),
    ]
    .iter()
    .filter(|x| **x)
    .count();
    for k in KINDS {
        if let Ok(c) = Call::parse(k, b) {
            assert_eq!(c.body(), b);
            n += 1;
        }
    }
    let _ = bhram_island::payer::Purse::open(G, b, 1);
    let _ = bhram_island::keeper::Keeper::open(G, Hash32::ZERO, 0, b, 1, key_of(key));
    n
}

#[test]
fn hostile_bytes() {
    let mut w = World::new(Params::V1, Toy, (0..7).map(Key::keeper).collect(), 100, 0);
    // Made once: a new key pair takes a tenth of a second.
    let key = Key::keeper(0);
    let a = Key::toy(20);
    w.fund(a.id(), 1_000);
    let l = w.lock(&a, bhr(5), false, DAY).unwrap();
    let (s, r) = spend(&a, &l, Key::toy(30).id(), 1);
    let (s2, _) = spend(&a, &l, Key::toy(31).id(), 2);
    let v = w.votes(&l, &s, &[0, 1, 2, 3, 4]);
    let v2 = w.votes(&l, &s2, &[0]);
    let c = Certificate::of(&v).unwrap();
    let kp = KeeperProof::new(w.keepers[0].id(), v[0].clone(), v2[0].clone()).unwrap();
    let cp = CopyProof::new(s.clone(), s2.clone()).unwrap();
    let mut log = Disk::default();
    let _ = keeper(&w.keepers[0], Hash32::ZERO, 0, &mut log);
    let seeds: Vec<Vec<u8>> = vec![
        Message::Ask {
            spend: Box::new(s.clone()),
            proof: vec![1, 2, 3],
        }
        .to_bytes(),
        Message::Meet {
            keys: Box::new(s.keys.clone()),
            proof: vec![5; 90],
        }
        .to_bytes(),
        Message::Short(Box::new(ShortSpend::from(&s))).to_bytes(),
        Message::Vote(Box::new(v[0].clone())).to_bytes(),
        c.to_bytes(),
        l.to_bytes(),
        w.roster_now().to_bytes(),
        kp.to_bytes(),
        cp.to_bytes(),
        w.note(&l).unwrap().to_bytes(),
        Call::Claim {
            spend: Box::new(s),
            request: r,
            certificate: Some(Box::new(c)),
        }
        .body(),
        log.bytes,
    ];
    let good = seeds.iter().filter(|b| read_all(b, &key) > 0).count();
    assert_eq!(good, seeds.len() - 1, "all but the log are messages");
    let rounds: usize = std::env::var("ISLAND_FUZZ")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(5_000);
    let mut r = Rng(99);
    let mut decoded = 0;
    for _ in 0..rounds {
        let mut b = seeds[r.below(seeds.len() as u64) as usize].clone();
        for _ in 0..1 + r.below(4) {
            let i = r.below(b.len() as u64) as usize;
            // Mostly near the start, where lengths and tags are.
            let i = if r.below(2) == 0 {
                i.min(r.below(80) as usize)
            } else {
                i
            };
            match r.below(6) {
                0 => b[i] ^= 1 << r.below(8),
                1 => b[i] = r.next_u64() as u8,
                2 => b.truncate(i.max(1)),
                3 => b.insert(i, r.next_u64() as u8),
                4 => b.extend_from_slice(&r.next_u64().to_le_bytes()),
                _ => {
                    let end = (i + 4).min(b.len());
                    b[i..end].fill(0xFF);
                }
            }
        }
        decoded += read_all(&b, &key);
    }
    println!("{rounds} changed inputs, {decoded} still decoded");
}
