//! From the first block without a single coin to a network that stands on
//! bonds: the starters' privilege, the rising minimum, the hand-over.
mod common;
use bhram_core::*;
use bhram_ledger::emission::share;
use bhram_ledger::params::*;
use bhram_ledger::*;
use common::*;
use std::sync::Arc;

fn set(c: &Chain) -> Arc<ValidatorSet> {
    c.ledger.validators_at(c.ledger.height() + 1).unwrap()
}
fn bond_of(c: &Chain, v: &KeyPair) -> u64 {
    let all = c.ledger.validator_info();
    all.iter().find(|i| i.key == v.commit()).unwrap().bond
}
/// One day, one block, one epoch.
fn day(c: &mut Chain) -> Receipt {
    let r = c.block(DAY_MS, &[]);
    assert!(!set(c).members().is_empty());
    // Only the last commit is needed again.
    let n = c.blocks.len();
    c.blocks.drain(..n - 1);
    r
}
fn minted(c: &Chain) -> u64 {
    c.ledger.supply().minted
}

/// No faucet, no coin, nobody but the three keys in the genesis file.
#[test]
fn the_first_coin_needs_no_faucet_and_the_privilege_ends_by_itself() {
    let mut c = Chain::new(3, DAY_MS);
    let starters: Vec<_> = (0..3).map(|i| key(1, i)).collect();
    let mut saved = false;
    let mut days = 0;
    while minted(&c) < START_ENDS {
        days += 1;
        let at = minted(&c) / MICRO_PER_BHRAM;
        assert!(days < 200, "minting stands still at {at} BHRAM");
        let before = c.ledger.supply();
        let min = min_bond(before.minted);
        let bonds: Vec<u64> = starters.iter().map(|v| bond_of(&c, v)).collect();
        let r = day(&mut c);
        // Equal weight, whatever each has saved.
        let w: Vec<u64> = set(&c).members().iter().map(|m| m.weight).collect();
        if minted(&c) < START_ENDS {
            assert_eq!(w.len(), 3);
            assert!(w.iter().all(|x| *x == w[0]), "{w:?}");
        }
        let Some(e) = r.epoch else { continue };
        let paid: u64 = e.payouts.iter().map(|p| p.note.value.micro()).sum();
        let bonded: u64 = starters.iter().map(|v| bond_of(&c, v)).sum::<u64>();
        assert_eq!(paid + bonded - bonds.iter().sum::<u64>(), e.issued);
        for (v, old) in starters.iter().zip(&bonds) {
            // Earnings fill the bond to the minimum of that epoch, and
            // not further.
            assert!(bond_of(&c, v) <= min.max(*old));
            saved |= bond_of(&c, v) == 100 * MICRO_PER_BHRAM;
        }
        // Three of seven parts are open, less the unearned duty share, on
        // every day: also right after the minimum rose, when nobody has
        // it yet. (Once that day paid nothing, and so did all after it.)
        let part = (u128::from(e.pool) * 3 / 7) as u64;
        assert_eq!(e.issued, (part - part / 5) / 3 * 3, "{e:?}");
    }
    assert!(saved);
    // Now 1000 are needed and they have 100. They keep their seats for a
    // week, and after it because nobody has more: never an empty set.
    for _ in 0..12 {
        day(&mut c);
        let s = set(&c);
        assert_eq!(s.members().len(), 3);
        assert!(s
            .members()
            .iter()
            .all(|m| m.weight == 100 * MICRO_PER_BHRAM));
    }
    // One puts up the full bond: weight by bond, no more equality.
    let owner = key(2, 0);
    let tx = c.bond(&owner, &starters[0], bhram(900));
    c.block(MIN_BLOCK_MS, &[tx]);
    for _ in 0..3 {
        day(&mut c);
    }
    let s = set(&c);
    let full = s.get(&starters[0].commit()).unwrap().weight;
    assert_eq!(full, 1_000 * MICRO_PER_BHRAM);
}

/// Newcomers with real money during the start.
#[test]
fn silent_newcomers_cannot_stop_the_start() {
    let mut c = Chain::new(3, 3600 * 1000);
    let news: Vec<(Arc<KeyPair>, Arc<KeyPair>, u64)> = [1_000, 1_000, 900, 100, 100]
        .iter()
        .enumerate()
        .map(|(i, n)| (key(4, i as u8), key(5, i as u8), *n))
        .collect();
    let rich = key(6, 0);
    c.fund(&rich, 1);
    let free = c.bond(&rich, &key(5, 9), amt(1));
    assert_eq!(c.why(&free), Error::TooSmall, "no seats for nothing");
    for (w, v, n) in &news {
        c.fund(w, 10);
        let tx = c.pay(&rich, w, MIN_FEE_MICRO);
        c.block(MIN_BLOCK_MS, &[tx]);
        let tx = c.bond(w, v, bhram(*n));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v.clone());
    }
    for (_, v, _) in &news {
        c.until_seated(v);
    }
    let s = set(&c);
    let w = |k: &KeyPair| s.get(&k.commit()).unwrap().weight;
    let old: u64 = (0..3).map(|i| w(&key(1, i))).sum();
    let new: u64 = news.iter().map(|x| w(&x.1)).sum();
    assert_eq!(new, 3_100 * MICRO_PER_BHRAM);
    // L2 of docs/reviews/ATTACK-LEDGER.md: the starters go on alone.
    assert!(old >= s.quorum() && new < s.quorum());
    assert_eq!(w(&key(1, 0)), w(&key(1, 1)));
    // A bond counts for what it is: the largest newcomers may well weigh
    // less than a starter, but never less than they paid for.
    assert_eq!(w(&news[0].1), 1_000 * MICRO_PER_BHRAM);
    c.silent = news.iter().map(|x| x.1.commit()).collect();
    let before = c.ledger.epoch();
    c.until_epoch(before + 2);
    // Test coins do not shorten the start: 100 and five times 1000 came
    // from the faucet, and none of them counts as minted.
    let s = c.ledger.supply();
    assert_eq!(s.issued - s.minted, 5_100 * MICRO_PER_BHRAM);
}

/// The minimum rises from 100 to 1000. Eight have it, two do not.
#[test]
fn who_misses_the_new_minimum_leaves_after_a_week_without_loss() {
    let mut c = Chain::new(1, DAY_MS);
    let rich = key(6, 0);
    c.fund(&rich, 1);
    let news: Vec<_> = (0..10u8).map(|i| (key(4, i), key(5, i))).collect();
    for (i, (w, v)) in news.iter().enumerate() {
        c.fund(w, 10);
        let tx = c.pay(&rich, w, MIN_FEE_MICRO);
        c.block(MIN_BLOCK_MS, &[tx]);
        let n = if i < 8 { 1_000 } else { 100 };
        let tx = c.bond(w, v, bhram(n));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v.clone());
    }
    c.until_chains_begin();
    for _ in 0..6 {
        day(&mut c);
    }
    assert!(c.seated(&news[9].1) && minted(&c) < START_ENDS);
    while minted(&c) < START_ENDS {
        day(&mut c);
    }
    // The block that reaches the million opens the first epoch after the
    // start: starters are ordinary now, small bonds have a week.
    let raised = c.ledger.time_ms();
    let starter = key(1, 0);
    let mut last_seen = 0;
    for _ in 0..12 {
        let s = set(&c);
        assert_eq!(
            s.get(&news[0].1.commit()).unwrap().weight,
            bhram(1000).micro()
        );
        assert!(s.members().len() >= 8);
        if c.seated(&news[8].1) {
            last_seen = c.ledger.time_ms() - raised;
            assert!(c.seated(&news[9].1));
        } else {
            assert!(!c.seated(&news[9].1) && !c.seated(&starter));
        }
        day(&mut c);
    }
    assert!(
        // Two days more than the week: lists are made two epochs ahead.
        (7 * DAY_MS..=9 * DAY_MS).contains(&last_seen),
        "{last_seen}"
    );
    assert_eq!(bond_of(&c, &news[8].1), bhram(100).micro(), "nothing lost");
    // Coming back takes the full minimum; so does joining.
    let tx = c.bond(&news[8].0, &news[8].1, bhram(1));
    assert_eq!(c.why(&tx), Error::TooSmall);
    let tx = c.bond(&news[8].0, &news[8].1, bhram(900 - 1));
    assert_eq!(c.why(&tx), Error::TooSmall);
}

/// Ten validators with 1000 each are warned a year ahead that 10,000 will
/// be asked for, and do nothing. The chain goes on: blocks, votes, fees
/// and everybody's payments. New coins stop until bonds are topped up.
#[test]
fn nobody_tops_up_and_the_chain_goes_on() {
    let ten_million = 10_000_000 * MICRO_PER_BHRAM;
    let mut c = Chain::new(1, DAY_MS);
    let rich = key(6, 0);
    c.fund(&rich, 10);
    let all: Vec<_> = (0..10u8).map(|i| (key(4, i), key(5, i))).collect();
    for (w, v) in &all {
        c.fund(w, 10);
        let tx = c.pay(&rich, w, MIN_FEE_MICRO);
        c.block(MIN_BLOCK_MS, &[tx]);
        let tx = c.bond(w, v, bhram(1_000));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v.clone());
    }
    c.until_chains_begin();
    let of = |c: &Chain, k: &KeyPair| {
        let all = c.ledger.bond_outlook();
        *all.iter().find(|o| o.id == k.commit()).unwrap()
    };
    // A starter is told about the end of the start, the others about
    // nothing below the bond they have.
    let o = of(&c, &key(1, 0));
    assert_eq!((o.minimum, o.short), (0, 0));
    let next = o.next.unwrap();
    assert_eq!(
        (next.at_minted, next.minimum),
        (START_ENDS, bhram(1_000).micro())
    );
    assert_eq!(o.next_short, next.minimum - o.bond);
    let o = of(&c, &all[0].1);
    assert_eq!((o.short, o.next_short), (0, 0));

    while minted(&c) < START_ENDS {
        day(&mut c);
    }
    let o = of(&c, &all[0].1);
    let next = o.next.unwrap();
    assert_eq!(
        (next.at_minted, next.minimum),
        (ten_million, bhram(10_000).micro())
    );
    assert_eq!(o.next_short, bhram(9_000).micro());
    assert_eq!((o.short, o.counts_until_ms), (0, None));
    while minted(&c) < ten_million {
        c.blocks.drain(..c.blocks.len() - 1);
        day(&mut c);
    }
    let raised = c.ledger.time_ms();
    let about = next.about_ms.unwrap();
    assert!(raised.abs_diff(about) <= 2 * DAY_MS, "{raised} {about}");
    assert!(next.earliest_ms < raised);
    let o = of(&c, &all[0].1);
    assert_eq!(o.short, bhram(9_000).micro());
    assert_eq!(o.counts_until_ms, Some(raised + RAISE_GRACE_MS));
    assert_eq!(o.next, None, "there is no higher level");

    // A week in which everything is as before.
    for _ in 0..6 {
        assert!(day(&mut c).epoch.unwrap().issued > 0);
        assert!(set(&c).members().len() >= 10);
    }
    for _ in 0..5 {
        day(&mut c);
    }
    // Then the seven largest bonds decide, nothing new is minted, and
    // everybody still pays whom they like.
    assert_eq!(of(&c, &all[0].1).counts_until_ms, None);
    let before = minted(&c);
    for _ in 0..30 {
        let tx = c.pay(&rich, &key(7, 0), MICRO_PER_BHRAM);
        let r = c.block(DAY_MS, &[tx]);
        assert_eq!(r.epoch.unwrap().issued, 0);
        assert_eq!(set(&c).members().len(), FULL_PAYOUT_MIN_VALIDATORS);
    }
    assert_eq!(minted(&c), before);
    assert_eq!(c.balance(&key(7, 0)), 30 * MICRO_PER_BHRAM);

    // Two of those without a seat top up from what they earned, and enter a
    // new voting key, for a seat once lost is not had again with the old
    // one: they are back, and two sevenths of the pool are paid again.
    let out: Vec<_> = all.iter().filter(|(_, v)| !c.seated(v)).take(2).collect();
    assert_eq!(out.len(), 2);
    let more: Vec<_> = out
        .iter()
        .map(|(w, v)| c.bond(w, v, bhram(9_000)))
        .collect();
    c.block(DAY_MS, &more);
    for _ in 0..4 {
        day(&mut c);
    }
    assert!(!out.iter().any(|(_, v)| c.seated(v)));
    let new: Vec<_> = (0..2u8).map(|i| key(8, i)).collect();
    let turn: Vec<_> = out
        .iter()
        .zip(&new)
        .map(|((w, v), k)| {
            let p = Payload::RotateKey {
                validator: v.commit(),
                new_validator: k.commit(),
                chain: c.chain_for(k),
            };
            c.act(w, p, &[], &[k])
        })
        .collect();
    c.block(DAY_MS, &turn);
    c.signers.extend(new.iter().cloned());
    // Until their leader chains begin.
    let mut days = 0;
    while !new.iter().all(|k| c.seated(k)) {
        day(&mut c);
        days += 1;
        assert!(days < 110, "no seat with a new key");
    }
    let e = day(&mut c).epoch.unwrap();
    let part = emission::open_part(e.pool, 2);
    // An equal part for each seat; what does not divide is not issued.
    let seats = set(&c).members().len() as u64;
    assert_eq!(e.issued, (part - share(part, POOL_DUTY_BPS)) / seats * seats);
}
