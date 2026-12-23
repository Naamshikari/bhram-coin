//! Small worlds, seconds each. The large ones are run by hand:
//! `cargo run --release -p bhram-votesim -- run all`.

use bhram_votesim::plan::{Plan, Trick};
use bhram_votesim::report::json;
use bhram_votesim::world::run;

fn small(members: usize) -> Plan {
    Plan {
        seconds: 12,
        rate: 5.0,
        ..Plan::calm("test", members)
    }
}

/// Without attackers everything becomes final, in about a second.
#[test]
fn calm() {
    let o = run(&small(7), 2);
    assert_eq!((o.honest, o.honest_open), (50, 0));
    assert!(
        o.to_final.at(50) < Some(1_500_000),
        "{:?}",
        o.to_final.at(50)
    );
}

/// The number of cores changes nothing but the time it takes.
#[test]
fn same_on_any_number_of_cores() {
    let plan = Plan {
        doubles: 2.0,
        lying: 33,
        ..small(20)
    };
    let shown = |threads| {
        let mut o = run(&plan, threads);
        (o.memory, o.wall_ms) = (0, 0);
        json(&plan, &o)
    };
    assert_eq!(shown(1), shown(4));
}

/// A third silent, a third lying: nobody is stopped, nobody robbed.
#[test]
fn a_third_silent_or_lying() {
    for (silent, lying) in [(33, 0), (0, 33)] {
        let o = run(
            &Plan {
                silent,
                lying,
                doubles: 3.0,
                ..small(10)
            },
            2,
        );
        assert_eq!((o.honest_open, o.doubles_both, o.broken), (0, 0, 0));
        assert!(o.doubles > 0);
        // Not for want of trying.
        assert!(lying == 0 || o.doubles_shown > 0);
    }
}

/// With 45 percent liars two payees are paid with one note: the check
/// for it works, and the third is really the limit.
#[test]
fn above_a_third_the_simulator_sees_the_fault() {
    let o = run(
        &Plan {
            lying: 45,
            doubles: 5.0,
            ..small(20)
        },
        2,
    );
    assert!(o.doubles_both > 0);
}

/// Short epochs, members that come, go and lose their disks.
#[test]
fn epochs_changes_and_lost_disks() {
    let o = run(
        &Plan {
            epoch_ms: 5_000,
            block_ms: 500,
            seconds: 40,
            changes: 2,
            restores: 3,
            doubles: 2.0,
            streams: 4,
            ..small(20)
        },
        2,
    );
    assert!(o.records >= 5, "{} records", o.records);
    assert_eq!((o.honest_open, o.doubles_both, o.broken), (0, 0, 0));
    assert_eq!(o.left_out, 0);
}

/// Payees who open a sample.
#[test]
fn sampled() {
    let o = run(
        &Plan {
            sampled: true,
            group: 10,
            ..small(40)
        },
        2,
    );
    assert_eq!(o.honest_open, 0);
}

/// Liars attack the short form of the votes: changes of votes that never
/// were, wrong bits, names without slips. Honest payments go on.
#[test]
fn tricks_with_votes() {
    for trick in [Trick::FalseBase, Trick::WrongBits, Trick::NoSlips] {
        let o = run(
            &Plan {
                sampled: true,
                group: 10,
                lying: 33,
                trick,
                doubles: 2.0,
                epoch_ms: 5_000,
                block_ms: 500,
                ..small(40)
            },
            2,
        );
        assert_eq!(
            (o.honest_open, o.doubles_both, o.broken),
            (0, 0, 0),
            "{trick:?}"
        );
        assert!(o.records >= 2, "{trick:?}: {} records", o.records);
        match trick {
            Trick::FalseBase => assert!(o.wholes > 0),
            Trick::WrongBits => assert!(o.bad_votes > 0),
            _ => assert!(o.left_out > 0),
        }
    }
}

/// Members, packers and counters stop in the middle and go on.
#[test]
fn restarts() {
    let o = run(
        &Plan {
            sampled: true,
            group: 10,
            restarts: 10,
            epoch_ms: 5_000,
            block_ms: 500,
            seconds: 20,
            ..small(40)
        },
        2,
    );
    assert_eq!((o.honest_open, o.left_out, o.broken), (0, 0, 0));
    assert!(o.wholes > 0);
}

/// Members that start late open the running epoch too, or its record
/// never comes and nothing moves any more.
#[test]
fn late_starters_do_not_stop_the_records() {
    let o = run(&Plan::late_starters("test"), 2);
    assert!(o.records >= 5, "{} records", o.records);
    assert_eq!((o.honest_open, o.broken), (0, 0));
}

/// Three crooks cannot make the votes of honest members unreadable.
#[test]
fn thin_packets_do_not_stop_the_records() {
    let o = run(&Plan::thin_packets("test"), 2);
    assert_eq!(o.unreadable, 0);
    assert!(o.records >= 2, "{} records", o.records);
    assert_eq!((o.honest_open, o.broken), (0, 0));
}
