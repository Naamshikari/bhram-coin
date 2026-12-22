//! Claims 2 to 6 against the settlement rule itself, every case of small
//! circles.
use offline_lab::law::*;
use offline_lab::rng::Rng;
use offline_lab::settle::*;
use std::collections::BTreeSet;

const VALUE: u64 = 100;

fn terms() -> Vec<Terms> {
    let mut all = vec![Terms::NOTE_ONLY];
    all.extend((1..=5).map(Terms::deposit));
    all
}

/// Calls `f(liars, report)` for every way a circle of `n` can behave when
/// `pays` payments of one note are about. `report[shop]` is the set of
/// payments the chain sees an echo of, as bits. The first `liars` shops
/// report anything; the others none or one.
fn every_circle(n: u32, pays: u32, mut f: impl FnMut(u32, &[u32])) {
    for liars in 0..=n {
        let radix: Vec<u32> = (0..n)
            .map(|i| if i < liars { 1 << pays } else { pays + 1 })
            .collect();
        let mut at = vec![0u32; n as usize];
        'all: loop {
            let report: Vec<u32> = at
                .iter()
                .enumerate()
                .map(|(i, d)| match (i as u32) < liars {
                    true => *d,
                    false if *d == 0 => 0,
                    false => 1 << (d - 1),
                })
                .collect();
            f(liars, &report);
            for (d, r) in at.iter_mut().zip(&radix) {
                *d += 1;
                if *d < *r {
                    continue 'all;
                }
                *d = 0;
            }
            break;
        }
    }
}
fn chain(n: u32, pays: u32, terms: Terms, report: &[u32]) -> Outcome {
    let lock = Lock {
        n,
        value: VALUE,
        terms,
    };
    let orders: BTreeSet<u32> = (0..pays).collect();
    let mut echoes = BTreeSet::new();
    for (shop, bits) in report.iter().enumerate() {
        for p in 0..pays {
            if bits >> p & 1 == 1 {
                echoes.insert((shop as u32, p));
            }
        }
    }
    let out = settle(&lock, &orders, &echoes);
    let all = out.paid.values().sum::<u64>() + out.fined + out.returned;
    assert_eq!(all, u64::from(terms.locked()) * VALUE, "money appeared");
    out
}

/// Claims 2 and 4 with signed echoes: whatever a payee holds, the chain
/// sees. No other limit on liars.
#[test]
fn signed_echoes_every_small_circle() {
    let mut cases = 0u64;
    for (n, pays) in [(1, 3), (2, 3), (3, 3), (4, 3), (5, 3), (3, 4), (4, 4)] {
        for t in terms() {
            every_circle(n, pays, |_, report| {
                cases += 1;
                let out = chain(n, pays, t, report);
                let mut sold = 0;
                let mut names = 0;
                for p in 0..pays {
                    let mine: Vec<&u32> = report.iter().filter(|b| *b >> p & 1 == 1).collect();
                    let a = mine.len() as u32;
                    let s = mine.iter().filter(|b| b.count_ones() > 1).count() as u32;
                    if t.m() == 1 && !out.paid.contains_key(&p) {
                        // Claim 7: enough liars are proven to pay for him.
                        assert!(s >= proven_liars(n, a), "{n} {t:?} {report:?}");
                    }
                    if holds(n, t.m(), a, s) {
                        assert_eq!(out.paid.get(&p), Some(&VALUE), "{n} {t:?} {report:?}");
                        sold += VALUE;
                    } else {
                        // Not a careful shop; count it as the thief's name.
                        names += out.paid.get(&p).copied().unwrap_or(0);
                    }
                }
                let net =
                    (sold + names) as i64 - i64::from(t.locked()) * VALUE as i64;
                let best = -i64::from(t.lost) * VALUE as i64;
                assert!(net <= best, "{n} {t:?} {report:?}");
            });
        }
    }
    println!("{cases} cases, no careful payee short, best result of a thief: minus one note");
}

/// The hole found by the worker of bhram-offline, step by step: seven
/// shops, no deposit, five codes, two of them from liars who deny them.
#[test]
fn liars_can_deny_codes() {
    // Shops 0 and 1 lie. They sent codes to payee 0 and report payee 1,
    // as do the two shops payee 0 could not hear.
    let report = [0b10, 0b10, 0b01, 0b01, 0b01, 0b10, 0b10];
    let out = chain(7, 2, Terms::NOTE_ONLY, &report);
    assert!(holds(7, 1, 5, 2), "the law for signatures says yes");
    assert_eq!(out.paid.get(&0), None, "and he gets nothing");
    // The law for codes refuses five and asks for six.
    assert!(!holds_mixed(7, 1, 5, 2, 5));
    assert!(holds_mixed(7, 1, 6, 2, 6));
    // Signed echoes: he shows the two denied ones, both count for nobody.
    let shown = [0b11, 0b11, 0b01, 0b01, 0b01, 0b10, 0b10];
    let out = chain(7, 2, Terms::NOTE_ONLY, &shown);
    assert_eq!(out.paid.get(&0), Some(&VALUE));
}

/// Every small circle with codes: each liar gave every payee a code and
/// reports whatever hurts. `signed` of the liars were asked for a
/// signature by the payee we look at.
#[test]
fn codes_every_small_circle() {
    let (mut cases, mut needs_it) = (0u64, false);
    for (n, pays) in [(1, 3), (2, 3), (3, 3), (4, 3), (5, 3)] {
        for t in terms() {
            every_circle(n, pays, |liars, report| {
                for signed in 0..=liars {
                    // Payee 0 shows what he has signed.
                    let mut seen = report.to_vec();
                    for bits in seen.iter_mut().take(signed as usize) {
                        *bits |= 1;
                    }
                    let honest = report
                        .iter()
                        .skip(liars as usize)
                        .filter(|b| **b == 1)
                        .count() as u32;
                    let (a, codes) = (honest + liars, honest + liars - signed);
                    let paid = chain(n, pays, t, &seen).paid.contains_key(&0);
                    cases += 1;
                    if holds_mixed(n, t.m(), a, liars, codes) {
                        assert!(paid, "{n} {t:?} {report:?} signed {signed}");
                    } else if holds(n, t.m(), a, liars) && !paid {
                        needs_it = true;
                    }
                }
            });
        }
    }
    assert!(needs_it, "the extra term is not needed after all");
    println!("{cases} cases with codes, no careful payee short");
}

/// Larger circles by chance, with liars who echo as many as they like.
#[test]
fn larger_circles_by_chance() {
    let mut r = Rng(1);
    let mut careful = 0;
    for _ in 0..200_000 {
        let n = 6 + r.below(35) as u32;
        let pays = 2 + r.below(6) as u32;
        let t = terms()[r.below(6)];
        let liars = r.below(n as usize + 1) as u32;
        let silent = r.unit();
        let report: Vec<u32> = (0..n)
            .map(|i| {
                if i < liars {
                    (r.next_u64() as u32) & ((1 << pays) - 1)
                } else if r.chance(silent) {
                    0
                } else {
                    1 << r.below(pays as usize)
                }
            })
            .collect();
        let out = chain(n, pays, t, &report);
        for p in 0..pays {
            let mine: Vec<&u32> = report.iter().filter(|b| *b >> p & 1 == 1).collect();
            let s = mine.iter().filter(|b| b.count_ones() > 1).count() as u32;
            if holds(n, t.m(), mine.len() as u32, s) {
                careful += 1;
                assert_eq!(out.paid.get(&p), Some(&VALUE));
            }
        }
    }
    assert!(careful > 20_000);
}

/// Claim 3 by construction: where the law fails, a thief with that many
/// liars makes more payees hold the same echoes than the lock can pay.
#[test]
fn where_the_law_fails_somebody_can_lose() {
    for n in 1..=12u32 {
        for t in terms() {
            for s in 0..n {
                for a in s + 1..=n {
                    if holds(n, t.m(), a, s) {
                        continue;
                    }
                    let group = a - s;
                    let pays = (n - s) / group;
                    assert!(pays > t.m());
                    let report: Vec<u32> = (0..n)
                        .map(|i| match i.checked_sub(s) {
                            None => (1 << pays) - 1,
                            Some(k) if k / group < pays => 1 << (k / group),
                            Some(_) => 0,
                        })
                        .collect();
                    let out = chain(n, pays, t, &report);
                    assert_eq!(out.paid.len() as u32, t.m());
                    assert!((out.paid.len() as u32) < pays, "nobody lost");
                }
            }
        }
    }
}

/// Closing and restored phones: if `clear` shops say "not by me" and `s`
/// of them lie, nobody can hold enough echoes for the law.
#[test]
fn enough_denials_exclude_a_hidden_payment() {
    for n in 1..=30 {
        for m in 1..=6 {
            for s in 0..n {
                let c = clear(n, m, s);
                if c > n {
                    continue; // this circle must wait for the deadline
                }
                let possible = n - c + s;
                assert!(!holds(n, m, possible, 0), "{n} {m} {s}");
                assert!(holds(n, m, possible + 1, 0), "one denial too many");
            }
        }
    }
}

/// The hole in the first version: the payer picked the list, and a payee
/// took one in five of those he heard for a possible liar. Three crooked
/// shops and one victim make a list of four; ten victims who cannot hear
/// each other all see a perfect payment.
#[test]
fn a_thief_who_picks_the_list_picks_the_liars() {
    let guess = |others: u32| others.div_ceil(5);
    let (n, victims) = (4, 10);
    // Victim 0 is on the list as shop 3, the others are not.
    let mut report = vec![(1u32 << victims) - 1; 3];
    report.push(1);
    for v in 0..victims {
        let own = v == 0;
        assert!(covered(n, 1, own, 3, guess(3)), "victim {v} says no");
    }
    let out = chain(n, victims, Terms::NOTE_ONLY, &report);
    assert_eq!(out.paid.len(), 1, "one is paid, nine are not");
    // A circle formed by its members has a fixed number of liars it can
    // stand; three crooked shops in it are more than `s`, and a stranger's
    // circle is not taken at all.
    assert!(!covered(n, 1, false, 3, 2));
}

/// Claim 7, and why only liars may pay. Four of twelve lie and, with the
/// help of what honest shops echo in good faith, make two payments of
/// every note look covered, both to friends. The second friend is not
/// paid by the note and asks the circle's bonds.
#[test]
fn crooks_inside_cannot_reach_honest_bonds() {
    let a = needed(12, 1, 2).unwrap_or(0);
    assert_eq!(a, 8);
    // Shops 0 to 3 lie, 4 to 7 heard the first friend, 8 to 11 the other.
    let mut report = vec![0b11; 4];
    report.extend([0b01; 4]);
    report.extend([0b10; 4]);
    for p in 0..2 {
        let seen = report.iter().filter(|b| *b >> p & 1 == 1).count() as u32;
        assert!(covered(12, 1, false, seen, 2), "friend {p}");
    }
    let out = chain(12, 2, Terms::NOTE_ONLY, &report);
    assert_eq!((out.paid.len(), out.liars.len()), (1, 4));
    // If all twelve bonds stood behind the note, the crooks would lose 4
    // and draw up to 12. With the bonds of the proven liars they lose 4
    // and draw at most 4.
    let behind = proven_liars(12, a);
    assert_eq!(behind, 4);
    assert!(behind as usize <= out.liars.len());
}
