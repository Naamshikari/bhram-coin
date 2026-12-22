//! Claim 9: payees inside a circle and any number of liars.
use offline_lab::law::*;
use offline_lab::rng::Rng;
use offline_lab::settle::*;
use std::collections::BTreeSet;

const BOND: u64 = 1_000_000;

/// Shops as bits; payments of one note, each to another shop.
fn payment(to: u32, bits: u32) -> Paid {
    Paid {
        to,
        heard: (0..32).filter(|s| bits >> s & 1 == 1).collect(),
    }
}
fn budget(n: u32, a: u32) -> u64 {
    let units = safe_lock(n, a);
    if units.is_finite() {
        (units * BOND as f64) as u64
    } else {
        u64::MAX / 1_000_000 // nothing to insure
    }
}

#[test]
fn table_for_the_document() {
    println!("lock per bond of one shop, by circle and echoes asked for");
    for n in [5, 7, 9, 12] {
        let line: Vec<String> = (n / 2 + 1..=n)
            .map(|a| format!("{a}: {:.2}", safe_lock(n, a)))
            .collect();
        println!("circle of {n:>2} | {}", line.join(", "));
    }
    assert!((safe_lock(12, 8) - 1.75).abs() < 1e-9);
    assert!((safe_lock(12, 10) - 4.5).abs() < 1e-9);
    assert!((safe_lock(12, 11) - 10.0).abs() < 1e-9);
    assert!(safe_lock(12, 12).is_infinite());
}

/// Every behaviour of circles up to 5: each shop echoes any set of the
/// payments. Locked is exactly the budget. No payee who held `a` echoes
/// and echoed once is short, and the crooks together never gain.
#[test]
fn every_small_circle_any_liars() {
    let mut cases = 0u64;
    for n in 2..=5u32 {
        for pays in 2..=n.min(4) {
            for a in n / 2 + 1..=n {
                let value = budget(n, a);
                // Payee i is shop i.
                let all = 1u64 << (n * pays);
                for code in 0..all {
                    let list: Vec<Paid> = (0..pays)
                        .map(|p| payment(p, (code >> (p * n)) as u32 & ((1 << n) - 1)))
                        .collect();
                    cases += 1;
                    let out = close(&[(value, list)], a, BOND);
                    assert!(out.short.is_empty(), "n {n} a {a} code {code:b} {out:?}");
                    // What the honest payees get is what they sold. The rest
                    // belongs to the crooks, who put in note and bonds.
                    let given: u64 = out.paid.values().sum();
                    assert!(given <= value + out.liars.len() as u64 * BOND);
                }
            }
        }
    }
    println!("{cases} cases");
}

/// Many notes at once, larger circles, crooks who aim: they share the
/// honest shops out so that as many payees as possible are satisfied.
#[test]
fn many_notes_on_the_same_bonds() {
    let mut r = Rng(3);
    let (mut claims, mut full) = (0u64, 0u64);
    for _ in 0..60_000 {
        let n = 4 + r.below(12) as u32;
        let a = n / 2 + 1 + r.below((n - n / 2) as usize) as u32;
        let bad = r.below(n as usize) as u32; // shops 0 to bad - 1
        let count = 1 + r.below(6) as u64;
        let each = budget(n, a) / count;
        let mut notes = Vec::new();
        for _ in 0..count {
            // Not every crook need lie about every note.
            let liars: u32 = (0..bad).filter(|_| r.chance(0.8)).map(|s| 1 << s).sum();
            let mut free: Vec<u32> = (bad..n).collect();
            r.shuffle(&mut free);
            let mut list = Vec::new();
            while let Some(to) = free.pop() {
                let mut bits = liars | 1 << to;
                while bits.count_ones() < a {
                    match free.pop() {
                        Some(s) => bits |= 1 << s,
                        None => break,
                    }
                }
                list.push(payment(to, bits));
            }
            // A crook who did not lie may claim as well.
            for s in 0..bad {
                if liars >> s & 1 == 0 && r.chance(0.5) {
                    list.push(payment(s, liars | 1 << s));
                }
            }
            claims += list.iter().filter(|p| p.heard.len() >= a as usize).count() as u64;
            notes.push((each, list));
        }
        let out = close(&notes, a, BOND);
        assert!(out.short.is_empty(), "n {n} a {a} bad {bad} {out:?}");
        full += u64::from(out.rest < BOND / 100 && !out.liars.is_empty());
    }
    println!("{claims} claims, bonds used to the last hundredth {full} times");
    assert!(claims > 100_000 && full > 0);
}

/// It cannot be done with less: a tenth more locked, and the best number
/// of liars leaves somebody short. By Claim 3 this holds for every
/// protocol that lets a payee accept with `a` echoes.
#[test]
fn a_tenth_more_and_somebody_is_short() {
    for n in 3..=16u32 {
        for a in n / 2 + 1..n {
            let units = safe_lock(n, a);
            let value = (units * 1.1 * BOND as f64) as u64;
            let mut hurt = false;
            for p in 1..n {
                let k = most_payees(n, a, p, true).unwrap_or(0);
                let own = if p < a { a - p } else { 1 };
                let list: Vec<Paid> = (0..k)
                    .map(|i| {
                        let mut bits = (1u32 << p) - 1;
                        (0..own).for_each(|x| bits |= 1 << (p + i * own + x));
                        payment(p + i * own, bits)
                    })
                    .collect();
                hurt |= !close(&[(value, list)], a, BOND).short.is_empty();
            }
            assert!(hurt, "circle of {n}, {a} echoes: {units} is not tight");
        }
    }
}

/// A shop outside the circle has no such protection: once the liars alone
/// reach `a`, there is no limit on payees outside.
#[test]
fn outside_there_is_no_bound() {
    assert_eq!(most_payees(12, 8, 7, false), Some(5));
    assert_eq!(most_payees(12, 8, 8, false), None);
    let heard: BTreeSet<u32> = (0..8).collect();
    for victim in 100..1_000 {
        let p = Paid {
            to: victim,
            heard: heard.clone(),
        };
        assert!(holds(12, 1, p.heard.len() as u32, 2));
    }
}

/// Circles drawn by the chain: chance that a thief has enough shops in it.
#[test]
fn drawn_circles() {
    println!("chance per draw | 4 of 12: a second copy | 8 of 12: no limit outside");
    for all in [36, 100, 300] {
        for part in [0.05, 0.1, 0.2, 0.33] {
            let bad = (f64::from(all) * part).round() as u32;
            println!(
                "{bad:>3} of {all:>3} | {:>9.2e} | {:>9.2e}",
                drawn(all, bad, 12, 4),
                drawn(all, bad, 12, 8)
            );
        }
    }
    // Against counting: 200,000 real draws.
    let mut r = Rng(9);
    let mut hits = 0;
    for _ in 0..200_000 {
        let mut shops: Vec<u32> = (0..36).collect();
        r.shuffle(&mut shops);
        hits += u32::from(shops.iter().take(12).filter(|s| **s < 7).count() >= 4);
    }
    let seen = f64::from(hits) / 200_000.0;
    let want = drawn(36, 7, 12, 4);
    assert!((seen / want - 1.0).abs() < 0.05, "{seen} {want}");
    assert!((drawn(20, 5, 12, 0) - 1.0).abs() < 1e-9);
}
