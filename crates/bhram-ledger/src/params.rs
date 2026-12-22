//! Ledger-only numbers. Everything the owner fixed is in
//! `bhram_core::params`; amounts here are micro-BHRAM.

pub use bhram_core::params::*;

pub const YEAR_MS: u64 = 365 * 24 * 3600 * 1000;

pub const MIN_BOND: u64 = 1_000 * MICRO_PER_BHRAM;
pub const MIN_STAKE: u64 = 10 * MICRO_PER_BHRAM;
/// Evidence is accepted for votes of the current epoch and this many
/// epochs before it.
pub const EVIDENCE_EPOCHS: u64 = 2;
/// Epochs between asking for a bond or stake back and getting it. A
/// leaving validator still decides the block that opens the next epoch,
/// so its last possible vote is in epoch `asked + 1`. Two more epochs of
/// evidence, plus one, and no evidence against it can still be accepted
/// on the day the money can leave.
pub const UNBONDING_EPOCHS: u64 = EVIDENCE_EPOCHS + 2;
pub const MAX_UNBONDS_PER_VALIDATOR: usize = 16;
pub const MAX_OLD_KEYS: usize = 8;
/// Evidence is free, so a block carries only a few.
pub const MAX_EVIDENCE_PER_BLOCK: u32 = 4;
/// A validator that signed nothing in this many epochs in a row leaves
/// the set, without loss, until it bonds again; otherwise seats of
/// machines that are gone for good would one day stop the network. Long
/// on purpose: cutting honest validators off for an hour must not be a
/// way to gain weight. An epoch counts only with enough blocks in it.
pub const DORMANT_EPOCHS: u8 = 24;
pub const DORMANT_MIN_BLOCKS: u64 = 10;

/// Consecutive blocks are at least this far apart by timestamp.
pub const MIN_BLOCK_MS: u64 = 1_000;
/// Year 2286, the same bound script times have.
pub const MAX_TIME_MS: u64 = bhram_core::lock::MAX_TIME_MS;

/// A leader chain counts from this many blocks and this many epoch
/// boundaries after it was registered. One element by somebody honest in
/// between is enough to make choosing a chain to suit a draw useless.
pub const CHAIN_LEAD_HEIGHTS: u64 = 32;
pub const CHAIN_LEAD_EPOCHS: u64 = 2;
/// Registering a chain is free, so few per block.
pub const MAX_CHAINS_PER_BLOCK: u32 = 4;
/// Leader chains inside zones have numbers from here on, so the same key
/// never shows one element on two networks.
pub const ZONE_CHAIN_NUMBERS: u32 = 1 << 31;

/// With more than 100 bonded validators the seats are drawn this often.
/// Rarely on purpose: a cheater below a third needs luck to win a third
/// of the seats, and every draw is another try.
pub const DRAW_MS: u64 = 24 * 3600 * 1000;

pub const MIN_EPOCH_MS: u64 = 60_000;
pub const MAX_EPOCH_MS: u64 = 24 * 3600 * 1000;

#[cfg(feature = "testnet")]
pub mod faucet {
    use super::MICRO_PER_BHRAM;
    pub const PER_DRAW: u64 = 100 * MICRO_PER_BHRAM;
    pub const PER_ADDRESS: u64 = 1_000 * MICRO_PER_BHRAM;
    pub const PER_BLOCK: u64 = 1_000 * MICRO_PER_BHRAM;
}
