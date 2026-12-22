//! Seeds that once found a bug, and a sweep of fresh ones. The long
//! sweeps are run with the `bhram-sim` binary; docs/CONSENSUS.md has the
//! numbers.
use bhram_sim::world::Fixture;
use bhram_sim::{run, Plan, Rng};

fn check(seed: u64, fix: &Fixture) {
    let plan = Plan::random(&mut Rng(seed));
    if let Err(f) = run(seed, &plan, fix) {
        panic!("seed {seed}: {f:?}\n{plan:?}");
    }
}

/// 55: a cheater's block with a wrong height inside was logged, and the
/// replay after a restart took that height for real and stopped.
#[test]
fn seeds_that_found_bugs() {
    let fix = Fixture::default();
    for seed in [55] {
        check(seed, &fix);
    }
}

#[test]
fn sweep() {
    let fix = Fixture::default();
    for seed in 1_000_000..1_000_025 {
        check(seed, &fix);
    }
}
