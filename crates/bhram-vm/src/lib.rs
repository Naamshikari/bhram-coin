//! BHRAM Core: what a BHRAM Script program is once compiled.
//!
//! * [`Package`]: one contract, with one canonical encoding.
//! * [`verify()`]: rechecks everything that matters from the bytes alone.
//!   It does not trust the compiler and does not know it exists.
//! * [`run()`]: executes one action. It never panics and never does more
//!   work than the cost the verifier computed, and it repeats the rules
//!   about coins while running instead of relying on the verifier.
//!
//! The written meaning is in `docs/BHRAM-SCRIPT.md`; this crate follows
//! it. There are no floats, no recursion, no calls into other contracts,
//! and no value that stands for "the caller".
#![forbid(unsafe_code)]

pub mod code;
pub mod cost;
pub mod fees;
pub mod run;
pub mod types;
pub mod verify;

pub use code::{Block, Instr, Op, Reg};
pub use run::{run, Entry, Env, Instance, NoStorage, Outcome, Payment, Storage, Trap};
pub use types::*;
pub use verify::{verify, VerifyError};

/// Version of this bytecode. A package states the version it was made
/// for and keeps that meaning for ever.
pub const CORE_VERSION: u16 = 1;

// Limits. Over any of them a package is refused.
pub const MAX_PACKAGE_BYTES: usize = 48 * 1024;
pub const MAX_NAME_BYTES: usize = 40;
pub const MAX_TEXT_BYTES: usize = 200;
pub const MAX_TEXTS: usize = 256;
pub const MAX_FUNCS: usize = 64;
pub const MAX_ACTIONS: usize = 32;
pub const MAX_FIELDS: usize = 32;
pub const MAX_PARAMS: usize = 16;
pub const MAX_RESULTS: usize = 8;
pub const MAX_REGS: usize = 1024;
pub const MAX_INSTRS: usize = 8192;
pub const MAX_BLOCK_DEPTH: usize = 12;
pub const MAX_CALL_DEPTH: usize = 12;
/// Longest `Bytes<n>`.
pub const MAX_BYTES: u16 = 1024;
pub const MAX_LOOP: u32 = 1024;
pub const MAX_ASSETS: usize = 8;
pub const MAX_MAPS: usize = 8;
pub const MAX_TYPE_DEPTH: u32 = 8;
/// Largest value a register may hold, in cells of 32 bytes.
pub const MAX_VALUE_CELLS: u64 = 1024;
/// All registers of a call chain together.
pub const MAX_MEMORY_CELLS: u64 = 32 * 1024;
/// Encoded terms and state of a contract, each.
pub const MAX_STATE_BYTES: u64 = 12 * 1024;
pub const MAX_MAP_KEY_BYTES: u64 = 64;
pub const MAX_MAP_VALUE_BYTES: u64 = 1024;
pub const MAX_ACTION_COST: u64 = 2_000_000;
/// Payments and changed map entries of one call.
pub const MAX_PAYMENTS: usize = 64;
pub const MAX_WRITES: usize = 64;
pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;
pub const MIN_UPGRADE_DELAY_MS: u64 = 7 * DAY_MS;
pub const MAX_UPGRADE_DELAY_MS: u64 = 365 * DAY_MS;
pub const MAX_ASSET_DECIMALS: u8 = 12;
/// Room so that no sum of two supplies can overflow.
pub const MAX_ASSET_CAP: u64 = 1 << 62;

/// What a function touches beyond its parameters.
pub mod effect {
    pub const TIME: u8 = 1;
    pub const SIGNERS: u8 = 2;
    pub const SUPPLY: u8 = 4;
    pub const MAPS: u8 = 8;
    pub const PAY: u8 = 16;
    pub const ALL: [(u8, &str); 5] = [
        (TIME, "time"),
        (SIGNERS, "signers"),
        (SUPPLY, "supply"),
        (MAPS, "maps"),
        (PAY, "pay"),
    ];
}
