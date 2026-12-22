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
///
/// 66: a validator that had only been restarted synced a block while it
/// was still asking its peers, forgot its logged votes with that, took
/// itself for an old backup and went silent. Several at once stopped the
/// network for good.
///
/// 1000019: an honest validator restored from an old backup voted twice.
/// The peers that answered it had never seen its first vote. (Seeds mean
/// other histories since then; the story itself is kept in scenarios.rs.)
#[test]
fn seeds_that_found_bugs() {
    let fix = Fixture::default();
    for seed in [55, 66, 1_000_019] {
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

/// A check that never fails proves nothing. With half the weight
/// cheating the protocol promises nothing, and the simulator must see
/// two final blocks at one height.
#[test]
fn too_many_cheaters_do_fork_and_it_is_noticed() {
    let fix = Fixture::default();
    let forked = (0..200).any(|seed| {
        let plan = Plan {
            byzantine: 2,
            partitions: true,
            chaos_ms: 60_000,
            ..Plan::calm(4, 60_000)
        };
        matches!(
            run(seed, &plan, &fix),
            Err(bhram_sim::Failure::TwoBlocks { .. })
        )
    });
    assert!(forked);
}
