//! Every number of island notes. All are part of the genesis file. Only
//! the first group follows from the owner's documents; the rest are
//! proposals he has not decided.

use bhram_core::params::MICRO_PER_BHRAM;
use bhram_core::{CoreError, Decode, Encode, Reader};

pub const KEEPERS: usize = 7;
/// Two groups of five of seven share at least three.
pub const QUORUM: usize = 5;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// Most claims without a certificate one note can collect.
pub const MAX_CLAIMS: usize = 32;
/// Payments made by itself in one block, about.
pub const MAX_STEPS_PER_BLOCK: usize = 64;
/// A longer gap between blocks is a halt of the chain and does not count
/// towards any deadline.
pub const HALT_MS: u64 = 10 * MINUTE;
/// Longest a keeper's yes to a newcomer may last. Without an end five of
/// them could be collected and used years later, when nobody means them
/// any more.
pub const APPROVAL_MS: u64 = 7 * DAY;
/// Most a payee without other money may pay as fee out of the note.
pub const MAX_FEE_FROM_NOTE: u64 = MICRO_PER_BHRAM / 10;

macro_rules! params {
    ($($(#[$doc:meta])* $f:ident),*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Params { $($(#[$doc])* pub $f: u64),* }
        impl Encode for Params {
            fn encode(&self, o: &mut Vec<u8>) { $(self.$f.encode(o);)* }
        }
        impl Decode for Params {
            const MAX_BYTES: usize = 256;
            fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
                Ok(Self { $($f: r.u64()?),* })
            }
        }
    };
}
params! {
    // --- the owner's numbers for notes without a security chip ---
    /// Largest note, micro.
    max_note,
    /// Bond of a note with fallback, times its value.
    bond_ratio,
    /// How long after locking the fallback may be accepted.
    bonded_ms,
    /// A wallet's first lock must be this old before it gets a fallback.
    wallet_age_ms,
    /// A payee must have synced within this time to accept the fallback.
    fresh_ms,

    // --- same as bhram-offline ---
    /// Part of the bond never paid to anybody who says he was harmed, in
    /// notes. The rest is the harmed people's, see [`Params::share`].
    penalty_ratio,
    min_note,
    /// Insurance takes fines up to this balance; the rest is burned.
    insurance_cap,

    // --- proposals ---
    min_keeper_bond,
    /// The island cap is at most this many times one keeper's bond. Two
    /// finals for one note take three cheating keepers, so three bonds are
    /// lost; what they can gain by it is at most the cap.
    cap_ratio,
    /// Longest time to pay (t1).
    max_spend_ms,
    /// Time after t1 for the payee to get online (t2 - t1).
    claim_ms,
    /// Keeper bonds stay this long after their last note is closed.
    evidence_ms,
    /// Highest keeper fee an island may ask, parts per million.
    max_fee_ppm,
    /// Part of a cheating keeper's bond that is lost for good, per
    /// thousand. The rest pays people his signature harmed.
    keeper_penalty_permille
}

impl Params {
    pub const V1: Self = Self {
        max_note: 25 * MICRO_PER_BHRAM,
        bond_ratio: 5,
        bonded_ms: 30 * MINUTE,
        wallet_age_ms: 7 * DAY,
        fresh_ms: 24 * HOUR,
        penalty_ratio: 1,
        min_note: MICRO_PER_BHRAM,
        insurance_cap: 100_000 * MICRO_PER_BHRAM,
        min_keeper_bond: 100 * MICRO_PER_BHRAM,
        cap_ratio: 2,
        max_spend_ms: 7 * DAY,
        claim_ms: 3 * DAY,
        evidence_ms: 7 * DAY,
        max_fee_ppm: 5_000,
        // The other two thirds of three bonds are the whole cap.
        keeper_penalty_permille: 333,
    };
    /// What each of `claims` payees of one note gets at most, the one with
    /// the certificate counted. The rule and its reason are those of
    /// `bhram_offline::Params::share`: names of the payer's own among the
    /// payees never turn a loss into a gain.
    pub fn share(&self, value: u64, claims: u64) -> u64 {
        value / claims.saturating_sub(self.bond_ratio).saturating_add(1)
    }
    /// Longest life of a note, from locking to closing.
    pub fn max_life_ms(&self) -> u64 {
        self.max_spend_ms.saturating_add(self.claim_ms)
    }
}
