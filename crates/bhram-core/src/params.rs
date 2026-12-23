//! The one place protocol numbers are written down.

/// Bound into every hash and signature through the domain separator.
pub const NETWORK_ID: &str = "bhram-testnet-4";
pub const PROTOCOL_VERSION: u16 = 2;

pub const DECIMALS: u32 = 6;
pub const MICRO_PER_BHRAM: u64 = 1_000_000;
pub const SUPPLY_CAP_BHRAM: u64 = 369_000_000;
/// No [`crate::Amount`] can hold more than this.
pub const SUPPLY_CAP_MICRO: u64 = SUPPLY_CAP_BHRAM * MICRO_PER_BHRAM;

/// Yearly emission as a share of the supply still unissued: 3.69%.
pub const EMISSION_ANNUAL_BPS: u64 = 369;
pub const BPS: u64 = 10_000;

pub const FEE_BURN_BPS: u64 = 5_000;
pub const FEE_INSURANCE_BPS: u64 = 1_000;
pub const FEE_VALIDATOR_BPS: u64 = 4_000;
const _: () = assert!(FEE_BURN_BPS + FEE_INSURANCE_BPS + FEE_VALIDATOR_BPS == BPS);

/// Epoch pool: signed votes / online duty by stake.
pub const POOL_VOTES_BPS: u64 = 8_000;
pub const POOL_DUTY_BPS: u64 = 2_000;
const _: () = assert!(POOL_VOTES_BPS + POOL_DUTY_BPS == BPS);

/// While fewer than this many validators exist, at most
/// [`SMALL_SET_PAYOUT_BPS`] of an epoch pool may be paid out in total.
pub const FULL_PAYOUT_MIN_VALIDATORS: usize = 7;
pub const SMALL_SET_PAYOUT_BPS: u64 = 1_000;

pub const MAX_VALIDATORS: usize = 100;
/// Block timestamps are unix milliseconds.
pub const BLOCK_TIME_TARGET_MS: u64 = 1_500;
pub const HEARTBEAT_MS: u64 = 60_000;

/// The furthest a transaction's end may lie after the block that takes it:
/// 24 hours of block time, for every kind and any number of signers. So a
/// wallet restored from its words knows when a payment it has forgotten can
/// no longer happen, and a signature is not good for another year.
pub const MAX_TX_LIFE_MS: u64 = 24 * 60 * 60 * 1_000;

/// Smallest fee for kinds that pay one: 0.001 BHRAM.
pub const MIN_FEE_MICRO: u64 = 1_000;

/// Price of a byte that stays in the ledger: 0.00001 BHRAM, on top of the
/// smallest fee. See [`crate::notes_fee`].
pub const STATE_BYTE_MICRO: u64 = 10;
/// So much more than it removes a payment may leave without paying for
/// it: two plain notes. Paying one person, with change, is within.
pub const FREE_STATE_BYTES: u64 = 146;

/// Most a payment out of an allowance with a payee list may give away in
/// fees: 0.1 BHRAM. The spender chooses the fee, and must not be able to
/// empty the budget that way.
pub const MAX_BUDGET_FEE_MICRO: u64 = 100 * MIN_FEE_MICRO;

/// Time between a recovery entering the chain and taking effect, during
/// which the normal keys can cancel it: 7 days.
pub const RECOVERY_WAIT_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
/// Most a recovery may give away in fees: 0.1 BHRAM. The backup key
/// alone must not be able to spend anything else before the wait is over.
pub const MAX_RECOVERY_FEE_MICRO: u64 = 100 * MIN_FEE_MICRO;

pub const MAX_TX_INPUTS: usize = 64;
pub const MAX_TX_OUTPUTS: usize = 64;
pub const MAX_TX_SIGNERS: usize = 16;
pub const MAX_MULTI_KEY_MEMBERS: usize = 16;
pub const MAX_PAYEES: usize = 16;
/// A hashlock's secret has exactly this length. If any were allowed here
/// or on the other chain of a swap, one side could pick a secret that only
/// it can use.
pub const PREIMAGE_BYTES: usize = 32;
/// Size of the pieces a block body is committed in.
pub const BODY_CHUNK_BYTES: usize = 1024;
pub const MAX_DUTY_ANSWER_BYTES: usize = 4096;
/// Room for the largest module proof with its notes and signers.
pub const MAX_TX_BYTES: usize = 416 * 1024;
/// Largest raw module proof; refused while decoding, before it is copied.
/// A private pool proof is about 159 KB, the proof that arms a self-naming
/// note about 210 KB, and arming one with money of the pool carries both.
pub const MAX_MODULE_PROOF_BYTES: usize = 392 * 1024;
/// Largest statement of a module proof that paid checking can show.
pub const MAX_STATEMENT_BYTES: usize = 1024;
/// Transaction kinds that belong to ledger modules: 32 to 37 private pool,
/// 38, 39 and 47 to 55 zones, 40 to 46 offline cash, 56 to 63 programs,
/// 64 to 71 islands, 72 to 79 self-naming notes. The rest is free.
pub const MODULE_KINDS: core::ops::RangeInclusive<u8> = 32..=95;
/// Largest published change of the rules, see `bhram-law`.
pub const MAX_RULES_BYTES: usize = 64 * 1024;
/// Publishing one costs at least this: 1 BHRAM.
pub const RULES_FEE_MICRO: u64 = MICRO_PER_BHRAM;
pub const MAX_BLOCK_TXS: usize = 4_096;
pub const MAX_BLOCK_BYTES: usize = 4 * 1024 * 1024;
