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

/// Crooked packers send every member another stream of junk. All name what
/// they got, and everybody can still read all reports.
#[test]
fn split_streams_do_not_stop_the_records() {
    let o = run(&Plan::split_streams("test"), 2);
    assert!(o.stream_most > 256, "no attack: {}", o.stream_most);
    assert!(o.records >= 4, "{} records", o.records);
    assert_eq!((o.honest_open, o.broken, o.left_out), (0, 0, 0));
}

/// Thousands of valid slips for one note make no room for more.
#[test]
fn one_note_signed_often_fills_no_memory() {
    let o = run(&Plan::one_note("test"), 2);
    assert!(o.stream_most >= 1_024, "no attack: {}", o.stream_most);
    assert!(o.stream_most <= 4_096, "{} in one stream", o.stream_most);
    assert_eq!((o.honest_open, o.broken), (0, 0));
}

/// One voter names a second stream of every packer. Open in c4cb107: a
/// counter takes them all in.
#[test]
fn second_streams_fill_no_memory() {
    let o = run(&Plan::second_streams("test"), 2);
    assert_eq!((o.honest_open, o.broken), (0, 0));
    assert!(o.second_most <= 4_096, "{} from others", o.second_most);
}

/// A quarrel that gets a fresh note in every epoch ends all the same: a
/// week of 30 seconds, and a few records.
#[test]
fn a_chain_of_notes_does_not_stretch_the_week() {
    let o = run(&Plan::chain_of_notes("test"), 2);
    assert!(o.held_longest >= 30, "no attack: {} s", o.held_longest);
    assert!(o.held_longest <= 60, "held for {} s", o.held_longest);
    assert_eq!((o.honest_open, o.robbed, o.broken), (0, 0, 0));
}

/// The backup key in a recovery: the votes come late, and the week does
/// not take the money away again.
#[test]
fn a_late_payment_by_the_backup_key_stays() {
    let o = run(&Plan::backup_key("test"), 2);
    assert!(o.held_longest >= 30, "no attack: {} s", o.held_longest);
    assert_eq!((o.honest_open, o.robbed, o.broken), (0, 0, 0));
}

/// P4: the payee sleeps all week. Without keepers he can lose the money,
/// with five he does not.
#[test]
fn keepers_guard_a_sleeping_payee() {
    let o = run(&Plan::keepers("test", 0), 2);
    assert!(o.robbed > 0, "no attack");
    let o = run(&Plan::keepers("test", 5), 2);
    assert_eq!((o.robbed, o.doubles_both, o.broken), (0, 0, 0));
    assert_eq!(o.kept_full, 0);
}

/// Crooks send every count on under many names, and cut ones.
#[test]
fn a_flood_does_not_fill_the_keepers() {
    let o = run(&Plan::keeper_flood("test"), 2);
    assert_eq!((o.robbed, o.doubles_both, o.broken), (0, 0, 0));
    assert_eq!((o.kept_full, o.kept_left), (0, 0));
    assert!(o.kept_most < 8 << 20, "{} bytes", o.kept_most);
}

/// Payments over the border of two eras stay final, and notes spent long
/// ago cannot be spent again when their marks have left memory.
#[test]
fn eras_turn_and_nothing_old_comes_back() {
    let o = run(&Plan::eras("test"), 2);
    assert!(o.records >= 20, "{} records", o.records);
    assert_eq!((o.honest_open, o.robbed, o.broken), (0, 0, 0));
    assert_eq!(o.doubles_both, 0);
}
