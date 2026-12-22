//! Numbers for 7, 100, 1,000 and 10,000 validators.
//!
//! Every input is either a cited measurement (with its machine) or a stated
//! assumption. Nothing in this file was measured on the build machine.

/// Ed25519 signature, bytes.
pub const ED25519_SIG: f64 = 64.0;
/// ML-DSA-65 signature, bytes (FIPS 204).
pub const MLDSA65_SIG: f64 = 3_309.0;
/// Assumed verification cost on one server core, ms (typical published figures, not measured here).
pub const ED25519_VERIFY_MS: f64 = 0.05;
pub const MLDSA65_VERIFY_MS: f64 = 0.15;
/// Assumed slowdown of a mid-range phone against one server core.
pub const PHONE_FACTOR: f64 = 4.0;
/// Assumed wide-area round trip, seconds.
pub const WAN_RTT_S: f64 = 0.25;
/// Assumed phone download speed, MB/s (10 Mbit/s).
pub const PHONE_MB_S: f64 = 1.25;

/// leanMultisig README, read 22 Dec 2026: M4 Max (12 performance cores), 48 GB,
/// Keccak as a placeholder hash, "not production ready".
pub const SPHINCS_LEAF_SIGS: f64 = 975.0;
pub const SPHINCS_LEAF_S: f64 = 1.102;
pub const SPHINCS_LEAF_KIB: f64 = 330.5;
pub const SPHINCS_VERIFY_MS: f64 = 7.658;
pub const MERGE_S: f64 = 0.309;
pub const MERGE_KIB: f64 = 216.9;
pub const MERGE_VERIFY_MS: f64 = 9.176;
pub const LEAF_PEAK_GIB: f64 = 8.633;

/// BHRAM pool and fold, measured by the private worker on a Ryzen 5 4600H with 4
/// threads, 22 Dec 2026, provisional (the tree of records is not built yet).
pub const POOL_PROOF_KB: f64 = 158.0;
pub const POOL_CHECK_MS: (f64, f64) = (17.0, 60.0);
pub const FOLD_ONE_CPU_S: f64 = 8.3;
pub const FOLD_TWO_CPU_S: f64 = 12.7;
pub const FOLD_CHECK_MS: f64 = 11.8;

#[derive(Clone, Debug)]
pub struct Row {
    pub n: u32,
    pub signers: u32,
    pub raw_cert_kb: f64,
    pub raw_votes_per_batch_mb: f64,
    pub raw_verify_per_batch_ms: f64,
    pub fold_leaves: u32,
    pub fold_s: f64,
    pub fold_kib: f64,
    pub latency_raw_s: f64,
    pub latency_fold_s: f64,
    pub phone_raw_s: f64,
    pub phone_fold_s: f64,
}

pub fn row(n: u32) -> Row {
    let k = (2 * n) / 3 + 1;
    let sig = ED25519_SIG + MLDSA65_SIG;
    let raw_cert_kb = k as f64 * sig / 1000.0;
    // Two rounds of votes (first and final); every validator hears every vote.
    let raw_votes_per_batch_mb = 2.0 * n as f64 * sig / 1e6;
    let raw_verify_per_batch_ms = 2.0 * n as f64 * (ED25519_VERIFY_MS + MLDSA65_VERIFY_MS);
    let leaves = ((k as f64) / SPHINCS_LEAF_SIGS).ceil().max(1.0) as u32;
    let leaf_s = SPHINCS_LEAF_S * (k as f64).min(SPHINCS_LEAF_SIGS) / SPHINCS_LEAF_SIGS;
    let merges = if leaves <= 1 {
        0
    } else {
        (leaves as f64).log2().ceil() as u32
    };
    let fold_s = leaf_s + merges as f64 * MERGE_S;
    let fold_kib = if merges == 0 {
        SPHINCS_LEAF_KIB
    } else {
        MERGE_KIB
    };
    let latency_raw_s = 2.0 * WAN_RTT_S + raw_verify_per_batch_ms / 1000.0;
    let latency_fold_s = 2.0 * (WAN_RTT_S + fold_s);
    let phone_raw_s = raw_cert_kb / 1000.0 / PHONE_MB_S
        + k as f64 * (ED25519_VERIFY_MS + MLDSA65_VERIFY_MS) * PHONE_FACTOR / 1000.0;
    let verify_ms = if merges == 0 {
        SPHINCS_VERIFY_MS
    } else {
        MERGE_VERIFY_MS
    };
    let phone_fold_s = fold_kib * 1.024 / 1000.0 / PHONE_MB_S + verify_ms * PHONE_FACTOR / 1000.0;
    Row {
        n,
        signers: k,
        raw_cert_kb,
        raw_votes_per_batch_mb,
        raw_verify_per_batch_ms,
        fold_leaves: leaves,
        fold_s,
        fold_kib,
        latency_raw_s,
        latency_fold_s,
        phone_raw_s,
        phone_fold_s,
    }
}

/// Validators above which proving payment validity once (fold) costs less CPU
/// in total than every validator checking every raw proof.
pub fn fold_crossover() -> (f64, f64) {
    let marginal_s = FOLD_TWO_CPU_S - FOLD_ONE_CPU_S;
    (
        marginal_s * 1000.0 / POOL_CHECK_MS.1,
        marginal_s * 1000.0 / POOL_CHECK_MS.0,
    )
}

/// Cores busy per 1,000 payments a second: each validator checking raw proofs,
/// and the whole network proving folds.
pub fn cores_per_kpay() -> ((f64, f64), f64) {
    let per_validator = (POOL_CHECK_MS.0, POOL_CHECK_MS.1);
    let network_fold = (FOLD_TWO_CPU_S - FOLD_ONE_CPU_S) * 1000.0;
    (per_validator, network_fold)
}

/// Live marker set kept by every validator, GB: two eras of markers.
pub fn live_markers_gb(
    payments_per_s: f64,
    markers_per_payment: f64,
    bytes_per_marker: f64,
    era_days: f64,
) -> f64 {
    payments_per_s * markers_per_payment * bytes_per_marker * 2.0 * era_days * 86_400.0 / 1e9
}

pub fn table() -> String {
    let mut s = String::new();
    s.push_str("| validators | signers | raw certificate | raw votes per batch, each validator | raw checks per batch | fold leaves | fold time | folded size | payment latency raw / folded | phone check raw / folded |\n");
    s.push_str("|---|---|---|---|---|---|---|---|---|---|\n");
    for n in [7u32, 100, 1_000, 10_000] {
        let r = row(n);
        s.push_str(&format!(
            "| {} | {} | {:.0} KB | {:.2} MB | {:.0} ms | {} | {:.2} s | {:.0} KiB | {:.2} s / {:.2} s | {:.2} s / {:.2} s |\n",
            r.n,
            r.signers,
            r.raw_cert_kb,
            r.raw_votes_per_batch_mb,
            r.raw_verify_per_batch_ms,
            r.fold_leaves,
            r.fold_s,
            r.fold_kib,
            r.latency_raw_s,
            r.latency_fold_s,
            r.phone_raw_s,
            r.phone_fold_s
        ));
    }
    let (lo, hi) = fold_crossover();
    let ((c0, c1), net) = cores_per_kpay();
    s.push_str(&format!(
        "\nFold pays off above about {lo:.0} to {hi:.0} validators. Per 1,000 payments a second: {c0:.0} to {c1:.0} busy cores in EVERY validator checking raw proofs, or about {net:.0} cores in the whole network proving folds (plus about 12 ms per record per validator).\n"
    ));
    s.push_str("\n| payments/s | era 1 day | era 7 days | era 30 days |\n|---|---|---|---|\n");
    for rate in [10.0f64, 1_000.0, 10_000.0, 100_000.0] {
        s.push_str(&format!(
            "| {} | {:.1} GB | {:.1} GB | {:.1} GB |\n",
            rate,
            live_markers_gb(rate, 2.0, 48.0, 1.0),
            live_markers_gb(rate, 2.0, 48.0, 7.0),
            live_markers_gb(rate, 2.0, 48.0, 30.0)
        ));
    }
    s
}
