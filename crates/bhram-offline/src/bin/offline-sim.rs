//! What copying an offline note earns and costs. Runs the real ledger
//! rules in memory; every line marked "ledger" is money that really
//! moved there, and is compared with the formula next to it.
//!
//! The gang's best plan is always the same: give k copies to real people
//! for goods, and as many copies as possible to its own names, to get
//! back everything that is paid to "harmed receivers".

#![allow(clippy::unwrap_used, clippy::panic)]

use bhram_core::params::MICRO_PER_BHRAM;
use bhram_offline::module;
use bhram_offline::params::{Decay, Params, MAX_LEAVES};
use bhram_offline::testbed::*;
use bhram_offline::{LotKind, Tier};

const KS: [u64; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 20, 50, 100, 200, 500, 750, 1000];

/// Outcome in micro-BHRAM.
#[derive(Clone, Copy)]
struct Outcome {
    gang: i128,
    /// What the real victims are still missing, together.
    victims_lost: i128,
}

/// The gang's gain with `k` real victims and `s` own names, by formula.
/// `s = None`: as many names as it takes to get all compensation.
fn formula(p: &Params, tier: Tier, value: u64, k: u64, s: Option<u64>) -> Outcome {
    let t = p.tier(tier);
    let v = i128::from(value);
    let (bond, penalty) = (
        v * i128::from(t.bond_ratio),
        v * i128::from(t.penalty_ratio),
    );
    let pot = v + bond - penalty;
    let k = i128::from(k);
    let (own, real) = match s {
        None => (pot, 0),
        Some(s) => {
            let n = i128::from(s) + k;
            let share = if n == 0 { 0 } else { (pot / n).min(v) };
            (share * i128::from(s), share * k)
        }
    };
    // One receiver is no copy: he is paid the note, the bond returns.
    if k + i128::from(s.unwrap_or(2)) <= 1 {
        return Outcome {
            gang: k * v - v,
            victims_lost: 0,
        };
    }
    Outcome {
        gang: k * v + own - v - bond,
        victims_lost: k * v - real,
    }
}

/// The same on the ledger. `late` of the real victims come online only
/// after the payout.
fn ledger(p: &Params, tier: Tier, value: u64, k: u64, s: u64, late: u64) -> Outcome {
    let mut w = World::new(*p);
    let thief = Phone::new(1, tier == Tier::Chip);
    let v = bhram_core::Amount::from_micro(value).unwrap();
    let bond = v.mul_div(p.tier(tier).bond_ratio, 1).unwrap();
    w.join(&thief, bond);
    w.fund(&thief.owner, v);
    w.wait(p.wallet_age_ms);
    let start = w.host.total();
    let note = w.issue(&thief, LotKind::Note, v, 1).unwrap();
    let from = chain_of(&note, &[], &[]);
    let name =
        |i: u64| bhram_core::OwnerCommit(bhram_core::hash::tagged_hash("sim", &[&i.to_le_bytes()]));
    let now = w.host.time_ms;
    let give = |w: &mut World, i: u64| {
        let hop = steal_sign(&thief, &from, &note, &note, 1, name(i), i, now);
        w.redeem(&note.id, &[hop], None).is_ok()
    };
    // The gang is online first.
    for i in 0..s {
        give(&mut w, 1_000_000 + i);
    }
    for i in 0..k - late {
        give(&mut w, i);
    }
    w.wait(7 * HOUR);
    for i in k - late..k {
        give(&mut w, i);
    }
    w.wait(72 * HOUR);
    assert_eq!(w.host.total(), start, "money appeared or vanished");
    let got = |i| i128::from(w.balance(&name(i)));
    let free = module::account(&w.host, &thief.owner)
        .unwrap()
        .unwrap()
        .free;
    let own: i128 = (0..s).map(|i| got(1_000_000 + i)).sum();
    let real: i128 = (0..k).map(got).sum();
    let goods = i128::from(k) * i128::from(value);
    Outcome {
        gang: goods + own + i128::from(free.micro()) - i128::from((value) + bond.micro()),
        victims_lost: goods - real,
    }
}

fn show(x: i128) -> String {
    let b = x as f64 / MICRO_PER_BHRAM as f64;
    format!("{b:+.0}")
}
fn first_profit(p: &Params, tier: Tier, names: bool) -> u64 {
    let v = p.tier(tier).limit;
    (1..=10_000)
        .find(|k| formula(p, tier, v, *k, if names { None } else { Some(0) }).gang > 0)
        .unwrap_or(0)
}

fn copies(p: &Params) {
    println!("GAIN OF THE GANG IN BHRAM, one note at its full limit");
    println!("(a) nobody of the gang asks for compensation; (b) the gang asks under");
    println!("unlimited own names; lost = what k real victims still miss under (b)\n");
    println!("     k | chip 100 (a) |      (b) |     lost | plain 25 (a) |      (b) |     lost");
    for k in KS {
        let f = |t: Tier, s| formula(p, t, p.tier(t).limit, k, s);
        let (ca, cb) = (f(Tier::Chip, Some(0)), f(Tier::Chip, None));
        let (pa, pb) = (f(Tier::Plain, Some(0)), f(Tier::Plain, None));
        println!(
            "{k:>6} | {:>12} | {:>8} | {:>8} | {:>12} | {:>8} | {:>8}",
            show(ca.gang),
            show(cb.gang),
            show(cb.victims_lost),
            show(pa.gang),
            show(pb.gang),
            show(pb.victims_lost)
        );
    }
    println!("\nLEDGER AGAINST FORMULA (real rules, real signatures)");
    for tier in [Tier::Chip, Tier::Plain] {
        let v = p.tier(tier).limit;
        for (k, s) in [
            (1, 0),
            (2, 0),
            (3, 0),
            (4, 0),
            (6, 0),
            (1, 30),
            (2, 30),
            (3, 30),
            (5, 30),
            (64, 30),
            (1000, 0),
            (20, 1000),
        ] {
            let real = ledger(p, tier, v, k, s, 0);
            // The ledger keeps at most MAX_LEAVES claims.
            let seen = (k + s).min(u64::from(MAX_LEAVES));
            let f = formula(p, tier, v, seen - s, Some(s));
            let extra = i128::from(k + s - seen) * i128::from(v);
            let want = f.gang + extra;
            let dust = (real.gang - want).abs();
            println!(
                "  {tier:?} k={k} names={s}: ledger {} formula {}",
                show(real.gang),
                show(want)
            );
            assert!(dust <= 2_000, "ledger and formula differ by {dust}");
        }
    }
}

/// Offline town: how many people can a thief reach before word gets
/// around? Shops meet each other at random and pass flags on; the first
/// meeting of two victims makes the proof.
fn town(shops: usize, visits_per_hour: u64, meetings_per_hour: u64, seed: u64) -> u64 {
    let mut x = seed | 1;
    let mut roll = |n: usize| {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
    };
    let (mut has, mut knows) = (vec![false; shops], vec![false; shops]);
    let mut k = 0;
    for second in 0..3_600u64 {
        if (second * visits_per_hour) % 3_600 < visits_per_hour {
            let s = roll(shops);
            if !knows[s] && !has[s] {
                has[s] = true;
                k += 1;
            }
        }
        let meetings = meetings_per_hour * shops as u64 / 2;
        let now = (second + 1) * meetings / 3_600 - second * meetings / 3_600;
        for _ in 0..now {
            let (a, b) = (roll(shops), roll(shops));
            if a != b && (knows[a] || knows[b] || (has[a] && has[b])) {
                (knows[a], knows[b]) = (true, true);
            }
        }
    }
    k
}

/// Best a thief can do who gets `rate` copies accepted an hour until
/// everybody he meets has the flag, `delay` minutes after the start, over
/// all note sizes: a smaller note may be passed for longer. Returns the
/// gain, the note and the number of victims.
fn best(p: &Params, tier: Tier, rate: u64, delay: u64, names: bool) -> (i128, u64, u64) {
    let limit = p.tier(tier).limit;
    let mut out = (i128::MIN, 0, 0);
    for value in (p.min_note..=limit).step_by(MICRO_PER_BHRAM as usize) {
        // Minutes in which the note may still be given.
        let minutes = (1..=p.tier(tier).zero_ms / 60_000)
            .take_while(|m| p.age_limit(tier, m * 60_000 - 1) >= value)
            .count() as u64;
        let k = rate * minutes.min(delay) / 60;
        let own = if names { None } else { Some(0) };
        let g = if k == 0 {
            // Nobody took it; he claims it back himself.
            0
        } else {
            formula(p, tier, value, k, own).gang
        };
        if g > out.0 {
            out = (g, value / MICRO_PER_BHRAM, k);
        }
    }
    out
}

fn where_it_pays(p: &Params) {
    const RATES: [u64; 9] = [1, 2, 4, 6, 10, 15, 20, 60, 300];
    println!("\nWHERE CHEATING PAYS: best gain of one note, the gang also asks for compensation");
    println!(
        "rate = accepted copies an hour, from one thief or a whole gang; flag = minutes until"
    );
    println!("the next victims refuse him. 0 = best is not to cheat.");
    for tier in [Tier::Chip, Tier::Plain] {
        let life = p.tier(tier).zero_ms / 60_000;
        println!("\n  {tier:?}, note lives {life} minutes");
        println!("  rate | flag 5 |     10 |     15 |     30 |     60 |    120 |  never");
        for r in RATES {
            let mut line = format!("  {r:>4}");
            for d in [5u64, 10, 15, 30, 60, 120, 100_000] {
                line += &format!(" | {:>6}", show(best(p, tier, r, d, true).0.max(0)));
            }
            println!("{line}");
        }
        let first = |names| {
            (1..2_000)
                .find(|r| best(p, tier, *r, 100_000, names).0 > 0)
                .unwrap_or(0)
        };
        println!(
            "  with no flag at all it pays from {} an hour (without own names from {})",
            first(true),
            first(false)
        );
        let k = p.tier(tier).penalty_ratio + 1;
        println!("  flag must arrive before victim {k}: at 10 an hour within {} minutes, at 60 within {}", k * 6, k);
    }
}

fn half_life(p: &Params) {
    println!("\nHALF-LIFE AGAINST THE OLD LINEAR RULE");
    println!("best gain of one chip note over all sizes, thief reaches r people an hour (note, victims)\n");
    println!("   r |        linear         |      60 min half      |      45 min half      |      30 min half      |      15 min half");
    for r in [2u64, 5, 10, 30, 60, 300] {
        let mut line = format!("{r:>4}");
        for d in [None, Some(60), Some(45), Some(30), Some(15)] {
            let mut q = *p;
            q.chip.decay = d.map_or(Decay::Linear, |m| Decay::HalfLife(m * 60_000));
            let (g, v, k) = best(&q, Tier::Chip, r, 100_000, true);
            line += &format!(" | {:>8} ({v:>3}, {k:>4})", show(g));
        }
        println!("{line}");
    }
    println!("\n  what an honest 100, 50, 25 and 10 note may be paid until (hours:minutes)");
    for (name, d) in [
        ("linear", None),
        ("60 min", Some(60)),
        ("45 min", Some(45)),
        ("30 min", Some(30)),
        ("15 min", Some(15)),
    ] {
        let mut q = *p;
        q.chip.decay = d.map_or(Decay::Linear, |m| Decay::HalfLife(m * 60_000));
        let t: Vec<String> = [100u64, 50, 25, 10]
            .iter()
            .map(|v| {
                let m = (0..360)
                    .take_while(|m| q.age_limit(Tier::Chip, m * 60_000) >= v * MICRO_PER_BHRAM)
                    .last()
                    .unwrap_or(0);
                format!("{}:{:02}", m / 60, m % 60)
            })
            .collect();
        println!("  {name}: {}", t.join("  "));
    }
}

fn main() {
    let p = Params::V1;
    println!("BHRAM offline cash: attack simulator. Test network, no value.\n");
    copies(&p);

    println!("\nCHEAPEST PROFITABLE ATTACK");
    for tier in [Tier::Chip, Tier::Plain] {
        let v = p.tier(tier).limit;
        let (alone, names) = (first_profit(&p, tier, false), first_profit(&p, tier, true));
        let o = formula(&p, tier, v, names, None);
        println!(
            "  {tier:?}: {names} real victims, gain {} BHRAM, {} BHRAM put up for {} h.\n        Without own names it takes {alone} victims.",
            show(o.gang),
            (1 + p.tier(tier).bond_ratio) * v / MICRO_PER_BHRAM,
            p.release(tier, 0, false) as f64 / HOUR as f64,
        );
    }
    println!("  The gain grows by one note per further victim, without end, and by the");
    println!("  number of notes and wallets used at once. No bond closes this by itself.");

    println!("\nOTHER ATTACKS");
    for tier in [Tier::Chip, Tier::Plain] {
        let v = p.tier(tier).limit;
        for s in [2u64, 10, 200] {
            let r = ledger(&p, tier, v, 0, s, 0);
            println!(
                "  farming compensation, {tier:?}, {s} own names, nobody real: {}",
                show(r.gang)
            );
            assert!(r.gang < 0);
        }
    }
    let whole = i128::from(p.chip.limit) * i128::from(1 + p.chip.bond_ratio);
    for apr in [10i128, 100] {
        let cost = whole * apr * 36 / (100 * 8_760);
        println!(
            "  borrowed bond, chip, {apr}% a year for 36 h: costs {:.2} more; it changes nothing",
            cost as f64 / 1e6
        );
    }
    println!("  borrower runs away with the loan unpaid: gang keeps k notes, the lender loses 400");
    println!("  insurance drain: 0. The pool only receives. By the owner's own bound (paid out");
    println!("    never more than note + bond - penalty) the bond already pays all of it.");
    let harmed = 100i128;
    println!(
        "    if the pool made everybody whole instead, {harmed} own names would take {} per chip note",
        show(harmed * i128::from(p.chip.limit) - whole)
    );
    let late = ledger(&p, Tier::Chip, p.chip.limit, 3, 0, 1);
    println!("  late victims: 3 copies, one comes online after the payout and gets nothing;");
    println!(
        "    victims miss {} together (on time: {})",
        show(late.victims_lost),
        show(formula(&p, Tier::Chip, p.chip.limit, 3, Some(0)).victims_lost)
    );

    where_it_pays(&p);
    half_life(&p);

    println!("\nCLOSED AREA, 300 shops, thief visits 60 an hour, 1 hour, mean of 200 runs");
    for m in [0u64, 1, 4, 12, 30] {
        let sum: u64 = (0..200).map(|i| town(300, 60, m, 7 + i * 1_001)).sum();
        println!(
            "  each shop meets {m:>2} others an hour: {:.1} victims",
            sum as f64 / 200.0
        );
    }

    println!("\nNO-CHIP LIMIT: 25 (proposed) against 100");
    println!("     k | gang at 25 | gang at 100 | worst loss of one receiver");
    for k in [4u64, 5, 10, 20, 100] {
        let g = |v: u64| formula(&p, Tier::Plain, v * MICRO_PER_BHRAM, k, None).gang;
        println!(
            "{k:>6} | {:>10} | {:>11} | 25 against 100",
            show(g(25)),
            show(g(100))
        );
    }
    println!("  25 does not move the break-even; it makes every victim's loss and the gain per");
    println!(
        "  victim four times smaller, and an honest user locks 125 instead of 500 for 30.5 h."
    );

    println!("\nWHAT WOULD CLOSE IT (proposals, not applied)");
    let mut strict = p;
    strict.chip.penalty_ratio = p.chip.bond_ratio;
    strict.plain.penalty_ratio = p.plain.bond_ratio;
    println!(
        "  A. whole bond is penalty, victims share only the note: profit starts at {} (chip) and {} (plain) victims",
        first_profit(&strict, Tier::Chip, true),
        first_profit(&strict, Tier::Plain, true)
    );
    for r in [10u64, 20, 50] {
        let mut q = p;
        (q.chip.bond_ratio, q.chip.penalty_ratio) = (r, r - 1);
        println!(
            "  B. bond {r} times: profit starts at {} victims; an honest 100 note locks {}",
            first_profit(&q, Tier::Chip, true),
            (r + 1) * 100
        );
    }
    println!("  C. note names its possible receivers when it is issued online, at most as many as");
    println!(
        "     the penalty has notes (chip {}, plain {}): then k cannot be larger and",
        p.chip.penalty_ratio, p.plain.penalty_ratio
    );
    for tier in [Tier::Chip, Tier::Plain] {
        let m = p.tier(tier).penalty_ratio;
        let best = (1..=m)
            .map(|k| formula(&p, tier, p.tier(tier).limit, k, None).gang)
            .max()
            .unwrap();
        println!(
            "     the best gain is {} for {tier:?}. This closes it for any thief.",
            show(best)
        );
        assert!(best <= 0);
    }
}
