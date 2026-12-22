//! Fixed stories, each with one point.
use bhram_ledger::params::HEARTBEAT_MS;
use bhram_sim::world::Fixture;
use bhram_sim::{run, Failure, Plan, Report, Step};

fn play(plan: &Plan) -> Result<Report, Failure> {
    run(7, plan, &Fixture::default())
}
/// Blocks that became final between two moments.
fn between(r: &Report, from: u64, to: u64) -> usize {
    r.finals.iter().filter(|f| f.1 > from && f.1 <= to).count()
}

#[test]
fn two_of_seven_down_and_payments_still_finalise() {
    let mut p = Plan::calm(7, 60_000);
    p.script = vec![(15_000, Step::Off(0)), (15_000, Step::Off(1))];
    let r = play(&p).unwrap();
    assert!(between(&r, 20_000, 60_000) >= 8, "{:?}", r.finals);
}

#[test]
fn three_of_seven_down_stops_safely_and_resumes_when_one_returns() {
    let mut p = Plan::calm(7, 120_000);
    p.script = vec![
        (15_000, Step::Off(0)),
        (15_000, Step::Off(1)),
        (15_000, Step::Off(2)),
        (70_000, Step::On(2)),
    ];
    let r = play(&p).unwrap();
    // One block may already have been decided when they went.
    assert!(between(&r, 16_000, 70_000) == 0, "{:?}", r.finals);
    assert!(between(&r, 70_000, 120_000) >= 5, "{:?}", r.finals);
}

/// The follower knows only the genesis file and arrives late.
#[test]
fn a_new_node_syncs_from_nothing() {
    let mut p = Plan::calm(4, 60_000);
    p.followers = 1;
    p.script = vec![(1_600, Step::Off(4)), (45_000, Step::On(4))];
    // `run` compares its state root with everybody else's.
    let r = play(&p).unwrap();
    assert!(r.height > 20);
}

/// The same when everybody has dropped nearly all old commits, across
/// several epochs.
#[test]
fn a_new_node_syncs_from_peers_that_dropped_old_commits() {
    let mut p = Plan::calm(4, 200_000);
    p.followers = 1;
    p.prunes = true;
    p.script = vec![(1_600, Step::Off(4)), (170_000, Step::On(4))];
    let r = play(&p).unwrap();
    assert!(r.height > 100);
}

#[test]
fn an_idle_network_makes_only_heartbeats() {
    let mut p = Plan::calm(4, 330_000);
    p.script = vec![(20_000, Step::NoTxs)];
    p.epoch_ms = 3_600_000;
    let r = play(&p).unwrap();
    let idle: Vec<_> = r
        .finals
        .iter()
        .filter(|f| f.1 > 25_000 && f.1 < 330_000)
        .collect();
    assert!((4..=6).contains(&idle.len()), "{idle:?}");
    assert!(idle.iter().all(|f| f.2 == 0));
    assert!(idle
        .windows(2)
        .all(|w| w[1].1 - w[0].1 >= HEARTBEAT_MS - 200));
}

/// Four founders without bonds; seven validators bond from the faucet.
/// Then the founders' free seats end and the seven decide alone.
#[test]
fn the_set_grows_by_bonding_until_the_founders_leave() {
    let mut p = Plan::calm(4, 400_000);
    p.joiners = 7;
    let r = play(&p).unwrap();
    assert_eq!(r.joined, 7);
    assert!(between(&r, 300_000, 400_000) > 5);
}

#[test]
fn one_validator_alone_works() {
    let mut p = Plan::calm(1, 30_000);
    p.script = vec![(10_000, Step::Off(0)), (12_000, Step::On(0))];
    let r = play(&p).unwrap();
    assert!(between(&r, 12_000, 30_000) >= 8, "{:?}", r.finals);
}

// ---- disks set back to an old copy ----
//
// The simulator fails a run as soon as an honest validator signs two
// different votes for one step, so these runs only have to go through.

/// Its last votes reached one validator, and that one is cut off when it
/// comes back without them.
#[test]
fn the_only_witness_of_a_forgotten_vote_is_out_of_reach() {
    let mut p = Plan::calm(4, 90_000);
    p.script = vec![
        (20_000, Step::Backup(0)),
        (20_050, Step::Split(0b0011)),
        (27_000, Step::Split(0b0010)),
        (27_000, Step::Restore(0)),
        (70_000, Step::Join),
    ];
    for start in 0..8 {
        // Hit a different moment of the round each time.
        for e in &mut p.script {
            e.0 += start * 170;
        }
        let r = play(&p).unwrap();
        // Two of four are missing until then: nobody may hurry.
        assert!(between(&r, 70_000, 90_000) >= 5, "{:?}", r.finals);
    }
}

#[test]
fn more_than_a_third_set_back_together() {
    let mut p = Plan::calm(7, 90_000);
    p.script = vec![(15_000, Step::Backup(0)), (18_000, Step::Backup(1))];
    p.script.push((19_900, Step::Backup(2)));
    p.script.extend((0..3).map(|i| (20_000, Step::Restore(i))));
    let r = play(&p).unwrap();
    assert_eq!(r.restores, 3);
    assert!(between(&r, 50_000, 90_000) >= 8, "{:?}", r.finals);
}

/// Nobody else votes, but a node that follows has the blocks.
#[test]
fn a_lone_validator_set_back_does_not_fork() {
    let mut p = Plan::calm(1, 60_000);
    p.followers = 1;
    p.script = vec![(12_000, Step::Backup(0)), (20_000, Step::Restore(0))];
    let r = play(&p).unwrap();
    assert!(between(&r, 30_000, 60_000) >= 8, "{:?}", r.finals);
}

#[test]
fn power_fails_everywhere_and_comes_back() {
    let mut p = Plan::calm(7, 80_000);
    p.script = (0..7).map(|i| (20_000, Step::Off(i))).collect();
    p.script
        .extend((0..7).map(|i| (22_000 + 400 * i as u64, Step::On(i))));
    let r = play(&p).unwrap();
    assert!(between(&r, 40_000, 80_000) >= 10, "{:?}", r.finals);
}
