//! Time to final for the payee, worldwide: Monte Carlo over regions.
//!
//! Inputs are assumptions stated here, not measurements: one-way fibre delays
//! between nine regions (typical public values, rounded), shares of validators
//! and of users, device speeds, and the cited proof and signature figures.

use crate::rng::Rng;

pub const REGIONS: [&str; 9] = [
    "N. America east",
    "N. America west",
    "S. America",
    "Europe",
    "Africa",
    "Middle East, India",
    "East Asia",
    "S.E. Asia",
    "Oceania",
];

/// Approximate centroids (degrees) for the light-speed floor.
const LATLON: [(f64, f64); 9] = [
    (40.0, -77.0),
    (37.0, -120.0),
    (-23.0, -46.0),
    (50.0, 8.0),
    (-1.0, 30.0),
    (22.0, 70.0),
    (35.0, 125.0),
    (5.0, 105.0),
    (-33.0, 150.0),
];

/// Typical one-way fibre delays, ms (assumed; half of usual round trips).
const D: [[f64; 9]; 9] = [
    [8.0, 35.0, 60.0, 40.0, 100.0, 105.0, 90.0, 115.0, 105.0],
    [35.0, 8.0, 85.0, 75.0, 130.0, 115.0, 55.0, 85.0, 75.0],
    [60.0, 85.0, 8.0, 100.0, 150.0, 160.0, 140.0, 165.0, 155.0],
    [40.0, 75.0, 100.0, 8.0, 70.0, 60.0, 120.0, 85.0, 145.0],
    [100.0, 130.0, 150.0, 70.0, 8.0, 100.0, 160.0, 130.0, 180.0],
    [105.0, 115.0, 160.0, 60.0, 100.0, 8.0, 70.0, 40.0, 90.0],
    [90.0, 55.0, 140.0, 120.0, 160.0, 70.0, 8.0, 35.0, 60.0],
    [115.0, 85.0, 165.0, 85.0, 130.0, 40.0, 35.0, 8.0, 50.0],
    [105.0, 75.0, 155.0, 145.0, 180.0, 90.0, 60.0, 50.0, 8.0],
];

/// Where validators sit. Worldwide: spread like data centres. Concentrated: most
/// weight in Europe and eastern North America (assumed, to stand for a network
/// whose stake sits in a few data-centre regions, as reported for Solana).
pub const WORLDWIDE: [f64; 9] = [0.22, 0.13, 0.04, 0.33, 0.02, 0.04, 0.12, 0.06, 0.04];
pub const CONCENTRATED: [f64; 9] = [0.25, 0.08, 0.01, 0.55, 0.0, 0.01, 0.06, 0.03, 0.01];
/// Where payers and payees are (assumed, roughly internet users).
pub const USERS: [f64; 9] = [0.07, 0.05, 0.10, 0.15, 0.10, 0.17, 0.22, 0.11, 0.03];

#[derive(Clone, Copy, Debug)]
pub enum Device {
    Phone,
    Server,
}

#[derive(Clone, Debug)]
pub struct Design {
    pub name: &'static str,
    /// Payer's proof at pay time: median ms (log-normal, sigma 0.3); 0 for none.
    pub proof_ms: f64,
    pub upload_kb: f64,
    /// Batching wait, uniform 0..max, ms.
    pub batch_ms: f64,
    /// Validator's check before voting, ms.
    pub check_ms: f64,
    /// 1: first votes of 2/3 are final. 2: notarization, then final votes.
    pub rounds: u32,
    /// Bytes and verification ms (one server core) of one vote.
    pub vote_bytes: f64,
    pub vote_verify_ms: f64,
    /// If set, votes of each round are folded before use, taking this long (s).
    pub fold_s: Option<f64>,
    pub payee: Device,
    /// Idealised: no jitter, vacuum light between region centroids.
    pub vacuum: bool,
    /// Sampled certificate (sample.rs): the payee waits until an aggregator in
    /// its region holds votes of this share of all weight, then checks only the
    /// drawn votes.
    pub sample: Option<Sampled>,
    /// Raw votes are checked one by one as they reach the payee (a queue at the
    /// payee: transfer + check per vote), instead of all after the last one.
    pub stream: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Sampled {
    /// Share of all weight the payee waits for (above 2/3).
    pub share: f64,
    /// Target bits (128 interactive; 192 or 256 with Fiat-Shamir).
    pub bits: f64,
    /// Interactive: one more round trip to the aggregator, inside the region.
    pub interactive: bool,
    /// Bytes per drawn vote beyond the signature: Merkle paths (aggregator
    /// root, the validator's own decision batch).
    pub path_bytes: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Timing {
    pub p50_ms: f64,
    pub p99_ms: f64,
    /// Mean of each part, ms: proof+upload, batch, spread+check, votes, folding, payee check.
    pub parts: [f64; 6],
}

fn pick(rng: &mut Rng, shares: &[f64; 9]) -> usize {
    let x = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
    let mut acc = 0.0;
    for (i, s) in shares.iter().enumerate() {
        acc += s;
        if x < acc {
            return i;
        }
    }
    8
}

fn lognormal(rng: &mut Rng, median: f64, sigma: f64) -> f64 {
    // Box-Muller.
    let u1 = ((rng.next_u64() >> 11) as f64 + 1.0) / ((1u64 << 53) as f64 + 1.0);
    let u2 = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
    let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
    median * (sigma * z).exp()
}

fn vacuum_ms(a: usize, b: usize) -> f64 {
    let (la, lo) = (LATLON[a].0.to_radians(), LATLON[a].1.to_radians());
    let (lb, lob) = (LATLON[b].0.to_radians(), LATLON[b].1.to_radians());
    let c = la.sin() * lb.sin() + la.cos() * lb.cos() * (lo - lob).cos();
    let km = 6_371.0 * c.clamp(-1.0, 1.0).acos();
    km / 299_792.458 * 1000.0
}

fn hop(rng: &mut Rng, a: usize, b: usize, vacuum: bool) -> f64 {
    if vacuum {
        return vacuum_ms(a, b);
    }
    let mut d = D[a][b] * lognormal(rng, 1.0, 0.1);
    if rng.chance(0.01) {
        d += 200.0;
    }
    if rng.chance(0.001) {
        d += 1_000.0;
    }
    d
}

fn quantile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((v.len() as f64) * q).ceil() as usize;
    v[i.clamp(1, v.len()) - 1]
}

/// Payee's time to final for `n` equal-weight validators placed by `spread`.
pub fn time_to_final(n: u32, spread: &[f64; 9], d: &Design, trials: u32, seed: u64) -> Timing {
    let mut rng = Rng::new(seed);
    let sample = n.min(240) as usize;
    let k = (2 * n) / 3 + 1;
    let quorum_q = k as f64 / n as f64;
    let (val_mb_s, val_cores) = (125.0, 16.0);
    let (payee_mb_s, payee_cores, payee_slow) = match d.payee {
        Device::Phone => (3.1, 4.0, 4.0),
        Device::Server => (125.0, 16.0, 1.0),
    };
    let mut totals: Vec<f64> = Vec::with_capacity(trials as usize);
    let mut parts = [0.0f64; 6];
    for _ in 0..trials {
        let payer = pick(&mut rng, &USERS);
        let payee = if rng.chance(0.5) {
            payer
        } else {
            pick(&mut rng, &USERS)
        };
        let vals: Vec<usize> = (0..sample).map(|_| pick(&mut rng, spread)).collect();
        let proof = if d.proof_ms > 0.0 {
            lognormal(&mut rng, d.proof_ms, 0.3)
        } else {
            0.0
        };
        let upload = d.upload_kb / 1000.0 / 1.25 * 1000.0;
        let start = proof + upload;
        let mut arrive: Vec<f64> = Vec::with_capacity(sample);
        let mut batch_sum = 0.0;
        for &r in &vals {
            let b = if d.batch_ms > 0.0 {
                rng.below(d.batch_ms as u64 + 1) as f64
            } else {
                0.0
            };
            batch_sum += b;
            arrive.push(start + hop(&mut rng, payer, r, d.vacuum) + b + d.check_ms);
        }
        let fold_ms = d.fold_s.map_or(0.0, |s| s * 1000.0);
        let round1 = if d.rounds >= 2 {
            // Each validator needs first votes of 2/3: transfer, check, maybe folding.
            let inbound = if d.vacuum {
                0.0
            } else {
                n as f64 * d.vote_bytes / 1e6 / val_mb_s * 1000.0
            };
            let verify = if d.vacuum {
                0.0
            } else {
                k as f64 * d.vote_verify_ms / val_cores
            };
            let mut notar: Vec<f64> = Vec::with_capacity(sample);
            for &w in &vals {
                let mut got: Vec<f64> = vals
                    .iter()
                    .zip(arrive.iter())
                    .map(|(&r, &t)| t + hop(&mut rng, r, w, d.vacuum))
                    .collect();
                notar.push(quantile(&mut got, quorum_q) + inbound + verify + fold_ms);
            }
            notar
        } else {
            arrive.clone()
        };
        let mut at_payee: Vec<f64> = vals
            .iter()
            .zip(round1.iter())
            .map(|(&r, &t)| t + hop(&mut rng, r, payee, d.vacuum))
            .collect();
        let payee_q = d.sample.map_or(quorum_q, |s| s.share.max(quorum_q));
        let quorum_at = quantile(&mut at_payee, payee_q);
        let (download, verify) = if d.vacuum {
            (0.0, 0.0)
        } else if d.stream && d.sample.is_none() && d.fold_s.is_none() {
            // Each sampled validator stands for n / sample validators.
            let per = n as f64 / sample as f64;
            let service = per
                * (d.vote_bytes / 1e6 / payee_mb_s * 1000.0
                    + d.vote_verify_ms * payee_slow / payee_cores);
            let mut t = 0.0f64;
            let need = (quorum_q * sample as f64).ceil() as usize;
            for &a in at_payee.iter().take(need) {
                t = t.max(a) + service;
            }
            ((t - quorum_at).max(0.0), 0.0)
        } else if let Some(sm) = d.sample {
            let k = crate::sample::draws(sm.share, 2.0 / 3.0, sm.bits) as f64;
            let rtt = if sm.interactive {
                hop(&mut rng, payee, payee, false) + hop(&mut rng, payee, payee, false)
            } else {
                0.0
            };
            // Root, weight and signer bitmap (n bits), then the drawn votes.
            let bytes = 64.0 + n as f64 / 8.0 + k * (d.vote_bytes + sm.path_bytes);
            (
                rtt + bytes / 1e6 / payee_mb_s * 1000.0,
                k * d.vote_verify_ms * payee_slow / payee_cores,
            )
        } else if d.fold_s.is_some() {
            (220.0 / 1000.0 / payee_mb_s * 1000.0, 9.2 * payee_slow)
        } else {
            (
                k as f64 * d.vote_bytes / 1e6 / payee_mb_s * 1000.0,
                k as f64 * d.vote_verify_ms * payee_slow / payee_cores,
            )
        };
        let total = quorum_at + fold_ms + download + verify;
        totals.push(total);
        let mean_arrive = arrive.iter().sum::<f64>() / sample as f64;
        let b_mean = batch_sum / sample as f64;
        parts[0] += start;
        parts[1] += b_mean;
        parts[2] += mean_arrive - start - b_mean;
        parts[3] += quorum_at - mean_arrive - if d.rounds >= 2 { fold_ms } else { 0.0 };
        parts[4] += fold_ms * d.rounds.min(2) as f64;
        parts[5] += download + verify;
    }
    for p in parts.iter_mut() {
        *p /= trials as f64;
    }
    let mut t = totals.clone();
    Timing {
        p50_ms: quantile(&mut t, 0.5),
        p99_ms: quantile(&mut t, 0.99),
        parts,
    }
}

/// Ed25519 alone (classical, what Solana and Sui sign with).
pub const SIG_ED: (f64, f64) = (64.0, 0.05);
/// Ed25519 + Falcon-512 (FN-DSA): 64 + 666 bytes.
pub const SIG_ED_FALCON: (f64, f64) = (730.0, 0.10);
/// Ed25519 + ML-DSA-65: 64 + 3,309 bytes.
pub const SIG_ED_MLDSA: (f64, f64) = (3_373.0, 0.20);

pub fn designs(n: u32) -> Vec<Design> {
    let fold = crate::cost::row(n).fold_s;
    let fold_if_big = if n > 300 { Some(fold) } else { None };
    let base = Design {
        name: "",
        proof_ms: 0.0,
        upload_kb: 5.0,
        batch_ms: 0.0,
        check_ms: 0.3,
        rounds: 1,
        vote_bytes: SIG_ED.0,
        vote_verify_ms: SIG_ED.1,
        fold_s: None,
        payee: Device::Phone,
        vacuum: false,
        sample: None,
        stream: false,
    };
    // Paths per drawn vote: the aggregator's tree, where about log2(k) top
    // levels are shared by the draws (k ~ 256), plus the validator's own
    // decision batch (~7 levels: 10 ms windows at up to 10,000 payments/s).
    let path = 32.0 * (((n as f64).log2().ceil() - 8.0).max(0.0) + 7.0);
    let interactive = Sampled {
        share: 0.9,
        bits: 128.0,
        interactive: true,
        path_bytes: path,
    };
    let fiat = Sampled {
        share: 0.9,
        bits: 256.0,
        interactive: false,
        path_bytes: path,
    };
    vec![
        Design {
            name: "light-speed floor, one round (vacuum)",
            vacuum: true,
            ..base.clone()
        },
        Design {
            name: "light-speed floor, two rounds (vacuum)",
            vacuum: true,
            rounds: 2,
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 only (classical)",
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 + Falcon-512",
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 + ML-DSA-65",
            vote_bytes: SIG_ED_MLDSA.0,
            vote_verify_ms: SIG_ED_MLDSA.1,
            fold_s: fold_if_big,
            ..base.clone()
        },
        Design {
            name: "private, as in section 5 (proof at pay time, batch 100 ms, two rounds, ML-DSA)",
            proof_ms: 2_000.0,
            upload_kb: 160.0,
            batch_ms: 100.0,
            check_ms: 35.0,
            rounds: 2,
            vote_bytes: SIG_ED_MLDSA.0,
            vote_verify_ms: SIG_ED_MLDSA.1,
            fold_s: fold_if_big,
            ..base.clone()
        },
        Design {
            name: "private, split proof (heavy part sent ahead), no wait, one round, Falcon, payee phone",
            proof_ms: 150.0,
            upload_kb: 125.0,
            batch_ms: 0.0,
            check_ms: 2.0,
            rounds: 1,
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            ..base.clone()
        },
        Design {
            name: "private, split proof (both parts at the tap), no wait, one round, Falcon, payee phone",
            proof_ms: 150.0,
            upload_kb: 290.0,
            batch_ms: 0.0,
            check_ms: 21.0,
            rounds: 1,
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            ..base.clone()
        },
        Design {
            name: "private, split proof (heavy part sent ahead), no wait, one round, Falcon, payee server",
            proof_ms: 150.0,
            upload_kb: 125.0,
            batch_ms: 0.0,
            check_ms: 2.0,
            rounds: 1,
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            payee: Device::Server,
            ..base.clone()
        },
        Design {
            name: "private, split proof (heavy part ahead), two rounds (forks resolve), Falcon, payee phone",
            proof_ms: 150.0,
            upload_kb: 125.0,
            batch_ms: 0.0,
            check_ms: 2.0,
            rounds: 2,
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 only, votes checked as they stream in",
            stream: true,
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 + Falcon-512, votes checked as they stream in",
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            stream: true,
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 + Falcon-512, sampled certificate (interactive, 128 bits, wait for 90%)",
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            batch_ms: 10.0,
            sample: Some(interactive),
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 + ML-DSA-65, sampled certificate (interactive, 128 bits, wait for 90%)",
            vote_bytes: SIG_ED_MLDSA.0,
            vote_verify_ms: SIG_ED_MLDSA.1,
            batch_ms: 10.0,
            sample: Some(interactive),
            ..base.clone()
        },
        Design {
            name: "private, pre-proven notes, one round, ML-DSA-65, sampled (interactive, 128 bits, 90%), payee phone",
            proof_ms: 4.0,
            upload_kb: 12.0,
            batch_ms: 10.0,
            check_ms: 2.0,
            vote_bytes: SIG_ED_MLDSA.0,
            vote_verify_ms: SIG_ED_MLDSA.1,
            sample: Some(interactive),
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 + Falcon-512, sampled certificate (Fiat-Shamir, 256 bits, wait for 90%)",
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            batch_ms: 10.0,
            sample: Some(fiat),
            ..base.clone()
        },
        Design {
            name: "public, one round, Ed25519 + Falcon-512, sampled certificate (interactive, 128 bits, root taken at 75%, as with a quarter offline)",
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            batch_ms: 10.0,
            sample: Some(Sampled {
                share: 0.75,
                ..interactive
            }),
            ..base.clone()
        },
        Design {
            name: "private, pre-proven notes (whole proof sent ahead, tap = KEM + one-time signatures), one round, Falcon, sampled (interactive, 128 bits, 90%), payee phone",
            proof_ms: 4.0,
            upload_kb: 8.0,
            batch_ms: 10.0,
            check_ms: 2.0,
            rounds: 1,
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            sample: Some(interactive),
            ..base.clone()
        },
        Design {
            name: "private, pre-proven notes, one round, Falcon, votes checked as they stream in, payee phone",
            proof_ms: 4.0,
            upload_kb: 8.0,
            batch_ms: 0.0,
            check_ms: 2.0,
            rounds: 1,
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            stream: true,
            ..base.clone()
        },
        Design {
            name: "private, split proof (heavy part ahead), one round, Falcon, sampled (interactive, 128 bits, 90%), payee phone",
            proof_ms: 150.0,
            upload_kb: 125.0,
            batch_ms: 10.0,
            check_ms: 2.0,
            rounds: 1,
            vote_bytes: SIG_ED_FALCON.0,
            vote_verify_ms: SIG_ED_FALCON.1,
            sample: Some(interactive),
            ..base
        },
    ]
}

pub fn table(trials: u32) -> String {
    let mut s = String::new();
    s.push_str("| design | validators | spread | median | p99 | proof + upload | batch wait | spread + check | votes to payee | folding | payee check |\n");
    s.push_str("|---|---|---|---|---|---|---|---|---|---|---|\n");
    for n in [100u32, 1_000, 10_000] {
        for d in designs(n) {
            for (spread_name, spread) in
                [("worldwide", &WORLDWIDE), ("concentrated", &CONCENTRATED)]
            {
                if d.vacuum && spread_name == "concentrated" && n != 100 {
                    continue;
                }
                let t = time_to_final(n, spread, &d, trials, 11);
                s.push_str(&format!(
                    "| {} | {} | {} | {:.0} ms | {:.0} ms | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} |\n",
                    d.name,
                    n,
                    spread_name,
                    t.p50_ms,
                    t.p99_ms,
                    t.parts[0],
                    t.parts[1],
                    t.parts[2],
                    t.parts[3],
                    t.parts[4],
                    t.parts[5]
                ));
            }
        }
    }
    s
}
