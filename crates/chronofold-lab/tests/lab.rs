//! Small seeded runs. The full tables come from `cargo run --release -p chronofold-lab --bin lab`.

use chronofold_lab::{eras, pay, rivals};

fn cfg(v: pay::Variant) -> pay::Config {
    let mut c = pay::Config::small(v);
    c.payments = 60;
    c.forks = 4;
    c.late_forks = 4;
    c
}

#[test]
fn ours_has_no_conflict_and_finishes_everything() {
    let s = pay::sweep(&cfg(pay::Variant::Ours), 0..6);
    assert_eq!(s.runs_with_violation, 0, "{:?}", s.first_violation);
    assert_eq!(s.honest_final, s.honest_total);
    assert_eq!(s.forks_resolved, s.forks_total);
}

#[test]
fn rai_and_pause_have_no_conflict() {
    for v in [pay::Variant::Rai, pay::Variant::Pause] {
        let s = pay::sweep(&cfg(v), 0..6);
        assert_eq!(s.runs_with_violation, 0, "{v:?}: {:?}", s.first_violation);
    }
}

#[test]
fn a_stalled_close_does_not_stop_payments_in_ours() {
    let mut c = cfg(pay::Variant::Ours);
    c.stall = Some((2, 12_000));
    let ours = pay::sweep(&c, 0..6);
    c.variant = pay::Variant::Pause;
    let pause = pay::sweep(&c, 0..6);
    assert_eq!(ours.runs_with_violation, 0);
    assert!(
        ours.max_gap_ms < pause.max_gap_ms,
        "ours {} pause {}",
        ours.max_gap_ms,
        pause.max_gap_ms
    );
}

#[test]
fn takeover_on_a_timer_forks_and_by_quorum_stalls() {
    assert!(rivals::takeover(rivals::Takeover::Timer).two_finals);
    let q = rivals::takeover(rivals::Takeover::QuorumOfA);
    assert!(q.stalled && !q.two_finals);
    assert!(!rivals::takeover(rivals::Takeover::QuorumOfAll).two_finals);
}

#[test]
fn drawn_hundred_seats_match_the_chain_workers_order_of_magnitude() {
    let r = rivals::drawn_table(&[100], &[0.25]);
    // The chain worker's table says about 18 days with one extra try.
    assert!(
        r[0].days_two_tries > 10.0 && r[0].days_two_tries < 40.0,
        "{}",
        r[0].days_two_tries
    );
}

#[test]
fn two_era_window_holds_and_one_era_window_is_caught() {
    let base = eras::EraConfig {
        window: eras::Window::Two,
        eras: 20,
        new_notes_per_era: 200,
        p_spend: 0.3,
        dormant: 0.1,
        attacks: 100,
    };
    let s = eras::run(&base, 1);
    assert_eq!(s.accepted_double_spends, 0);
    assert!(s.revivals > 0);
    let bad = eras::EraConfig {
        window: eras::Window::One,
        ..base
    };
    assert!(eras::run(&bad, 1).accepted_double_spends > 0);
}

#[test]
fn the_harness_catches_a_handover_that_drops_latent_certificates() {
    let mut c = pay::Config::small(pay::Variant::ReleaseUnconfirmed);
    c.late_forks = 30;
    c.late_near_boundary = Some(1_200);
    c.byz_hold_ms = 2_000;
    let bad = pay::sweep(&c, 0..6);
    assert!(
        bad.runs_with_violation > 0,
        "the unsafe variant must be caught"
    );
    c.variant = pay::Variant::Ours;
    let ours = pay::sweep(&c, 0..6);
    assert_eq!(ours.runs_with_violation, 0, "{:?}", ours.first_violation);
}

#[test]
fn sampled_certificates_hold_their_bound_and_pass_honest_ones() {
    use chronofold_lab::sample::{attack, draws, Liar};
    assert_eq!(draws(1.0, 2.0 / 3.0, 128.0), 219);
    assert_eq!(draws(2.0 / 3.0, 2.0 / 3.0, 128.0), u32::MAX);
    let honest = attack(2_000, Liar::Honest, 0.9, 0.75, 128.0, 1, 200, 1);
    assert_eq!(honest.accepted, 200);
    for liar in [Liar::Small, Liar::Large, Liar::Random] {
        let o = attack(2_000, liar, 0.8, 0.75, 5.0, 1, 4_000, 2);
        // Bound on the mean is 125; allow four standard deviations.
        assert!(
            (o.accepted as f64) < o.bound + 4.0 * o.bound.sqrt(),
            "{liar:?}: {}",
            o.accepted
        );
    }
    let strict = attack(2_000, Liar::Random, 1.0, 0.75, 40.0, 1, 2_000, 3);
    assert_eq!(strict.accepted, 0);
}
