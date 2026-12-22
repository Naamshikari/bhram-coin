//! Sampled certificates: how a phone checks "more than 2/3 of all bonded weight
//! signed" at 10,000 validators without downloading 6,667 signatures.
//!
//! Prior art, adopted, not invented here: compact certificates (Micali, Reyzin,
//! Vlachos, Wahby, Zeldovich, IEEE S&P 2021, eprint 2020/1568), deployed as
//! Algorand state proofs with Falcon signatures. An untrusted aggregator commits
//! (Merkle root) to the votes it holds and to their claimed total weight `w`.
//! The checker reveals `k` leaves drawn by weight; each must hold a valid vote.
//! If the true weight of valid votes is at most `q` (here 2/3 of all weight),
//! one draw passes with probability at most q / w, so all `k` pass with
//! probability at most (q / w)^k. With k = bits / log2(w / q) that is 2^-bits.
//!
//! Two ways to draw:
//! - interactive: the payee draws with its own secret randomness AFTER it holds
//!   the root. Nothing to grind; costs one round trip to the aggregator.
//! - Fiat-Shamir: draws come from a hash of the root, so the certificate can be
//!   forwarded. The aggregator can try many roots; Algorand adds q = 64 bits of
//!   hash queries to the target for this (target 192 classical, 256 post-quantum).
//!
//! The experiment below checks the sampler against aggregators that lie in
//! several ways, at a few bits of security so that failures are visible.

use crate::rng::Rng;

/// Draws needed so that a checker that requires claimed weight `w` (share of
/// all weight) accepts a certificate with true weight <= `q` with probability
/// at most 2^-bits.
pub fn draws(w: f64, q: f64, bits: f64) -> u32 {
    if w <= q {
        return u32::MAX;
    }
    (bits / (w / q).log2()).ceil() as u32
}

/// Leaves the aggregator commits to: (weight, vote valid?).
#[derive(Clone, Debug)]
pub struct Claim {
    pub leaves: Vec<(u64, bool)>,
}

impl Claim {
    pub fn weight(&self) -> u64 {
        self.leaves.iter().map(|l| l.0).sum()
    }
}

/// Weighted draw over the leaves, as the payee does it.
fn draw(rng: &mut Rng, prefix: &[u64]) -> usize {
    let total = *prefix.last().unwrap_or(&0);
    let x = rng.below(total);
    prefix.partition_point(|&p| p <= x)
}

/// The payee's check. `total` is all bonded weight, `min_share` the claimed
/// share it insists on, `bits` the target.
pub fn check(claim: &Claim, total: u64, min_share: f64, bits: f64, rng: &mut Rng) -> bool {
    let w = claim.weight();
    let share = w as f64 / total as f64;
    if share < min_share {
        return false;
    }
    let k = draws(share, 2.0 / 3.0, bits);
    if k == u32::MAX {
        return false;
    }
    let mut prefix = Vec::with_capacity(claim.leaves.len());
    let mut acc = 0u64;
    for l in &claim.leaves {
        acc += l.0;
        prefix.push(acc);
    }
    (0..k).all(|_| claim.leaves[draw(rng, &prefix)].1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liar {
    /// Fake votes put on the smallest validators.
    Small,
    /// Fake votes put on the largest validators.
    Large,
    /// Fake votes on random validators.
    Random,
    /// Honest aggregator, every vote real.
    Honest,
}

pub struct Outcome {
    pub trials: u64,
    pub accepted: u64,
    /// Expected upper bound on accepted (trials x 2^-bits, grinding included).
    pub bound: f64,
}

/// Bond weights: a heavy tail, as stake usually is (Pareto, alpha 1.2), min 1.
pub fn weights(n: usize, rng: &mut Rng) -> Vec<u64> {
    (0..n)
        .map(|_| {
            let u = ((rng.next_u64() >> 11) as f64 + 1.0) / ((1u64 << 53) as f64 + 1.0);
            ((1_000.0 / u.powf(1.0 / 1.2)) as u64).min(2_000_000)
        })
        .collect()
}

/// One run: validators with weights; the true signers hold just under 2/3 of
/// all weight (the worst case for a liar); the liar claims `claim_share`.
/// `grind` roots are tried per trial (1 = interactive).
#[allow(clippy::too_many_arguments)]
pub fn attack(
    n: usize,
    liar: Liar,
    claim_share: f64,
    min_share: f64,
    bits: f64,
    grind: u32,
    trials: u64,
    seed: u64,
) -> Outcome {
    let mut rng = Rng::new(seed);
    let w = weights(n, &mut rng);
    let total: u64 = w.iter().sum();
    let mut order: Vec<usize> = (0..n).collect();
    let mut accepted = 0;
    for _ in 0..trials {
        // True signers: random order until just under 2/3 (or all if honest).
        rng.shuffle(&mut order);
        let mut signed = vec![false; n];
        let mut acc = 0u64;
        let cap = if liar == Liar::Honest {
            (total as f64 * claim_share) as u64
        } else {
            (2 * total) / 3
        };
        for &v in &order {
            if acc + w[v] > cap {
                continue;
            }
            acc += w[v];
            signed[v] = true;
        }
        let mut leaves: Vec<(u64, bool)> = (0..n)
            .filter(|&v| signed[v])
            .map(|v| (w[v], true))
            .collect();
        let mut rest: Vec<usize> = (0..n).filter(|&v| !signed[v]).collect();
        match liar {
            Liar::Small => rest.sort_by_key(|&v| w[v]),
            Liar::Large => rest.sort_by_key(|&v| std::cmp::Reverse(w[v])),
            Liar::Random | Liar::Honest => rng.shuffle(&mut rest),
        }
        let goal = (total as f64 * claim_share).ceil() as u64;
        let mut cw: u64 = leaves.iter().map(|l| l.0).sum();
        for &v in &rest {
            if cw >= goal || liar == Liar::Honest {
                break;
            }
            leaves.push((w[v], false));
            cw += w[v];
        }
        let claim = Claim { leaves };
        // Grinding: the liar re-commits (new root, new Fiat-Shamir draws) and
        // keeps the first root that passes.
        if (0..grind).any(|_| check(&claim, total, min_share, bits, &mut rng)) {
            accepted += 1;
        }
    }
    Outcome {
        trials,
        accepted,
        bound: trials as f64 * (grind as f64 * 2f64.powf(-bits)).min(1.0),
    }
}

pub fn table() -> String {
    let mut s = String::new();
    s.push_str("| liar | validators | claimed share | target bits | roots tried | trials | accepted | bound (trials x tries x 2^-bits) |\n");
    s.push_str("|---|---|---|---|---|---|---|---|\n");
    let rows: [(Liar, f64, f64, u32); 8] = [
        (Liar::Small, 0.75, 6.0, 1),
        (Liar::Large, 0.75, 6.0, 1),
        (Liar::Random, 0.75, 6.0, 1),
        (Liar::Random, 0.90, 6.0, 1),
        (Liar::Random, 1.00, 8.0, 1),
        (Liar::Random, 0.80, 6.0, 16),
        (Liar::Random, 0.80, 10.0, 16),
        (Liar::Honest, 0.80, 128.0, 1),
    ];
    for (i, (liar, share, bits, grind)) in rows.iter().enumerate() {
        let trials = 20_000;
        let o = attack(
            10_000,
            *liar,
            *share,
            0.75,
            *bits,
            *grind,
            trials,
            100 + i as u64,
        );
        s.push_str(&format!(
            "| {:?} | 10000 | {:.2} | {:.0} | {} | {} | {} | {:.0} |\n",
            liar, share, bits, grind, o.trials, o.accepted, o.bound
        ));
    }
    s.push_str("\nDraws needed (one draw = one revealed vote), true weight at most 2/3:\n\n");
    s.push_str("| claimed share | 64 bits | 128 bits (interactive) | 192 bits (Fiat-Shamir, Algorand classical) | 256 bits (Algorand post-quantum) |\n|---|---|---|---|---|\n");
    for w in [0.75, 0.8, 0.9, 0.95, 1.0] {
        s.push_str(&format!(
            "| {:.2} | {} | {} | {} | {} |\n",
            w,
            draws(w, 2.0 / 3.0, 64.0),
            draws(w, 2.0 / 3.0, 128.0),
            draws(w, 2.0 / 3.0, 192.0),
            draws(w, 2.0 / 3.0, 256.0)
        ));
    }
    s
}
