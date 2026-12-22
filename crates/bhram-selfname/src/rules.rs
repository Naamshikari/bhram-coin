//! Numbers of the self-naming note. Limit, half-life, freshness, wallet
//! age, claim time, settlement and the bond and penalty multiples are
//! bhram-offline's, for the chip tier: only a device with a
//! hardware-bound key may use this note (docs/SELFNAME.md, section 6).

use bhram_core::params::MICRO_PER_BHRAM;
pub use bhram_offline::{Params, Tier};

const HOUR: u64 = 3_600_000;

/// The only tier. Devices without a hardware key keep the linkable note
/// of bhram-offline.
pub const TIER: Tier = Tier::Chip;
/// Length of the epoch in a slot tag.
pub const EPOCH_MS: u64 = 6 * HOUR;
/// Notes one bond may arm per epoch.
pub const SLOTS: u32 = 2;
pub const SLOT_BITS: usize = 1;
const _: () = assert!(SLOTS == 1 << SLOT_BITS);
/// Depth of the bond tree.
pub const BOND_DEPTH: usize = 20;
/// How long a bond root may still be used after a newer one replaced it.
/// Time enough to make a proof; every bond that leaves waits this long.
pub const ROOT_LIFE_MS: u64 = HOUR;
/// Most roots kept at once, so a flood of bonds coming and going cannot
/// make state grow without end. A flood can still push a root out
/// early; the prover then starts again.
pub const MAX_ROOTS: usize = 4096;
/// Denominations, so amounts do not tell notes apart more than needed.
pub const DENOMINATIONS: [u64; 4] = [
    MICRO_PER_BHRAM,
    5 * MICRO_PER_BHRAM,
    25 * MICRO_PER_BHRAM,
    100 * MICRO_PER_BHRAM,
];
/// Most claims one note, and most harmed claims one bond, can collect.
pub const MAX_CLAIMS: usize = 1024;
/// Steps of due work in one block.
pub const MAX_STEPS: u32 = bhram_offline::params::MAX_STEPS_PER_BLOCK;

pub fn epoch_of(now_ms: u64) -> u32 {
    u32::try_from(now_ms / EPOCH_MS).unwrap_or(u32::MAX)
}
/// Most notes of one bond alive at one moment: a life touches this many
/// epochs, each with every slot used.
pub fn live_notes(p: &Params) -> u64 {
    (p.tier(TIER).zero_ms.div_ceil(EPOCH_MS) + 1) * u64::from(SLOTS)
}
/// The fixed bond: the owner's multiple of the most that can be alive.
pub fn bond_amount(p: &Params) -> u64 {
    let t = p.tier(TIER);
    t.limit
        .saturating_mul(t.bond_ratio)
        .saturating_mul(live_notes(p))
}
/// Part of a cut bond that nobody can claim.
pub fn penalty(p: &Params) -> u64 {
    let t = p.tier(TIER);
    t.limit
        .saturating_mul(t.penalty_ratio.min(t.bond_ratio))
        .saturating_mul(live_notes(p))
}
/// Most a note may be worth at `now_ms`. Zero before it was issued.
pub fn value_limit(p: &Params, issued_ms: u64, now_ms: u64) -> u64 {
    now_ms
        .checked_sub(issued_ms)
        .map_or(0, |age| p.age_limit(TIER, age))
}
/// Last moment a claim is taken.
pub fn deadline(p: &Params, issued_ms: u64) -> u64 {
    p.deadline(TIER, issued_ms)
}
/// From a moment on which nothing more can be armed under a bond until
/// nothing armed under it can still be claimed and paid.
pub fn drain_ms(p: &Params) -> u64 {
    p.release(TIER, 0, false)
}
