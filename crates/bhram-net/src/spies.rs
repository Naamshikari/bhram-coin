//! What does the quiet first leg hide? Some nodes work for one observer
//! who writes down who told them first about each payment and takes that
//! node for its maker. The walks use the real [`Stem`]; the map around
//! it is a model of 300 nodes with eight outgoing links each.
//!
//! `cargo test --release -p bhram-net spies -- --nocapture`
use crate::addr::PeerId;
use crate::stem::{Stem, Step};
use bytes::Bytes;
use rand::seq::IndexedRandom;
use rand::Rng;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use tokio::time::Instant;

const N: usize = 300;
const PAYMENTS: u32 = 1_500;

/// Who told a spy first, if everyone hears it from `from` on.
fn first_heard(from: usize, links: &[Vec<usize>], spy: &[bool], rng: &mut impl Rng) -> usize {
    let mut seen = vec![false; links.len()];
    let mut heap = BinaryHeap::from([(Reverse(0u64), from, from)]);
    while let Some((Reverse(t), n, by)) = heap.pop() {
        if std::mem::replace(&mut seen[n], true) {
            continue;
        }
        if spy[n] {
            return by;
        }
        for m in &links[n] {
            heap.push((Reverse(t + rng.random_range(10..200)), *m, n));
        }
    }
    from
}

/// Share of payments whose maker the observer names correctly.
fn caught(share: f64, quiet: bool, rng: &mut impl Rng) -> f64 {
    let ids: Vec<PeerId> = (0..N as u32)
        .map(|n| {
            let mut k = [3u8; 32];
            k[..4].copy_from_slice(&n.to_le_bytes());
            iroh::SecretKey::from_bytes(&k).public()
        })
        .collect();
    let at: HashMap<PeerId, usize> = ids.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    let spy: Vec<bool> = (0..N).map(|i| (i as f64) < share * N as f64).collect();
    let all: Vec<usize> = (0..N).collect();
    let out: Vec<Vec<usize>> = (0..N)
        .map(|i| all.choose_multiple(rng, 9).copied().filter(|j| *j != i).take(8).collect())
        .collect();
    let mut links = out.clone();
    for (a, list) in out.iter().enumerate() {
        for b in list {
            links[*b].push(a);
        }
    }
    let ways: Vec<Vec<PeerId>> =
        out.iter().map(|l| l.iter().map(|j| ids[*j]).collect()).collect();
    let mut stems: Vec<Stem> = (0..N).map(|_| Stem::new()).collect();
    let now = Instant::now();
    let mut right = 0u32;
    for n in 0..PAYMENTS {
        let maker = rng.random_range(spy.iter().filter(|s| **s).count()..N);
        let mut hash = [0u8; 32];
        hash[..4].copy_from_slice(&n.to_le_bytes());
        let (mut here, mut from) = (maker, None);
        let guess = loop {
            let step = match quiet {
                true => stems[here].step(hash, &Bytes::from_static(b"x"), from, &ways[here], now),
                false => Step::Shout,
            };
            match step {
                Step::Shout => break first_heard(here, &links, &spy, rng),
                // The walk ended up at a spy: it saw who handed it over.
                Step::Walk(to) if spy[at[&to]] => break here,
                Step::Walk(to) => {
                    from = Some(ids[here]);
                    here = at[&to];
                }
            }
        };
        right += u32::from(guess == maker);
    }
    f64::from(right) / f64::from(PAYMENTS)
}

#[test]
fn spies_name_the_maker_less_often() {
    let mut rng = rand::rng();
    for share in [0.05, 0.1, 0.2, 0.3] {
        let loud = caught(share, false, &mut rng);
        let quiet = caught(share, true, &mut rng);
        println!(
            "{:.0}% of nodes spy: maker named for {:.0}% of loud payments, {:.0}% of quiet ones",
            share * 100.0, loud * 100.0, quiet * 100.0
        );
        assert!(quiet < loud, "{share}: {quiet} against {loud}");
        // The first step reaches a spy with this chance, and no routing
        // can do better: that spy knows who handed it over.
        assert!(quiet < share * 1.5 + 0.06, "{share}: {quiet}");
    }
}
