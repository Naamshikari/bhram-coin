//! Kill tests for rival structures: drawn committees, small groups that
//! certify alone, and committees that take over from a stalled one.

use crate::rng::Rng;

/// Probability that at least `k_min` of `n` seats fall to a holder of share `p`
/// (many equal bonds, one draw).
pub fn binom_tail(n: u32, p: f64, k_min: u32) -> f64 {
    if k_min == 0 {
        return 1.0;
    }
    if p <= 0.0 {
        return 0.0;
    }
    let (lp, lq) = (p.ln(), (1.0 - p).ln());
    let mut lc = 0.0f64;
    let mut sum = 0.0f64;
    for k in 0..=n {
        if k > 0 {
            lc += ((n - k + 1) as f64).ln() - (k as f64).ln();
        }
        if k >= k_min {
            sum += (lc + k as f64 * lp + (n - k) as f64 * lq).exp();
        }
    }
    sum.min(1.0)
}

/// Bad seats that stop a quorum of floor(2n/3)+1.
pub fn stop_seats(n: u32) -> u32 {
    n - (2 * n) / 3
}

/// Bad seats that can sign two conflicting quorum certificates (overlap of two quorums).
pub fn fork_seats(n: u32) -> u32 {
    let q = (2 * n) / 3 + 1;
    2 * q - n
}

#[derive(Clone, Debug)]
pub struct DrawRow {
    pub seats: u32,
    pub share: f64,
    pub p_stop: f64,
    /// One draw a day: mean days until a stopped draw, plain and with one extra try per draw.
    pub days: f64,
    pub days_two_tries: f64,
    pub p_fork: f64,
}

pub fn drawn_table(seats: &[u32], shares: &[f64]) -> Vec<DrawRow> {
    let mut out = Vec::new();
    for &n in seats {
        for &s in shares {
            let p = binom_tail(n, s, stop_seats(n));
            let p2 = 1.0 - (1.0 - p) * (1.0 - p);
            out.push(DrawRow {
                seats: n,
                share: s,
                p_stop: p,
                days: if p > 0.0 { 1.0 / p } else { f64::INFINITY },
                days_two_tries: if p2 > 0.0 { 1.0 / p2 } else { f64::INFINITY },
                p_fork: binom_tail(n, s, fork_seats(n)),
            });
        }
    }
    out
}

/// Monte Carlo check of the binomial figure.
pub fn drawn_monte_carlo(seats: u32, share: f64, draws: u32, rng: &mut Rng) -> f64 {
    let mut hit = 0u32;
    for _ in 0..draws {
        let bad = (0..seats).filter(|_| rng.chance(share)).count() as u32;
        if bad >= stop_seats(seats) {
            hit += 1;
        }
    }
    hit as f64 / draws as f64
}

#[derive(Clone, Debug)]
pub struct GroupRow {
    pub group: u32,
    pub share: f64,
    /// Chance that one marker's group can sign two conflicting certificates.
    pub p_fork: f64,
    /// Expected markers open to a double spend per million.
    pub per_million: f64,
}

/// Markers certified by a small drawn group alone (the starting hypothesis).
pub fn groups_table(groups: &[u32], shares: &[f64]) -> Vec<GroupRow> {
    let mut out = Vec::new();
    for &g in groups {
        for &s in shares {
            let p = binom_tail(g, s, fork_seats(g));
            out.push(GroupRow {
                group: g,
                share: s,
                p_fork: p,
                per_million: p * 1e6,
            });
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takeover {
    /// B takes over after a timer.
    Timer,
    /// B takes over only with "we abandon" from more than 2/3 of A.
    QuorumOfA,
    /// B takes over with more than 2/3 of A and B together, each signer carrying
    /// what it already committed (this is agreement of the whole set).
    QuorumOfAll,
}

#[derive(Clone, Debug)]
pub struct TakeoverResult {
    pub rule: Takeover,
    pub two_finals: bool,
    pub stalled: bool,
    pub trace: Vec<String>,
}

/// Committee A = {a1, a2, b1, b2} (b1, b2 Byzantine: half of A, a quarter of all),
/// committee B = {c1..c4}, all honest. Quorum in a committee of four is three.
/// a1 and a2 are slow to hear each other and B, as an asynchronous network allows.
pub fn takeover(rule: Takeover) -> TakeoverResult {
    let mut trace = Vec::new();
    // t = 0: a1 and a2 commit value v in A. b1 and b2 stay silent: A stalls (2 < 3).
    let a_commits_v: Vec<&str> = vec!["a1", "a2"];
    trace.push("t=0: a1, a2 commit v in A; b1, b2 silent; A has 2 of 4, quorum 3: stalled".into());
    let mut b_final_v2 = false;
    let mut stalled = false;
    match rule {
        Takeover::Timer => {
            trace.push("t=T: timer fires; B (c1..c4) decides v2 with 4 of 4".into());
            b_final_v2 = true;
        }
        Takeover::QuorumOfA => {
            // An honest member that committed v cannot also say "abandon" for this height.
            let abandon = 0; // a1, a2 committed v; b1, b2 refuse.
            trace.push(format!(
                "t=T: abandon signatures from A: {abandon} of 4, need 3"
            ));
            if abandon >= 3 {
                b_final_v2 = true;
            } else {
                stalled = true;
                trace.push(
                    "B cannot take over: the same bad half of A that stalls A blocks the takeover"
                        .into(),
                );
            }
        }
        Takeover::QuorumOfAll => {
            // c1..c4 plus a1, a2 = 6 of 8 > 2/3; a1 and a2 carry their commit of v,
            // so the takeover must adopt v: this is a view change of the whole set.
            trace
                .push("t=T: c1..c4 and a1, a2 sign (6 of 8); a1, a2 carry v, so B adopts v".into());
            trace.push(
                "this works because all bonded weight voted: it is no longer a small committee"
                    .into(),
            );
        }
    }
    // t = T + d: b1 joins a1 and a2, giving A its quorum for v.
    let a_final_v = a_commits_v.len() + 1 >= 3;
    trace.push("t=T+d: b1 adds its commit; A reaches 3 of 4 for v".into());
    let two = a_final_v && b_final_v2;
    if two {
        trace.push("two final values at one height: v (A) and v2 (B)".into());
    }
    TakeoverResult {
        rule,
        two_finals: two,
        stalled,
        trace,
    }
}
