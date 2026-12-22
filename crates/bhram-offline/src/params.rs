//! Every number of offline cash. The first group is the owner's
//! (docs/OFFLINE.md); the second had to be chosen here and is listed in
//! the report to him.

use bhram_core::params::MICRO_PER_BHRAM;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

/// Limits of one class of phone key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierParams {
    /// Largest note, micro.
    pub limit: u64,
    /// Bond as a multiple of the note.
    pub bond_ratio: u64,
    /// Part of the bond that is never paid to anybody who claims to be
    /// harmed, as a multiple of the note.
    pub penalty_ratio: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    // --- the owner's numbers ---
    pub chip: TierParams,
    pub plain: TierParams,
    /// A note is good for its full tier limit this long ...
    pub full_ms: u64,
    /// ... and for nothing from here on; linear in between.
    pub zero_ms: u64,
    /// From the first claim, or from a proven copy, to the payout.
    pub settle_ms: u64,
    /// A receiver must have synced within this time.
    pub fresh_ms: u64,
    /// Age of an offline account before it may issue.
    pub wallet_age_ms: u64,

    // --- chosen here ---
    /// After `zero_ms`, time left for the last receiver to get online.
    /// Same length as the freshness rule: whoever was allowed to accept
    /// the note must be online again by then anyway.
    pub claim_grace_ms: u64,
    pub min_note: u64,
    /// The insurance pool takes what a slash leaves over up to this
    /// balance; the rest is burned.
    pub insurance_cap: u64,
    /// How long evidence about a phone's chip stays good.
    pub attest_ms: u64,
}

impl Params {
    pub const V1: Self = Self {
        chip: TierParams {
            limit: 100 * MICRO_PER_BHRAM,
            bond_ratio: 3,
            penalty_ratio: 2,
        },
        plain: TierParams {
            limit: 25 * MICRO_PER_BHRAM,
            bond_ratio: 5,
            penalty_ratio: 4,
        },
        full_ms: HOUR,
        zero_ms: 6 * HOUR,
        settle_ms: 6 * HOUR,
        fresh_ms: 24 * HOUR,
        wallet_age_ms: 7 * 24 * HOUR,
        claim_grace_ms: 24 * HOUR,
        min_note: MICRO_PER_BHRAM,
        insurance_cap: 100_000 * MICRO_PER_BHRAM,
        attest_ms: 30 * 24 * HOUR,
    };

    pub fn tier(&self, tier: crate::Tier) -> &TierParams {
        match tier {
            crate::Tier::Chip => &self.chip,
            crate::Tier::Plain => &self.plain,
        }
    }
    /// Most a note may be worth at `age_ms`.
    pub fn age_limit(&self, limit: u64, age_ms: u64) -> u64 {
        if age_ms <= self.full_ms {
            return limit;
        }
        let left = u128::from(self.zero_ms.saturating_sub(age_ms));
        let span = u128::from(self.zero_ms.saturating_sub(self.full_ms).max(1));
        u64::try_from(u128::from(limit) * left / span).unwrap_or(0)
    }
    /// Last moment a claim on an undisputed note is taken.
    pub fn deadline(&self, issued_ms: u64) -> u64 {
        issued_ms
            .saturating_add(self.zero_ms)
            .saturating_add(self.claim_grace_ms)
    }
    /// When the bond of a note is free again.
    pub fn release(&self, issued_ms: u64, relay: bool) -> u64 {
        // A relay lot can be used at the end of its own life for a note
        // issued just then, so it stays a life longer.
        let extra = if relay {
            self.zero_ms.saturating_add(2 * CLOCK_TOLERANCE_MS)
        } else {
            0
        };
        self.deadline(issued_ms)
            .saturating_add(self.settle_ms)
            .saturating_add(extra)
    }
}

/// Length of one time slot of the moving number.
pub const SLOT_MS: u64 = MINUTE;
/// Two phones may disagree by this much, either way. A phone that is
/// further off cannot pay or be paid offline until its clock is right.
pub const CLOCK_TOLERANCE_MS: u64 = 2 * MINUTE;
/// Longest time window a receiver may offer.
pub const MAX_WINDOW_MS: u64 = 10 * MINUTE;
/// Most times one note changes hands offline.
pub const MAX_HOPS: usize = 4;
/// Most claims one note can collect, so state stays bounded even if a
/// note is copied without end.
pub const MAX_LEAVES: u32 = 1_024;
/// Steps of due work in one block; at most one payment per step.
pub const MAX_STEPS_PER_BLOCK: u32 = 32;
/// Largest proof that a lot is final.
pub const MAX_LOT_PROOF_BYTES: usize = 512 * 1024;
pub const MAX_ATTESTATION_BYTES: usize = 24 * 1024;
