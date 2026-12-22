//! Numbers of the self-naming note. Life, freshness, wallet age, claim
//! time, settlement, bond and penalty ratios come from bhram-offline's
//! [`Params::V1`]; windows, slots and denominations are chosen here
//! (docs/SELFNAME.md, section 5).

use bhram_core::params::MICRO_PER_BHRAM;
pub use bhram_offline::{Params, Tier};

const MINUTE: u64 = 60_000;

/// Slot tags per bond and window.
pub const SLOTS: u32 = 2;
pub const SLOT_BITS: usize = 1;
const _: () = assert!(SLOTS == 1 << SLOT_BITS);
/// Depth of each tier's bond tree.
pub const BOND_DEPTH: usize = 20;
/// Bond roots an arming may use: the newest few, and none from before
/// the last removal of a bond.
pub const ROOT_WINDOW: usize = 16;
/// The owner's decision of 22 Dec: a no-chip note lives 30 minutes.
pub const PLAIN_LIFE_MS: u64 = 30 * MINUTE;

pub const fn window_ms(t: Tier) -> u64 {
    match t {
        Tier::Plain => 10 * MINUTE,
        Tier::Chip => 120 * MINUTE,
    }
}
pub fn life_ms(p: &Params, t: Tier) -> u64 {
    match t {
        Tier::Plain => PLAIN_LIFE_MS,
        Tier::Chip => p.zero_ms,
    }
}
/// Windows whose notes can be alive at one moment.
pub fn live_windows(p: &Params, t: Tier) -> u64 {
    life_ms(p, t).div_ceil(window_ms(t))
}
pub fn denominations(t: Tier) -> &'static [u64] {
    const PLAIN: [u64; 3] = [MICRO_PER_BHRAM, 5 * MICRO_PER_BHRAM, 25 * MICRO_PER_BHRAM];
    const CHIP: [u64; 4] = [
        MICRO_PER_BHRAM,
        5 * MICRO_PER_BHRAM,
        25 * MICRO_PER_BHRAM,
        100 * MICRO_PER_BHRAM,
    ];
    match t {
        Tier::Plain => &PLAIN,
        Tier::Chip => &CHIP,
    }
}
/// Fixed bond of a tier: the owner's multiple of the most that can be
/// alive at once (largest note, every slot of every live window).
pub fn bond_amount(p: &Params, t: Tier) -> u64 {
    let tp = p.tier(t);
    tp.limit
        .saturating_mul(tp.bond_ratio)
        .saturating_mul(u64::from(SLOTS))
        .saturating_mul(live_windows(p, t))
}
/// Part of a cut bond that nobody can claim.
pub fn penalty(p: &Params, t: Tier) -> u64 {
    let tp = p.tier(t);
    let bond = u128::from(bond_amount(p, t));
    u64::try_from(bond * u128::from(tp.penalty_ratio) / u128::from(tp.bond_ratio.max(1)))
        .unwrap_or(u64::MAX)
}
pub fn window_of(t: Tier, now_ms: u64) -> u64 {
    now_ms / window_ms(t)
}
pub fn issued_ms(t: Tier, window: u32) -> u64 {
    u64::from(window).saturating_mul(window_ms(t))
}
/// Most a note of this tier may be worth at `now_ms`.
pub fn value_limit(p: &Params, t: Tier, window: u32, now_ms: u64) -> u64 {
    let issued = issued_ms(t, window);
    if now_ms < issued {
        return 0;
    }
    let age = now_ms - issued;
    match t {
        Tier::Plain => {
            if age < PLAIN_LIFE_MS {
                p.plain.limit
            } else {
                0
            }
        }
        Tier::Chip => p.age_limit(p.chip.limit, age),
    }
}
/// Last moment a claim is taken.
pub fn deadline(p: &Params, t: Tier, window: u32) -> u64 {
    issued_ms(t, window)
        .saturating_add(life_ms(p, t))
        .saturating_add(p.claim_grace_ms)
}
/// From the removal of a bond from the tree until nothing armed under it
/// can still be claimed and paid.
pub fn drain_ms(p: &Params, t: Tier) -> u64 {
    window_ms(t)
        .saturating_add(life_ms(p, t))
        .saturating_add(p.claim_grace_ms)
        .saturating_add(p.settle_ms)
}
