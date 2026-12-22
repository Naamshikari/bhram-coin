//! `bhram-sim [first seed] [how many]`: run seeds, print totals, stop at
//! the first failure and print the seed that repeats it.

use bhram_sim::world::Fixture;
use bhram_sim::{run, Plan, Report, Rng};
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u64>());
    let first = args.next().and_then(Result::ok).unwrap_or(0);
    let count = args.next().and_then(Result::ok).unwrap_or(100);
    let fix = Fixture::default();
    let began = Instant::now();
    let mut t = Report::default();
    let mut slowest = (0, 0);
    let mut byzantine = 0;
    for seed in first..first + count {
        let plan = Plan::random(&mut Rng(seed));
        match run(seed, &plan, &fix) {
            Ok(r) => {
                byzantine += u64::from(plan.byzantine > 0);
                t.height += r.height;
                t.epochs += r.epochs;
                t.messages += r.messages;
                t.crashes += r.crashes;
                t.crashes_mid_write += r.crashes_mid_write;
                t.restores += r.restores;
                t.silenced += r.silenced;
                t.evidence += r.evidence;
                t.banned += r.banned;
                t.joined += r.joined;
                t.sim_ms += r.sim_ms;
                t.max_round = t.max_round.max(r.max_round);
                slowest = slowest.max((r.recovery_ms, seed));
            }
            Err(f) => {
                println!("FAILED seed {seed}: {f:?}\n{plan:?}");
                std::process::exit(1);
            }
        }
        if (seed + 1 - first) % 100 == 0 {
            println!("{} seeds, {:.0?}", seed + 1 - first, began.elapsed());
        }
    }
    println!(
        "seeds {first}..{} ok in {:.0?}; {byzantine} with cheaters; slowest recovery {} ms (seed {})",
        first + count,
        began.elapsed(),
        slowest.0,
        slowest.1
    );
    println!("{t:?}");
}
