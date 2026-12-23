//! Every number of offline cash. The first group is the owner's
//! (docs/OFFLINE.md); the second had to be chosen here and is listed in
//! the report to him.

use bhram_core::params::MICRO_PER_BHRAM;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

/// How the limit falls after the time of the full limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decay {
    /// Halves every so many milliseconds, like a radioactive substance.
    HalfLife(u64),
    /// The older rule, kept for the simulator's comparison.
    Linear,
}

/// Limits of one class of phone key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierParams {
    /// Largest note, micro.
    pub limit: u64,
    /// Bond as a multiple of the note.
    pub bond_ratio: u64,
    /// Part of the bond that is never paid to anybody who claims to be
    /// harmed, as a multiple of the note. One note: the rest belongs to
    /// the harmed, see [`Params::share`].
    pub penalty_ratio: u64,
    /// A note is good for its full limit this long ...
    pub full_ms: u64,
    /// ... and for nothing from here on. In between it falls by `decay`.
    pub zero_ms: u64,
    pub decay: Decay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    // --- the owner's numbers ---
    pub chip: TierParams,
    pub plain: TierParams,
    /// How often a note changes hands before somebody must go online.
    /// With 1, relay lots cannot be made.
    pub max_hops: usize,
    /// From the first claim to the payout. The harmed of a copied note
    /// are paid when the time to claim it is over, but never sooner than
    /// this after the proof.
    pub settle_ms: u64,
    /// A receiver must have synced within this time.
    pub fresh_ms: u64,
    /// Age of an offline account before it may issue.
    pub wallet_age_ms: u64,

    // --- chosen here ---
    /// After a note's life, time left for the last receiver to get online.
    /// Three days (the owner, 23 Dec 2026): a cheat who pays people just
    /// before they go where there is no internet would otherwise have his
    /// value and bond back before they can speak.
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
            penalty_ratio: 1,
            full_ms: HOUR,
            zero_ms: 6 * HOUR,
            // Proposal: with 30 minutes a cheat who reaches more than 7
            // people an hour gains nothing by smaller notes that live
            // longer.
            decay: Decay::HalfLife(30 * MINUTE),
        },
        plain: TierParams {
            limit: 25 * MICRO_PER_BHRAM,
            bond_ratio: 5,
            penalty_ratio: 1,
            full_ms: 30 * MINUTE,
            zero_ms: 30 * MINUTE,
            decay: Decay::HalfLife(30 * MINUTE),
        },
        max_hops: 1,
        settle_ms: 6 * HOUR,
        fresh_ms: 24 * HOUR,
        wallet_age_ms: 7 * 24 * HOUR,
        claim_grace_ms: 72 * HOUR,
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
    /// Most a note of this tier may be worth at `age_ms`.
    pub fn age_limit(&self, tier: crate::Tier, age_ms: u64) -> u64 {
        let t = self.tier(tier);
        if age_ms >= t.zero_ms {
            return 0;
        }
        if age_ms <= t.full_ms {
            return t.limit;
        }
        match t.decay {
            Decay::HalfLife(half) => halve(t.limit, age_ms.saturating_sub(t.full_ms), half),
            Decay::Linear => {
                let left = u128::from(t.zero_ms.saturating_sub(age_ms));
                let span = u128::from(t.zero_ms.saturating_sub(t.full_ms).max(1));
                u64::try_from(u128::from(t.limit) * left / span).unwrap_or(0)
            }
        }
    }
    /// What each of `claims` receivers of one note gets at most. `claims`
    /// counts everybody who was paid or asks to be, the first included.
    ///
    /// Nobody can tell a real receiver from a name of the cheat's own, so
    /// the rule may not ask. It is made so that names of his own never
    /// turn a loss into a gain. The bond is `b` notes, and he has put up
    /// `b + 1`. Up to `b` claims are paid in full. With more, `n`, each
    /// gets one part of `n - b + 1`. With `k` real receivers and `s` names
    /// of his own he then has at most `k + s / (k + s - b + 1) - (b + 1)`
    /// notes, below zero for every `k <= b` and every `s`. From
    /// `k = b + 1` on the goods alone are worth all he put up; no rule
    /// about payouts can change that (tests/gain.rs).
    pub fn share(&self, tier: crate::Tier, value: u64, claims: u32) -> u64 {
        let bond = self.tier(tier).bond_ratio;
        let over = u64::from(claims).saturating_sub(bond);
        if over == 0 {
            value
        } else {
            value / over.saturating_add(1)
        }
    }
    /// Last moment a claim on an undisputed note is taken.
    pub fn deadline(&self, tier: crate::Tier, issued_ms: u64) -> u64 {
        issued_ms
            .saturating_add(self.tier(tier).zero_ms)
            .saturating_add(self.claim_grace_ms)
    }
    /// When the bond of a lot is free again.
    pub fn release(&self, tier: crate::Tier, issued_ms: u64, relay: bool) -> u64 {
        // A relay lot can be used at the end of its own life for a note
        // issued just then, so it stays that note's life longer.
        let extra = if relay {
            self.chip
                .zero_ms
                .max(self.plain.zero_ms)
                .saturating_add(2 * CLOCK_TOLERANCE_MS)
        } else {
            0
        };
        self.deadline(tier, issued_ms)
            .saturating_add(self.settle_ms)
            .saturating_add(extra)
    }
}

/// `2^(-1/2^k)` for k = 1 to 16, times 2^32, rounded down.
const ROOTS: [u64; 16] = [
    3_037_000_499,
    3_611_622_602,
    3_938_502_375,
    4_112_874_773,
    4_202_935_003,
    4_248_701_964,
    4_271_771_996,
    4_283_353_945,
    4_289_156_690,
    4_292_061_009,
    4_293_513_906,
    4_294_240_539,
    4_294_603_902,
    4_294_785_595,
    4_294_876_444,
    4_294_921_870,
];
/// `floor(limit * 2^(-t/half))`, whole numbers only, the same on every
/// machine. Exact at whole half-lives; in between the exponent is taken
/// in steps of 1/65536 half-life.
fn halve(limit: u64, t: u64, half: u64) -> u64 {
    let (Some(whole), Some(rest)) = (t.checked_div(half), t.checked_rem(half)) else {
        return 0;
    };
    let steps = (u128::from(rest) << 16) / u128::from(half);
    let mut factor = 1u128 << 32;
    for (k, root) in (1u32..).zip(ROOTS) {
        if steps >> (16 - k) & 1 == 1 {
            factor = (factor * u128::from(root)) >> 32;
        }
    }
    let part = (u128::from(limit) * factor) >> 32;
    let shift = u32::try_from(whole).unwrap_or(u32::MAX);
    u64::try_from(part.checked_shr(shift).unwrap_or(0)).unwrap_or(0)
}

/// Length of one time slot of the moving number.
pub const SLOT_MS: u64 = MINUTE;
/// Two phones may disagree by this much, either way. A phone that is
/// further off cannot pay or be paid offline until its clock is right.
pub const CLOCK_TOLERANCE_MS: u64 = 2 * MINUTE;
/// Longest time window a receiver may offer.
pub const MAX_WINDOW_MS: u64 = 10 * MINUTE;
/// Most hops any encoding can carry, whatever [`Params::max_hops`] says.
pub const MAX_HOPS: usize = 4;
/// Most notes the payment named in an "instead" note may spend. A wallet
/// that signs a slip with more cannot give such a note for it.
pub const MAX_INSTEAD_NOTES: usize = 16;
/// How often a claim is looked at again whose payment is not decided.
pub const RELOOK_MS: u64 = HOUR;
/// The same if the vote does not know the payment at all.
pub const RELOOK_UNKNOWN_MS: u64 = 24 * HOUR;
/// Most claims one note can collect, so state stays bounded even if a
/// note is copied without end.
pub const MAX_LEAVES: u32 = 1_024;
/// Steps of due work in one block; at most one payment per step.
pub const MAX_STEPS_PER_BLOCK: u32 = 32;
/// Largest proof that a lot is final.
pub const MAX_LOT_PROOF_BYTES: usize = 512 * 1024;
pub const MAX_ATTESTATION_BYTES: usize = 24 * 1024;
