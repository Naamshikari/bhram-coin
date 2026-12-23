//! What programs cost on the network. The ledger module enforces these
//! numbers; tools use the same functions to show them beforehand.

use crate::{Asset, Field, Func, Package, Type};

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
/// Loading a value: reading, copying and writing each cell of it. Many
/// cells can come from few bytes.
pub const COST_PER_CELL: u64 = 12;
pub const COST_PER_NOTE: u64 = 3_000;
/// Most work the `deposit` of a contract may be for a payment into it. The
/// payer's program pays for this much, whoever the receiver is.
pub const DOOR_COST: u64 = COST_PER_UNIT;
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
/// Cost of one step of a run around [`call_cost`]. `load` is
/// [`load_cost`] of the package.
pub fn step_cost(package: u64, load: u64, args: usize) -> u64 {
    package
        .saturating_add(n(args))
        .saturating_mul(COST_PER_CODE_BYTE)
        .saturating_add(load)
        .saturating_add(COST_PER_STEP)
}
fn loading(p: &Package, fields: &[&[Field]]) -> u64 {
    let sizes = p.sizes();
    fields.iter().flat_map(|f| f.iter()).fold(0, |s, f| {
        let m = sizes.measure(&f.ty);
        s.saturating_add(m.bytes.saturating_mul(COST_PER_CODE_BYTE))
            .saturating_add(m.cells.saturating_mul(COST_PER_CELL))
    })
}
/// Loading and storing the terms and the state at their largest.
pub fn load_cost(p: &Package) -> u64 {
    loading(p, &[&p.terms, &p.state])
}
/// What an action costs with its arguments at their largest. Their bytes
/// are in [`step_cost`].
pub fn call_cost(p: &Package, f: &Func) -> u64 {
    let sizes = p.sizes();
    f.params.iter().fold(f.cost, |s, q| {
        s.saturating_add(sizes.cells(&q.ty).saturating_mul(COST_PER_CELL))
    })
}
/// Asset notes a call needs at least: one for each coin it is given that
/// is not BHRAM.
pub fn notes_needed(p: &Package, f: &Func) -> usize {
    let foreign = |q: &&Field| match q.ty {
        Type::Coin(a) => p.assets.get(usize::from(a)) != Some(&Asset::Native),
        _ => false,
    };
    f.params.iter().filter(foreign).count()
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
