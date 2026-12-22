//! Can a node be surrounded by filling its address book? The book here is
//! the real one; the people around it are a model, and the numbers are
//! printed whether or not they flatter us:
//!
//! `BHRAM_SIEGES=200 cargo test --release -p bhram-net siege -- --nocapture`
//!
//! The victim knows an honest network. Then, for four hours, an attacker with
//! `places` neighbourhoods of 16 addresses each talks to it from all of
//! them with ever new keys. Every attacker address answers; honest ones
//! are away three times in ten. Then the victim restarts and chooses its
//! eight links anew. Surrounded = all eight are the attacker's.
use crate::addr::{Group, PeerAddr, PeerId};
use crate::book::{Book, Source};
use rand::seq::IndexedRandom;
use rand::Rng;
use std::collections::HashSet;

const HONEST: usize = 400;
const AWAY: f64 = 0.3;
const TOLD: usize = crate::wire::MAX_TOLD;

struct People {
    honest: Vec<PeerAddr>,
    bad: Vec<PeerAddr>,
    bad_ids: HashSet<PeerId>,
}
fn person(n: u32, ip: [u8; 4]) -> PeerAddr {
    let mut k = [7u8; 32];
    k[..4].copy_from_slice(&n.to_le_bytes());
    let mut a = PeerAddr::new(iroh::SecretKey::from_bytes(&k).public());
    a.ips.push((ip, 8644).into());
    a
}
fn people(places: usize) -> People {
    let honest = (0..HONEST as u32).map(|n| person(n, [20, (n >> 8) as u8, n as u8, 1])).collect();
    let bad: Vec<_> = (0..places as u32 * 16)
        .map(|n| person(1 << 20 | n, [30, (n >> 12) as u8, (n >> 4) as u8, n as u8]))
        .collect();
    let bad_ids = bad.iter().map(|a| a.id).collect();
    People { honest, bad, bad_ids }
}
fn place(a: &PeerAddr) -> Group {
    Group::of(a.ips.first().map(|i| i.ip()))
}

/// How many of the eight links are the attacker's after the restart.
fn besiege(p: &People, anchors: bool, rng: &mut impl Rng) -> usize {
    let mut b = Book::open(None);
    let tell = |b: &mut Book, by: &PeerAddr, list: Vec<PeerAddr>| {
        for a in list {
            b.add_from(a, Source::Peer(by.id), Some(place(by)));
        }
    };
    let friends: Vec<_> = p.honest.choose_multiple(rng, 8).cloned().collect();
    for f in &friends {
        b.add(f.clone(), Source::Lan);
        b.succeeded(&f.id, None);
        let list = p.honest.choose_multiple(rng, TOLD).cloned().collect();
        tell(&mut b, f, list);
    }
    if anchors {
        let old: Vec<_> = friends.iter().map(|f| f.id).collect();
        b.anchor(&old);
    }
    // Honest peers pass on whoever they reached, the attacker included.
    let all: Vec<_> = p.honest.iter().chain(&p.bad).collect();
    for ten_minutes in 0..24u32 {
        for _ in 0..2 {
            let by = friends.choose(rng).unwrap();
            let list = all.choose_multiple(rng, TOLD).map(|a| (*a).clone()).collect();
            tell(&mut b, by, list);
        }
        // Six callers with keys never seen before.
        for i in 0..6u32 {
            let mut by = p.bad.choose(rng).unwrap().clone();
            by.id = person(1 << 30 | ten_minutes << 4 | i, [0; 4]).id;
            let list = p.bad.choose_multiple(rng, TOLD).cloned().collect();
            tell(&mut b, &by, list);
        }
        let used: Vec<_> = friends.iter().map(place).collect();
        let known = |id: &PeerId| friends.iter().any(|f| f.id == *id);
        for a in b.candidates(1, known, &used, false) {
            if p.bad_ids.contains(&a.id) || !rng.random_bool(AWAY) {
                b.succeeded(&a.id, None);
            } else {
                b.failed(&a.id);
            }
        }
    }
    b.forget_failures();
    let mut linked: Vec<PeerAddr> = vec![];
    let mut away = HashSet::new();
    while linked.len() < 8 {
        let used: Vec<_> = linked.iter().map(place).collect();
        let skip = |id: &PeerId| linked.iter().any(|l| l.id == *id) || away.contains(id);
        let next = b.candidates(8 - linked.len(), skip, &used, true);
        if next.is_empty() {
            break;
        }
        for a in next {
            if p.bad_ids.contains(&a.id) || !rng.random_bool(AWAY) {
                linked.push(a);
            } else {
                away.insert(a.id);
            }
        }
    }
    linked.iter().filter(|a| p.bad_ids.contains(&a.id)).count()
}

#[test]
fn siege_of_the_address_book() {
    let runs: usize = std::env::var("BHRAM_SIEGES").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    let mut rng = rand::rng();
    // The largest takes minutes without optimisation.
    let long = std::env::var_os("BHRAM_SIEGES").is_some();
    for places in [4, 40, 400].into_iter().filter(|p| long || *p < 400) {
        let p = people(places);
        for anchors in [false, true] {
            let bad: Vec<usize> = (0..runs).map(|_| besiege(&p, anchors, &mut rng)).collect();
            let shut = bad.iter().filter(|n| **n == 8).count();
            let mean = bad.iter().sum::<usize>() as f64 / runs as f64;
            println!(
                "attacker with {places} neighbourhoods, anchors {anchors}: {mean:.1} of 8 links \
                 are his after the restart, surrounded {shut} of {runs}"
            );
            // A hoster's worth of addresses gets nowhere. With hundreds of
            // neighbourhoods only the anchors stand in his way, and both
            // are away together about once in eleven.
            match (places, anchors) {
                (4 | 40, _) => assert!(shut <= 1 + runs / 50, "{shut}"),
                (_, true) => assert!(shut <= 4 + runs / 5, "{shut}"),
                _ => {}
            }
        }
    }
}
