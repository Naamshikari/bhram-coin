//! Game 3, measured. The adversary sees everything public about two notes
//! (records, requests, taps, the bond ids on chain) and guesses whether
//! one bond made both. Several distinguishers are tried, including one
//! that knows exactly how `s` would be extracted; each must stay within
//! 5% of chance. A second experiment models timing: the first notes
//! after a bond joins the tree.
mod common;
use bhram_core::encoding::Encode;
use bhram_selfname::hash;
use bhram_selfname::note::{bit, challenge, NoteRecord, Request, Tap, PAIRS};
use common::*;

struct Seen {
    record: NoteRecord,
    req: Request,
    tap: Tap,
    c: u128,
}

fn note(w: &mut World, p: &mut Wallet, slot: u32) -> Seen {
    let record = w.arm(p, COIN, slot);
    let req = w.request(who(1));
    let tap = p.pay(&record.id(), &req).unwrap();
    let c = challenge(&record, &req);
    Seen {
        record,
        req,
        tap,
        c,
    }
}

/// Two notes and the ids of two bonds: does it hold that one bond made both?
type Distinguisher = fn(&Seen, &Seen, &[[u8; 32]; 2]) -> bool;

/// Scores in [0, 1]; above one half means "same bond".
fn distinguishers() -> Vec<(&'static str, Distinguisher)> {
    vec![
        ("tags share more bits than half", |a, b, _| {
            let same: u32 = a
                .record
                .tag
                .iter()
                .zip(&b.record.tag)
                .map(|(x, y)| (!(x ^ y)).count_ones())
                .sum();
            same > 128
        }),
        ("revealed values differ by little", |a, b, _| {
            let mut small = 0;
            for i in 0..PAIRS {
                let d = hash::sub(&a.tap.opening.revealed[i], &b.tap.opening.revealed[i]);
                small += d.chunks(2).filter(|l| l[1] < 0x80).count();
            }
            small > PAIRS * 8
        }),
        (
            "extraction across notes gives a bond on chain",
            |a, b, bonds| {
                (0..PAIRS).any(|i| {
                    if bit(a.c, i) == bit(b.c, i) {
                        return false;
                    }
                    let (x, y) = (&a.tap.opening.revealed[i], &b.tap.opening.revealed[i]);
                    let s = if bit(a.c, i) == 1 {
                        hash::sub(x, y)
                    } else {
                        hash::sub(y, x)
                    };
                    bonds.contains(&hash::bond_id(&s))
                })
            },
        ),
        ("tap keys look alike", |a, b, _| {
            let x = a.tap.keys.to_bytes();
            let y = b.tap.keys.to_bytes();
            x.iter().zip(&y).filter(|(p, q)| p == q).count() * 256 > x.len()
        }),
        (
            "R and the bond id agree in their first byte",
            |a, b, bonds| (a.record.r[0] ^ b.record.r[0]) == (bonds[0][0] ^ bonds[1][0]) & 1,
        ),
    ]
}

#[test]
fn notes_of_one_bond_cannot_be_told_from_notes_of_two() {
    let trials: u32 = std::env::var("TRIALS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(1000);
    let mut w = World::new(99);
    w.new_keys = true;
    let ds = distinguishers();
    let mut right = vec![0u32; ds.len()];
    for t in 0..trials {
        let mut a = w.bonded();
        let mut b = w.bonded();
        let bonds = [hash::bond_id(&a.s), hash::bond_id(&b.s)];
        let first = note(&mut w, &mut a, 0);
        let same = t % 2 == 0;
        let second = if same {
            note(&mut w, &mut a, 1)
        } else {
            note(&mut w, &mut b, 1)
        };
        let _ = &first.req;
        for (k, (_, d)) in ds.iter().enumerate() {
            if d(&first, &second, &bonds) == same {
                right[k] += 1;
            }
        }
        // Keep the ledger small: next epoch, fresh slots.
        w.pass(bhram_selfname::rules::EPOCH_MS);
    }
    let n = f64::from(trials);
    for ((name, _), r) in ds.iter().zip(right) {
        let adv = (f64::from(r) / n - 0.5).abs();
        let ci = 1.96 * (0.25 / n).sqrt();
        println!("{name}: advantage {:.3} (95% bound of noise {ci:.3})", adv);
        assert!(adv < 0.05, "{name}");
    }
}

/// Timing model. 200 bonds join the tree at random times over 30 days.
/// Careless owners arm their first note in the first hour after joining,
/// careful ones at a random time over the next day. The adversary knows
/// the joining times (public) and the arming time of a note (public), and
/// guesses the bond that joined last before it.
#[test]
fn timing_of_the_first_note_after_joining() {
    let mut r = Rng(5);
    let hour = 3_600_000u64;
    for (label, delay) in [("careless", hour), ("careful", 24 * hour)] {
        let (mut right, mut total) = (0u64, 0u64);
        let mut joins: Vec<u64> = (0..200).map(|_| r.below(30 * 24 * hour)).collect();
        joins.sort_unstable();
        for (k, j) in joins.iter().enumerate() {
            let armed = j + r.below(delay);
            let guess = joins.iter().rposition(|x| *x <= armed);
            right += u64::from(guess == Some(k));
            total += 1;
        }
        let rate = right as f64 / total as f64;
        println!(
            "{label}: the last bond to join is the right one {:.0}% of the time",
            rate * 100.0
        );
        if label == "careful" {
            // The wallet's rule: wait a random time of up to a day.
            assert!(rate < 0.30);
        }
    }
}

#[test]
fn sizes_and_times_of_a_tap() {
    let mut w = World::new(3);
    let mut p = w.bonded();
    let n = 200;
    let (mut pay, mut accept, mut claim) = (0f64, 0f64, 0f64);
    for i in 0..n {
        let record = w.arm(&mut p, COIN, (i % 2) as u32);
        let mut payee = bhram_selfname::wallet::Payee {
            key: who(1),
            into: who(1).0,
            store: bhram_selfname::wallet::MemStore::default(),
            synced_ms: w.now,
            flags: vec![],
            params: bhram_selfname::rules::Params::V1,
        };
        let mut anchor = Final::default();
        anchor.0.insert(record.id(), w.now);
        let req = payee.request(&record, w.now, w.rng.digest()).unwrap();
        let t = std::time::Instant::now();
        let tap = p.pay(&record.id(), &req).unwrap();
        pay += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        payee.accept(&record, &[], &tap, &anchor, w.now).unwrap();
        accept += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        w.claim(who(1), &record.id(), &req, &tap).unwrap();
        claim += t.elapsed().as_secs_f64();
        if i % 2 == 1 {
            w.pass(bhram_selfname::rules::EPOCH_MS);
        }
        if i == 0 {
            println!(
                "bytes: record {}, request {}, tap {}",
                record.to_bytes().len(),
                req.to_bytes().len(),
                tap.to_bytes().len()
            );
        }
    }
    let ms = |x: f64| x * 1000.0 / f64::from(n);
    println!(
        "per tap, wall time on this shared machine: pay {:.2} ms, accept {:.2} ms, claim {:.2} ms",
        ms(pay),
        ms(accept),
        ms(claim)
    );
}
