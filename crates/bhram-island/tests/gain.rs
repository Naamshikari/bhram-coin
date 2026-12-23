//! What cheats with keepers of their own gain, on the real rules with toy
//! signatures. The numbers stand in docs/ISLAND.md.
//!
//! Two faults found on 22 Dec 2026 and closed: the cap counted only notes
//! nobody had been paid for, so a gang with three keepers fetched every note
//! back with one certificate, had room for the next, and left a second
//! certificate with a shop each time: 300 BHRAM of goods a round, as many
//! rounds as fit before the first shop is online, for 300 in slashed bonds
//! once. And under the emergency lock every unclaimed note went back to its
//! payer.
mod common;
use bhram_core::hash::tagged_hash;
use bhram_core::OwnerCommit;
use bhram_island::module::*;
use bhram_island::*;
use common::*;

type W = World<Toy>;
const BOND: u64 = 100;
fn world() -> W {
    W::new(
        Params::V1,
        Toy,
        (0..7).map(Key::keeper).collect(),
        BOND,
        0,
    )
}
fn name(n: u64) -> OwnerCommit {
    OwnerCommit(tagged_hash("gain-test", &[&n.to_le_bytes()]))
}
/// Seats 7 - `bad` to 6 sign anything; their bonds are the gang's.
fn gang_has(w: &W, payer: &Key, bad: u8, own: &[OwnerCommit]) -> i128 {
    let bonds: u64 = (7 - bad..7)
        .map(|i| {
            let k: KeeperRec = read(&w.host, &keeper_key(&w.keepers[usize::from(i)].id()))
                .unwrap()
                .unwrap();
            k.bond.micro() + k.earned.micro()
        })
        .sum();
    let names: u64 = own.iter().map(|o| w.balance(o)).sum();
    i128::from(w.balance(&payer.id()) + bonds + names)
}
/// Honest seats 0 to 6 - `bad`, divided among as many certificates as
/// possible, each filled up with bad ones.
fn quorums(bad: u8) -> Vec<Vec<u8>> {
    let need = 5 - bad;
    let honest: Vec<u8> = (0..7 - bad).collect();
    honest
        .chunks_exact(usize::from(need))
        .map(|c| c.iter().copied().chain(7 - bad..7).collect())
        .collect()
}

/// Every note is fetched back with the first certificate; all others go to
/// shops, which come online last of all. Returns the gang's gain and what
/// the shops miss.
fn doubles(bad: u8) -> (i128, u64) {
    let mut w = world();
    let payer = Key::toy(20);
    w.fund(payer.id(), 10_000);
    let own = [name(21)];
    let start = gang_has(&w, &payer, bad, &own);
    let (mut goods, mut shops, mut claims) = (0, 0u64, Vec::new());
    let seats = quorums(bad);
    // As many rounds as the island lets him: notes that live to the end.
    for _ in 0..100 {
        let Ok(l) = w.lock(&payer, bhr(25), false, 7 * DAY) else {
            continue;
        };
        for (i, q) in seats.iter().enumerate() {
            let who = if i == 0 {
                own[0]
            } else {
                shops += 1;
                goods += l.value.micro();
                name(1_000 + shops)
            };
            let (s, r) = spend(&payer, &l, who, i as u8);
            let c = Certificate::of(&w.votes(&l, &s, q)).unwrap();
            if i == 0 {
                w.claim(&s, &r, Some(&c)).unwrap();
            } else {
                claims.push((s, r, c));
            }
        }
    }
    w.wait(9 * DAY);
    for (s, r, c) in &claims {
        // A shop may find the pot empty; nothing else may stop it.
        let _ = w.claim(s, r, Some(c));
    }
    w.wait(20 * DAY);
    let gain = i128::from(goods) + gang_has(&w, &payer, bad, &own) - start;
    let got: u64 = (1..=shops).map(|n| w.balance(&name(1_000 + n))).sum();
    (gain, goods - got)
}

#[test]
fn three_bad_keepers_lose_and_every_shop_is_paid() {
    let (gain, missing) = doubles(3);
    // Goods for the whole cap of 200, three bonds of 100.
    assert_eq!(gain, -100 * i128::from(BHR));
    assert_eq!(missing, 0);
}

/// Four bad keepers gain nothing, but shops lose. Five and more make as many
/// certificates as they like: no bond helps, only that a till trusts an
/// island its owner approved.
#[test]
fn four_bad_keepers_gain_nothing() {
    let (gain, missing) = doubles(4);
    assert_eq!(gain, 0);
    // Two shops a note, 400; four times two thirds of a bond are there.
    assert_eq!(missing, 400 * BHR - 4 * 667 * BHR / 10);
}

/// The fallback without any bad keeper: the payer fetches the note back with
/// a certificate and leaves bonded copies with `k` shops and `own` names.
fn fallback(k: u64, own: u64) -> (i128, u64) {
    let mut w = world();
    let payer = Key::toy(20);
    w.fund(payer.id(), 10_000);
    w.lock(&payer, bhr(1), false, 1).unwrap();
    w.wait(7 * DAY);
    let names: Vec<OwnerCommit> = (0..=own).map(|n| name(100 + n)).collect();
    let start = gang_has(&w, &payer, 0, &names);
    let l = w.lock(&payer, bhr(25), true, DAY).unwrap();
    let (s, r) = spend(&payer, &l, names[0], 0);
    let c = Certificate::of(&w.votes(&l, &s, &[0, 1, 2, 3, 4])).unwrap();
    w.claim(&s, &r, Some(&c)).unwrap();
    let shops: Vec<OwnerCommit> = (0..k).map(|n| name(1_000 + n)).collect();
    for (i, who) in names[1..].iter().chain(&shops).enumerate() {
        let (s, r) = spend(&payer, &l, *who, i as u8 + 1);
        w.claim(&s, &r, None).unwrap();
    }
    w.wait(5 * DAY);
    let goods = k * 25 * BHR;
    let got: u64 = shops.iter().map(|s| w.balance(s)).sum();
    let gain = i128::from(goods) + gang_has(&w, &payer, 0, &names) - start;
    (gain, goods - got)
}

#[test]
fn a_fallback_copy_loses_with_up_to_four_shops() {
    for own in [0, 1, 2, 5, 20] {
        for k in 0..=4 {
            if k + own > 0 {
                let (gain, _) = fallback(k, own);
                assert!(gain < 0, "{k} shops, {own} own: {gain}");
            }
        }
    }
    // Four are whole; before, all of them shared one note.
    for k in 1..=4 {
        assert_eq!(fallback(k, 0).1, 0);
    }
    // The limit of any payout rule: he has one note back already.
    assert_eq!(fallback(5, 0).0, 0);
    let (gain, _) = fallback(5, 20);
    assert!(0 < gain && gain < 25 * i128::from(BHR));
}

/// The lock comes before the shops are online. They are paid all the same,
/// and two payments of one note give the payer nothing back.
#[test]
fn the_lock_is_no_way_out() {
    let mut w = world();
    let payer = Key::toy(20);
    w.fund(payer.id(), 10_000);
    let start = w.balance(&payer.id());
    let honest = w.lock(&payer, bhr(25), false, DAY).unwrap();
    let copied = w.lock(&payer, bhr(25), false, DAY).unwrap();
    let _unpaid = w.lock(&payer, bhr(25), false, DAY).unwrap();
    let half = w.lock(&payer, bhr(25), false, DAY).unwrap();
    let pay = |l: &Lock, to: u64, n: u8| spend(&payer, l, name(to), n);
    let early = pay(&half, 1_003, 4);
    w.claim(&early.0, &early.1, None).unwrap();
    w.host.locked = true;
    let first = pay(&honest, 1_000, 1);
    let c = Certificate::of(&w.votes(&honest, &first.0, &[0, 1, 2, 3, 4])).unwrap();
    assert!(w.claim(&first.0, &first.1, Some(&c)).is_err());
    for (s, r) in [
        first,
        pay(&copied, 1_001, 2),
        pay(&copied, 1_002, 3),
        pay(&half, 1_004, 5),
    ] {
        w.claim(&s, &r, None).unwrap();
        assert!(w.claim(&s, &r, None).is_err(), "once");
    }
    let mut guess = pay(&honest, 1_005, 6);
    guess.0.opening = bhram_core::Hash32([1; 32]);
    assert!(w.claim(&guess.0, &guess.1, None).is_err());
    w.wait(5 * DAY);
    let got: Vec<u64> = (1_000..1_006).map(|n| w.balance(&name(n)) / BHR).collect();
    assert_eq!(got, [25, 0, 0, 25, 0, 0]);
    // Only the note he paid to nobody is back; the copied one waits.
    assert_eq!(w.balance(&payer.id()), start - 75 * BHR);
    assert!(w.note(&copied).unwrap().doubt && w.note(&half).unwrap().doubt);
    assert!(w.note(&honest).is_none());
    let p: PayerRec = read(&w.host, &payer_key(&payer.id())).unwrap().unwrap();
    assert!(!p.flagged, "signatures prove nothing under the lock");
}
