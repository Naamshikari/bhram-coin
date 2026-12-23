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
/// Denominations, so amounts do not tell notes apart more than needed.
pub const DENOMINATIONS: [u64; 4] = [
    MICRO_PER_BHRAM,
    5 * MICRO_PER_BHRAM,
    25 * MICRO_PER_BHRAM,
    100 * MICRO_PER_BHRAM,
];
/// Most claims one note, and most harmed claims one bond, can collect.
pub const MAX_CLAIMS: u32 = 1024;
/// Most a claim may take out of the note for its fee: 0.1 BHRAM. All
/// claims a bond collects together then leave more than its largest note
/// in what is kept for the harmed.
pub const MAX_CLAIM_FEE: u64 = 100 * bhram_core::params::MIN_FEE_MICRO;
/// Steps of due work in one block. A block of 4 MiB holds 11 armings, and
/// one note makes at most three steps, so full blocks do not outrun it.
pub const MAX_STEPS: u32 = 96;
/// Slot tags of past epochs removed in one block.
pub const MAX_OLD_TAGS: u32 = 96;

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
/// Part of a cut bond that nobody can claim: one largest note. The rest
/// belongs to the harmed, within [`later_share`].
pub fn penalty(p: &Params) -> u64 {
    p.tier(TIER).limit
}
/// `u / later_share` is what each later claim gets of its amount, with `u`
/// the largest note and `asked` what all later claims ask for together. The
/// claim that proved the copy is paid in full before them.
///
/// The thief's own claims cannot be told from others, so they must never
/// turn his loss into a gain (as `bhram_offline::Params::share`). His stake
/// is the bond `B`; the notes themselves come back with the first claims. If
/// goods worth `K` went to harmed people and he asks for `X` himself, he
/// gets at most `u + X * u / (K + X - B + 3 * u)`, less than `B - K` for
/// every `K` up to `B - 2 * u`.
pub fn later_share(p: &Params, asked: u64) -> u64 {
    let u = p.tier(TIER).limit;
    asked
        .saturating_add(u.saturating_mul(3))
        .saturating_sub(bond_amount(p))
        .max(u)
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
