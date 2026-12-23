//! Ledger-only numbers. Everything the owner fixed is in
//! `bhram_core::params`; amounts here are micro-BHRAM.

pub use bhram_core::params::*;

pub const YEAR_MS: u64 = 365 * 24 * 3600 * 1000;

/// The start, from the owner's paper: the genesis file names one to seven
/// starters who vote without a bond, all with equal weight. How large a
/// bond must be grows with what the emission has minted. Test coins from
/// the faucet do not count, or anybody could end the start with them.
///
/// Seven starting keys can be one person. Nothing on a chain can tell.
pub const BOND_LEVELS: [(u64, u64); 4] = [
    (0, 0),
    (100_000 * MICRO_PER_BHRAM, 100 * MICRO_PER_BHRAM),
    (START_ENDS, 1_000 * MICRO_PER_BHRAM),
    (10_000_000 * MICRO_PER_BHRAM, 10_000 * MICRO_PER_BHRAM),
];
/// Minted by then, the starters' privilege is over by itself.
pub const START_ENDS: u64 = 1_000_000 * MICRO_PER_BHRAM;
/// A starter's weight at least, and the least a newcomer must bond even
/// while the minimum is 0: seats for nothing would let one person take
/// as many as it likes.
pub const START_BOND: u64 = 100 * MICRO_PER_BHRAM;
/// The minimum rose and enough have reached it: those who met only the old
/// one keep their seat this long.
pub const RAISE_GRACE_MS: u64 = 7 * DAY_MS;
pub const DAY_MS: u64 = 24 * 3600 * 1000;

/// The minimum bond when this much has been minted.
pub fn min_bond(minted: u64) -> u64 {
    let level = BOND_LEVELS.iter().rev().find(|(from, _)| minted >= *from);
    level.map_or(0, |l| l.1)
}

pub const MIN_STAKE: u64 = 10 * MICRO_PER_BHRAM;
/// Raw module proofs are kept in pieces, and asked for, this long: enough
/// to check any recent one again. The records are kept for good.
pub const PROOFS_KEPT_MS: u64 = 30 * DAY_MS;
/// Evidence is accepted for votes of the last seven days, and at least of
/// the current epoch and this many before it: a network that stood still
/// for a week still punishes what happened just before.
///
/// Seven days, because somebody who pays or is paid offline, or a wallet
/// that was away, may see the second of two votes only days later. A
/// wallet must not start from a validator set older than this.
pub const EVIDENCE_MS: u64 = 7 * DAY_MS;
pub const EVIDENCE_EPOCHS: u64 = 2;
/// Between asking for a bond or stake back and getting it: both of these
/// must have passed. A leaving validator still decides the block that
/// opens the next epoch, so its last possible vote is in epoch
/// `asked + 1`. While evidence against it could still arrive, the money
/// is still there.
pub const UNBONDING_EPOCHS: u64 = EVIDENCE_EPOCHS + 2;
pub fn unbonding_ms(epoch_ms: u64) -> u64 {
    EVIDENCE_MS.saturating_add(epoch_ms.saturating_mul(3))
}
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
/// Catching up is free too, so a step must skip at least this many
/// heights: hours, not blocks.
pub const CATCH_UP_MIN: u32 = 1 << 14;
/// Registering a chain is free, so few per block.
pub const MAX_CHAINS_PER_BLOCK: u32 = 4;
/// Leader chains inside zones have numbers from here on, so the same key
/// never shows one element on two networks.
pub const ZONE_CHAIN_NUMBERS: u32 = 1 << 31;
/// Number of the first leader chains of a network that starts at
/// `time_ms`: minutes since 1970. A chain's elements follow from the key
/// and this number, so a network started again shows new ones. Numbers
/// below that of the network are refused.
pub fn chain_number(time_ms: u64) -> u32 {
    u32::try_from(time_ms / 60_000).unwrap_or(u32::MAX)
}
/// Starters a genesis file may name; in a zone they are its witnesses.
pub const MAX_STARTERS: usize = 7;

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
    /// In the life of a network: 1 % of all there can ever be, so that
    /// test coins cannot use up what the emission has to give.
    pub const TOTAL: u64 = super::SUPPLY_CAP_MICRO / 100;
}
