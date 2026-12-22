//! Runs every experiment and prints the tables used in docs/INVENTION-ONLINE.md.
//! Usage: lab [seeds per cell, default 30]

use chronofold_lab::{cost, eras, latency, pay, rivals, rng::Rng, sample};

fn main() {
    if std::env::args().nth(1).as_deref() == Some("sample") {
        println!("{}", sample::table());
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("latency") {
        let trials = std::env::args()
            .nth(2)
            .and_then(|s| s.parse().ok())
            .unwrap_or(400);
        println!("{}", latency::table(trials));
        return;
    }
    let seeds: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    println!("## Certificate payments, {seeds} seeds per cell\n");
    println!("| variant | scenario | runs with a conflict | honest final | p50 | p95 | max | longest wait | finals during closes | forks resolved | fork epochs max | close p50 |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
    let variants = [
        pay::Variant::Ours,
        pay::Variant::Rai,
        pay::Variant::Pause,
        pay::Variant::ReleaseUnconfirmed,
        pay::Variant::FastFinal,
    ];
    for (name, f) in scenarios() {
        for v in variants {
            let mut cfg = pay::Config::small(v);
            f(&mut cfg);
            let s = pay::sweep(&cfg, 0..seeds);
            println!(
                "| {:?} | {} | {} of {} | {} of {} | {} ms | {} ms | {} ms | {} ms | {} | {} of {} | {:.1} | {} ms |",
                v,
                name,
                s.runs_with_violation,
                s.runs,
                s.honest_final,
                s.honest_total,
                s.p50_ms,
                s.p95_ms,
                s.max_ms,
                s.max_gap_ms,
                s.finals_in_closes,
                s.forks_resolved,
                s.forks_total,
                s.fork_epochs_max,
                s.close_p50_ms
            );
            if let Some(first) = &s.first_violation {
                println!("|  | first conflict: {first} | | | | | | | | | | |");
            }
        }
    }

    println!("\n## Drawn committees (binomial, many equal bonds)\n");
    println!("| seats | share | P(stop) per draw | days, one draw a day | with one extra try | P(fork) per draw |");
    println!("|---|---|---|---|---|---|");
    for r in rivals::drawn_table(&[100, 200, 300], &[0.20, 0.25, 0.30]) {
        println!(
            "| {} | {:.0}% | {:.2e} | {:.1} | {:.1} | {:.2e} |",
            r.seats,
            r.share * 100.0,
            r.p_stop,
            r.days,
            r.days_two_tries,
            r.p_fork
        );
    }
    let mut rng = Rng::new(7);
    let mc = rivals::drawn_monte_carlo(100, 0.25, 200_000, &mut rng);
    println!("\nMonte Carlo check, 100 seats at 25%, 200,000 draws: P(stop) = {mc:.4}");

    println!("\n## Markers certified by a small group alone\n");
    println!("| group | share of all bonds | P(group can sign two spends) | per million markers |");
    println!("|---|---|---|---|");
    for r in rivals::groups_table(&[8, 16, 32, 64], &[0.10, 0.20, 0.25, 0.30]) {
        println!(
            "| {} | {:.0}% | {:.2e} | {:.1} |",
            r.group,
            r.share * 100.0,
            r.p_fork,
            r.per_million
        );
    }

    println!("\n## Committees that take over\n");
    for rule in [
        rivals::Takeover::Timer,
        rivals::Takeover::QuorumOfA,
        rivals::Takeover::QuorumOfAll,
    ] {
        let r = rivals::takeover(rule);
        println!(
            "- {:?}: two finals = {}, stalled = {}",
            r.rule, r.two_finals, r.stalled
        );
        for line in &r.trace {
            println!("  - {line}");
        }
    }

    println!("\n## Pruning by eras\n");
    println!("| window | double spends accepted | attacks refused | spends | refreshes | revivals | witnesses mean / max | live max | markers ever |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for w in [eras::Window::Two, eras::Window::One] {
        let cfg = eras::EraConfig {
            window: w,
            eras: 40,
            new_notes_per_era: 400,
            p_spend: 0.3,
            dormant: 0.1,
            attacks: 200,
        };
        let mut agg = eras::EraStats::default();
        let mut wmean = 0.0;
        for seed in 0..seeds.min(10) {
            let s = eras::run(&cfg, seed);
            agg.accepted_double_spends += s.accepted_double_spends;
            agg.rejected_attacks += s.rejected_attacks;
            agg.spends += s.spends;
            agg.refreshes += s.refreshes;
            agg.revivals += s.revivals;
            agg.revival_witnesses_max = agg.revival_witnesses_max.max(s.revival_witnesses_max);
            agg.live_max = agg.live_max.max(s.live_max);
            agg.markers_ever += s.markers_ever;
            wmean += s.revival_witnesses_mean;
        }
        let n = seeds.clamp(1, 10) as f64;
        println!(
            "| {:?} | {} | {} | {} | {} | {} | {:.1} / {} | {} | {} |",
            w,
            agg.accepted_double_spends,
            agg.rejected_attacks,
            agg.spends,
            agg.refreshes,
            agg.revivals,
            wmean / n,
            agg.revival_witnesses_max,
            agg.live_max,
            agg.markers_ever
        );
    }

    println!("\n## Time to final for the payee (Monte Carlo, inputs in latency.rs)\n");
    println!("{}", latency::table(400));
    println!("\n## Sampled certificates against lying aggregators (sample.rs)\n");
    println!("{}", sample::table());
    println!("\n## Costs by number of validators (inputs cited in cost.rs)\n");
    println!("{}", cost::table());
}

type Tweak = fn(&mut pay::Config);

fn scenarios() -> Vec<(&'static str, Tweak)> {
    vec![
        ("seat changes", |_c| {}),
        ("no seat changes", |c| c.churn = 0.0),
        ("close of epoch 2 stalled 12 s", |c| {
            c.stall = Some((2, 12_000))
        }),
        ("slow network (20% of messages 30x)", |c| {
            c.slow_p = 0.2;
            c.slow_x = 30;
        }),
        (
            "latent certificates: forks at boundaries, Byzantine final votes held 2 s",
            |c| {
                c.late_forks = 30;
                c.late_near_boundary = Some(1_200);
                c.byz_hold_ms = 2_000;
            },
        ),
    ]
}
