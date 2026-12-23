//! What programs cost on the network. The ledger module enforces these
//! numbers; tools use the same functions to show them beforehand.

use crate::{Asset, Package};

/// Smallest fee of any transaction, micro-BHRAM.
pub const MIN_FEE: u64 = bhram_core::params::MIN_FEE_MICRO;
/// Units of cost in one unit of the ledger's verification work, which
/// is about a millisecond.
pub const COST_PER_UNIT: u64 = 100_000;
/// micro-BHRAM = cost / 100.
pub const COST_PER_MICRO: u64 = 100;
/// Besides the program itself: loading, checking, storing.
pub const COST_PER_STEP: u64 = 20_000;
pub const COST_PER_CODE_BYTE: u64 = 4;
pub const COST_PER_NOTE: u64 = 3_000;
pub const VERIFY_COST_PER_BYTE: u64 = 100;
/// Price of a byte in the table. For contracts and map entries it is a
/// deposit that comes back; for packages and assets, which stay for
/// ever, it is part of the fee.
pub const STORAGE_PER_BYTE: u64 = 100;
/// Table overhead of a record.
pub const RECORD_BYTES: u64 = 200;

fn n(x: usize) -> u64 {
    u64::try_from(x).unwrap_or(u64::MAX)
}

/// Fee of publishing this many bytes.
pub fn publish(bytes: usize) -> u64 {
    let storage = n(bytes)
        .saturating_add(2 * RECORD_BYTES)
        .saturating_mul(STORAGE_PER_BYTE);
    MIN_FEE
        .saturating_add(storage)
        .saturating_add(publish_cost(bytes) / COST_PER_MICRO)
}
pub fn publish_cost(bytes: usize) -> u64 {
    n(bytes).saturating_mul(VERIFY_COST_PER_BYTE)
}
/// Cost of one step of a run around the action's own cost.
pub fn step_cost(package: u64, state_max: u64, args: usize) -> u64 {
    package
        .saturating_add(state_max)
        .saturating_add(n(args))
        .saturating_mul(COST_PER_CODE_BYTE)
        .saturating_add(COST_PER_STEP)
}
/// Cost of a run with this many asset notes, before its steps.
pub fn run_cost(notes: usize) -> u64 {
    n(notes)
        .saturating_add(4)
        .saturating_mul(COST_PER_NOTE)
        .saturating_add(COST_PER_STEP)
}
/// Fee of a run of this total cost that creates `assets` new assets.
pub fn run(cost: u64, assets: u64) -> u64 {
    MIN_FEE
        .saturating_add(cost.div_ceil(COST_PER_MICRO))
        .saturating_add(
            assets
                .saturating_mul(RECORD_BYTES)
                .saturating_mul(STORAGE_PER_BYTE),
        )
}
/// Refundable deposit of a contract, by the largest size it can have.
pub fn contract_deposit(terms: usize, state_max: u64, holds: usize, assets: usize) -> u64 {
    n(terms)
        .saturating_add(state_max)
        .saturating_add(n(holds).saturating_mul(8))
        .saturating_add(n(assets).saturating_mul(32))
        .saturating_add(2 * RECORD_BYTES)
        .saturating_mul(STORAGE_PER_BYTE)
}
/// Refundable deposit of a map entry.
pub fn entry_deposit(key: usize, value_max: u64) -> u64 {
    n(key)
        .saturating_add(value_max)
        .saturating_add(RECORD_BYTES)
        .saturating_mul(STORAGE_PER_BYTE)
}

/// Largest encoded state of a package.
pub fn state_bytes(p: &Package) -> u64 {
    let sizes = p.sizes();
    p.state
        .iter()
        .fold(0, |s, f| sizes.measure(&f.ty).bytes.saturating_add(s))
}
pub fn own_assets(p: &Package) -> u64 {
    n(p.assets
        .iter()
        .filter(|a| matches!(a, Asset::Own { .. }))
        .count())
}
