//! Honest people: restored phones (K3), and the kill criteria on small
//! runs, so that a change of the rules shows up in `cargo test`.
use offline_lab::attack::*;
use offline_lab::law::{clear, covered};
use offline_lab::rng::Rng;
use offline_lab::settle::*;
use offline_lab::world::*;
use std::collections::{BTreeMap, BTreeSet};

/// An honest owner pays parts of his money in a circle where everybody
/// hears only some of the others. Then his phone is restored from a
/// backup made before the first payment. It asks first. No part may ever
/// be paid twice so that both payees are covered.
#[test]
fn a_restored_phone_asks_first() {
    let (mut again, mut waits, mut broken) = (0, 0, 0);
    for seed in 0..3_000 {
        let mut r = Rng(seed);
        let n = 3 + r.below(12) as u32;
        let s = allowance(n as usize);
        let ear = r.between(0.3, 1.0);
        let parts = 6u32;
        // Books: shop -> part -> payment.
        let mut book: Vec<BTreeMap<u32, u32>> = vec![BTreeMap::new(); n as usize];
        let mut paid: BTreeSet<u32> = BTreeSet::new();
        let mut open: BTreeSet<u32> = BTreeSet::new();
        let call = |part: u32, id: u32, book: &mut Vec<BTreeMap<u32, u32>>, r: &mut Rng| {
            let own = r.below(n as usize);
            let mut others = 0;
            if book[own].get(&part).is_some_and(|x| *x != id) {
                return false;
            }
            book[own].insert(part, id);
            for (k, b) in book.iter_mut().enumerate() {
                if k != own && r.chance(ear) && *b.entry(part).or_insert(id) == id {
                    others += 1;
                }
            }
            covered(n, 1, true, others, s)
        };
        for part in 0..4 {
            if call(part, part, &mut book, &mut r) {
                paid.insert(part);
            } else {
                open.insert(part); // broke off, and nobody said "void"
            }
        }
        // Restored: the phone knows nothing of all this.
        for part in 0..parts {
            let mut free = 0;
            let mut taken = false;
            for b in &book {
                if r.chance(ear) {
                    match b.get(&part) {
                        None => free += 1,
                        Some(_) => taken = true,
                    }
                }
            }
            if taken || free < clear(n, 1, s) {
                waits += 1;
                continue;
            }
            again += 1;
            assert!(!paid.contains(&part), "{n} {part}: paid twice");
            broken += u32::from(open.contains(&part));
        }
    }
    assert!(again > 500, "the rule never lets anybody pay");
    // Left over: he may pay again what broke off unseen. That can cost him
    // a fine if the first payee shows his useless order.
    println!("restored: {again} parts used, {waits} waited, {broken} had broken off unseen");
}

/// K1 and K2: no careful shop short, no thief ahead, as long as no more
/// lie than the circle allows for.
#[test]
fn no_careful_shop_loses_and_no_thief_gains() {
    for (kind, radio) in [
        (Kind::Village, PHONES),
        (Kind::Market, PHONES),
        (Kind::City, PHONES),
        (Kind::City, WIFI),
    ] {
        let set = Setup {
            bond: 100.0,
            ..Setup::new(kind, radio)
        };
        for people in [1, 10, 50] {
            for d in [0, 1, 3] {
                for liars in 0..=1 {
                    let g = Gang {
                        people,
                        liars,
                        mute_warnings: true,
                        hours: set.hours,
                        planted: false,
                    };
                    let (_, worst) = raids(set, Rule::Echo(d), &g, 4);
                    assert!(worst.lost < 1e-9, "{kind:?} {people} {d} {liars}");
                    let best = if d == 0 { 0.0 } else { -1.0 };
                    assert!(worst.net <= best + 1e-9);
                }
            }
        }
    }
}

/// K4 to K6 on one day each. The city needs more than phones.
#[test]
fn enough_payments_go_through() {
    let run = |kind, radio, people| {
        let set = Setup {
            bond: 100.0,
            deposits: false,
            ..Setup::new(kind, radio)
        };
        let mut all = [Tally::default(); 3];
        for seed in 0..3 {
            for (a, b) in all.iter_mut().zip(day(set, people, &mut Rng(seed))) {
                a.add(&b);
            }
        }
        let mut sum = Tally::default();
        all.iter().for_each(|x| sum.add(x));
        let gap = all[2].share(all[2].ok()) - all[0].share(all[0].ok());
        (sum.share(sum.ok()), sum.share(sum.ageless), gap)
    };
    for (kind, radio, people, least) in [
        (Kind::Village, PHONES, 250, 70.0),
        (Kind::Market, PHONES, 400, 90.0),
        (Kind::City, WIFI, 400, 60.0),
    ] {
        let (ok, today, gap) = run(kind, radio, people);
        println!("{kind:?}: {ok:.0}%, today without ageing {today:.0}%, rich ahead by {gap:.0}");
        assert!(ok >= least && ok > today && gap <= 10.0);
    }
    let (ok, _, _) = run(Kind::City, PHONES, 400);
    assert!(
        ok < 60.0,
        "phones alone are enough now; update the document"
    );
}

/// Bonds never owe more than they are, even if a whole circle lies.
#[test]
fn a_circle_of_crooks_pays_for_itself() {
    for seed in 0..10 {
        let mut r = Rng(seed);
        let set = Setup {
            bond: 100.0,
            ..Setup::new(Kind::City, WIFI)
        };
        let w = World::new(set, &mut r);
        let (sold, due, lost) = crooked_circle(&w, 5.0, &mut r);
        assert!(sold > 0.0 && due <= 400.0 && lost < 1e-9);
    }
}

/// The lock of one note never pays out more than it holds.
#[test]
fn a_name_needs_no_echo_from_others() {
    let lock = Lock {
        n: 1,
        value: 7,
        terms: offline_lab::law::Terms::NOTE_ONLY,
    };
    let orders = BTreeSet::from([1, 2, 3]);
    // Only the named one echoes, and only his own payment.
    let out = settle(&lock, &orders, &BTreeSet::from([(0, 2)]));
    assert_eq!(out.paid, BTreeMap::from([(2, 7)]));
}

/// "Go on spending": a part wanders through a circle in which nobody
/// hears everybody, up to `s` shops lie, and any holder may be a cheat who
/// gives it to several people at once, at any later time, too. Whoever was
/// covered and has not passed it on owns it on the chain.
#[test]
fn a_part_can_be_passed_on() {
    let (mut covered_steps, mut cheats, mut longest) = (0, 0, 0);
    for seed in 0..20_000 {
        let mut r = Rng(seed);
        let n = 4 + r.below(12) as u32;
        let s = allowance(n as usize);
        let liars = r.below(s as usize + 1) as u32;
        let ear = r.between(0.4, 1.0);
        let mut orders: BTreeSet<Step> = BTreeSet::new();
        let mut echoes: BTreeSet<(u32, Step)> = BTreeSet::new();
        // Honest books: what a shop echoed at a step of a giver.
        let mut book: BTreeMap<(u32, u32, u32), Step> = BTreeMap::new();
        // Everybody who was covered at some time, and where he stands.
        let mut holders: Vec<(u32, u32)> = vec![(0, 0)];
        let mut gave: BTreeSet<u32> = BTreeSet::new();
        let mut next = 1;
        for _ in 0..1 + r.below(8) {
            let (hop, from) = holders[r.below(holders.len())];
            // A holder who gave before and gives again is a cheat.
            let copies = if r.chance(0.3) { 2 + r.below(3) } else { 1 };
            cheats += u32::from(copies > 1 || gave.contains(&from));
            let mut calls: Vec<(Step, u32)> = Vec::new();
            for _ in 0..copies {
                let step = Step {
                    hop,
                    from,
                    to: next,
                };
                next += 1;
                orders.insert(step);
                for shop in 0..n {
                    if r.chance(ear) {
                        calls.push((step, shop));
                    }
                }
            }
            gave.insert(from);
            r.shuffle(&mut calls);
            let mut got: BTreeMap<Step, u32> = BTreeMap::new();
            for (step, shop) in calls {
                let first = *book.entry((shop, hop, from)).or_insert(step);
                if shop < liars || first == step {
                    echoes.insert((shop, step));
                    *got.entry(step).or_default() += 1;
                }
            }
            for (step, a) in got {
                if covered(n, 1, false, a, s) {
                    covered_steps += 1;
                    holders.push((hop + 1, step.to));
                    longest = longest.max(hop + 1);
                }
            }
        }
        let (end, _) = owner(n, 0, &orders, &echoes);
        for (_, who) in holders.iter().skip(1) {
            if !gave.contains(who) {
                assert_eq!(end, *who, "seed {seed}: covered and not the owner");
            }
        }
    }
    assert!(covered_steps > 5_000 && cheats > 5_000 && longest >= 4);
    println!("{covered_steps} covered steps, {cheats} cheats, longest way {longest}");
}

/// Claims 9 and 10 in the simulated places: planted shops that every
/// victim hears. `raid` itself stops if more is sold than they allow.
/// With a drawn circle a tenth of the shops is not enough for a copy.
#[test]
fn planted_shops_stay_within_the_bounds() {
    for (kind, radio, drawn, tenth) in [
        (Kind::Village, PHONES, 0, 1),
        (Kind::Market, PHONES, 0, 1),
        (Kind::Market, PHONES, 100, 10),
        (Kind::City, WIFI, 0, 1),
        (Kind::City, WIFI, 36, 3),
    ] {
        let set = Setup {
            bond: 100.0,
            home_too: true,
            least: 5,
            drawn,
            ..Setup::new(kind, radio)
        };
        for liars in [0, tenth, 4, 8, 11] {
            let g = Gang {
                people: 10,
                liars,
                mute_warnings: true,
                hours: set.hours,
                planted: true,
            };
            let (_, worst) = raids(set, Rule::Echo(0), &g, 6);
            assert!(worst.bound.is_finite());
            if liars <= tenth {
                assert!(worst.net < 1e-9, "{kind:?} {drawn} {liars}: {worst:?}");
            }
        }
    }
}

/// The drawn circle must not cost honest people anything.
#[test]
fn a_drawn_circle_helps_the_city() {
    let set = Setup {
        bond: 100.0,
        deposits: false,
        home_too: true,
        least: 5,
        ..Setup::new(Kind::City, WIFI)
    };
    let run = |set| {
        let mut sum = Tally::default();
        for seed in 0..3 {
            day(set, 400, &mut Rng(seed))
                .iter()
                .for_each(|x| sum.add(x));
        }
        sum.share(sum.ok())
    };
    let (own, drawn) = (run(set), run(Setup { drawn: 36, ..set }));
    println!("circles of neighbours {own:.0}%, drawn {drawn:.0}%");
    assert!(drawn >= own && drawn >= 60.0);
}
