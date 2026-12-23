//! The pocket's bound, tried against everything crooks can do.
use bhram_core::encoding::{Decode, Encode};
use bhram_slip::pocket::*;
use bhram_slip::NoteTag;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn the_table_of_the_paper() {
    // Weight 3,000,001, so that just under a third is 1,000,000.
    for (percent, spendable) in [(60, 40), (50, 25), (40, 10)] {
        let total = 3_000_001;
        let needed = Bound::share(total, percent, 100).unwrap();
        let b = Bound::new(1_000_000, total, needed).unwrap();
        assert_eq!(b.cap() / 10_000, spendable);
        assert!(b.worst() <= b.cover());
    }
    assert!(
        Bound::new(100, 3, 1).is_ok(),
        "nobody of three may be crooked"
    );
    assert!(Bound::new(100, 4, 1).is_err());
    assert!(Bound::new(100, 9, 2).is_err());
    assert!(Bound::new(100, 9, 3).is_ok());
    assert!(Bound::new(100, 9, 10).is_err());
    assert!(Bound::new(100, 0, 0).is_err());
    assert_eq!(Bound::new(100, 9, 9).unwrap().cap(), 100);
    assert_eq!(Bound::share(10, 1, 0), None);
    assert_eq!(Bound::share(u64::MAX, 1, 1), Some(u64::MAX));
    assert_eq!(Bound::share(u64::MAX, 2, 1), None);
    let most = Bound::new(u64::MAX, u64::MAX, u64::MAX).unwrap();
    assert_eq!((most.cap(), most.worst()), (u64::MAX, u64::MAX));
}

/// Six equal members, one crooked, four payments of 0 to 2, every choice
/// of every honest member. Models BETTER.md C in the real functions.
#[test]
fn every_way_of_signing_stays_covered() {
    for needed in 2..=6u64 {
        let bound = Bound::new(5, 6, needed).unwrap();
        assert_eq!(bound.crooked(), 1);
        let (cap, mut worst) = (bound.cap(), 0u64);
        for code in 0..81u64 {
            let value: Vec<u64> = (0..4).map(|i| code / 3u64.pow(i) % 3).collect();
            let sets: Vec<u32> = (0..16)
                .filter(|s| {
                    (0..4)
                        .map(|i| u64::from(s >> i & 1) * value[i])
                        .sum::<u64>()
                        <= cap
                })
                .collect();
            let mut signed = BTreeSet::from([[0u64; 4]]);
            for _ in 0..5 {
                signed = signed
                    .iter()
                    .flat_map(|t| {
                        sets.iter().map(|s| {
                            let mut t = *t;
                            for (i, n) in t.iter_mut().enumerate() {
                                *n += u64::from(s >> i & 1);
                            }
                            t
                        })
                    })
                    .collect();
            }
            for t in signed {
                // The crooked member signs everything.
                let taken = (0..4)
                    .filter(|i| t[*i] + 1 >= needed)
                    .map(|i| value[i])
                    .sum::<u64>();
                worst = worst.max(taken);
            }
        }
        assert!(
            worst <= bound.worst() && bound.worst() <= 5,
            "{needed}: {worst}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20_000))]
    #[test]
    fn never_more_than_the_cover(cover in any::<u64>(), total in 1..=u64::MAX, part in any::<u64>()) {
        let needed = part % total + 1;
        match Bound::new(cover, total, needed) {
            Ok(b) => {
                prop_assert!(b.cap() <= cover && b.worst() <= cover);
                prop_assert!(u128::from(b.crooked()) * 3 < u128::from(total));
                prop_assert!((u128::from(b.crooked()) + 1) * 3 >= u128::from(total));
                // Exact: one unit more for each member would not be covered.
                let honest = u128::from(total - b.crooked());
                let sure = u128::from(needed - b.crooked());
                prop_assert!((u128::from(b.cap()) + 1) * honest > u128::from(cover) * sure);
            }
            Err(_) => prop_assert!(needed <= (total - 1) / 3),
        }
    }

    /// Random weights, crooks below a third, payments in any order to
    /// any members: the real member, payee and settlement functions.
    #[test]
    fn random_networks_stay_covered(
        weights in prop::collection::vec(1..100u64, 1..12),
        turn in any::<usize>(),
        percent in 34..=100u64,
        cover in 0..5_000u64,
        asks in prop::collection::vec((1..500u64, any::<u16>()), 1..60),
    ) {
        let total: u64 = weights.iter().sum();
        let needed = Bound::share(total, percent, 100).unwrap();
        prop_assume!(needed <= total);
        let Ok(bound) = Bound::new(cover, total, needed) else { return Ok(()) };
        // As many crooks as fit, beginning anywhere.
        let (mut bad, mut crooked) = (0, vec![false; weights.len()]);
        for n in 0..weights.len() {
            let i = (n + turn % weights.len()) % weights.len();
            if bad + weights[i] <= bound.crooked() {
                bad += weights[i];
                crooked[i] = true;
            }
        }
        let mut members = vec![Signed::new(&bound); weights.len()];
        let mut settled = Settlement::new(&bound);
        let mut accepted = 0;
        for (n, (value, reach)) in (0u32..).zip(asks) {
            let mut id = [0; 32];
            id[..4].copy_from_slice(&n.to_le_bytes());
            let id = PocketPaymentId(id);
            let mut votes = BTreeMap::new();
            for (i, m) in members.iter_mut().enumerate() {
                if crooked[i] || (reach >> i & 1 == 1 && m.ask(id, value)) {
                    votes.insert(i as u32, weights[i]);
                }
            }
            if enough(&bound, &votes) {
                accepted += value;
                prop_assert_eq!(settled.book(id, value), Ok(true));
                prop_assert_eq!(settled.book(id, value), Ok(false));
            }
        }
        prop_assert!(accepted <= bound.worst());
        prop_assert_eq!(settled.rest(), cover - accepted);
    }
}

#[test]
fn a_member_counts_every_payment_once() {
    let bound = Bound::new(100, 9, 9).unwrap();
    let mut m = Signed::new(&bound);
    let id = |i| PocketPaymentId([i; 32]);
    assert!(m.ask(id(1), 60));
    assert!(m.ask(id(1), 60));
    assert!(!m.ask(id(2), 41));
    assert!(m.ask(id(3), 40));
    assert!(!m.ask(id(4), 1));
    assert_eq!(m.report().count(), 2);
    assert!(!m.ask(id(1), 60));
}

#[test]
fn a_pocket_payment_is_the_owners() {
    let keys = PocketKeys::new(&[1; 32]);
    let terms = Terms {
        owner: *keys.root(),
        list: 7,
        bound: Bound::new(100, 9, 5).unwrap(),
        last_hour_ms: 1_000,
    };
    let p = PocketPayment::sign(&keys, terms.id(), 63, NoteTag([2; 32]), 5).unwrap();
    assert_eq!(p.check(&terms, 1_000), Ok(p.id()));
    assert!(p.check(&terms, 1_001).is_err());
    let bytes = p.to_bytes();
    assert_eq!((bytes.len(), PocketPayment::BYTES), (761, 761));
    assert_eq!(PocketPayment::from_bytes(&bytes).unwrap(), p);
    for i in (0..bytes.len()).step_by(7).chain(0..73) {
        let mut b = bytes.clone();
        b[i] ^= 1;
        let q = PocketPayment::from_bytes(&b).unwrap();
        assert!(q.check(&terms, 0).is_err(), "byte {i}");
    }
    assert!(PocketPayment::sign(&keys, terms.id(), 64, NoteTag([2; 32]), 5).is_err());
    let other = Terms { list: 8, ..terms };
    assert!(p.check(&other, 0).is_err());
    let nothing = PocketPayment::sign(&keys, terms.id(), 1, NoteTag([2; 32]), 0).unwrap();
    assert!(nothing.check(&terms, 0).is_err());
}

#[test]
fn a_pocket_is_open_for_three_days_at_most() {
    let terms = |last_hour_ms| Terms {
        owner: [1; 32],
        list: 7,
        bound: Bound::new(100, 9, 5).unwrap(),
        last_hour_ms,
    };
    assert!(terms(6).may_open(5));
    assert!(!terms(5).may_open(5));
    assert!(terms(5 + MAX_OPEN_MS).may_open(5));
    assert!(!terms(6 + MAX_OPEN_MS).may_open(5));
}

/// With one member less of weight, honest signers and honest reporters
/// could be strangers to each other; with this weight they cannot.
#[test]
fn quick_closing_forgets_nobody() {
    for total in 1..60u64 {
        for needed in 1..=total {
            let Ok(bound) = Bound::new(10, total, needed) else {
                continue;
            };
            let t = Terms {
                owner: [1; 32],
                list: 7,
                bound,
                last_hour_ms: 1,
            };
            let (b, honest) = (bound.crooked(), total - bound.crooked());
            let meets = |reports: u64| needed - b + reports.saturating_sub(b) > honest;
            match t.quick_close() {
                Some(w) => assert!(meets(w) && !meets(w - 1), "{total} {needed}"),
                None => assert!(!meets(total)),
            }
        }
    }
}
