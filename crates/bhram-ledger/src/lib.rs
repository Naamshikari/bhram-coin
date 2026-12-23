//! BHRAM ledger. A test network with no value until outside review.
//!
//! A pure state machine: no clock, no randomness, no floats, no I/O and
//! no hash-map order. The only time it knows is the block timestamp.
//! `Ledger::apply_block` either moves to the next state completely or
//! returns an error and leaves the ledger untouched.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod checking;
mod closing;
pub mod duty;
pub mod emergency;
pub mod emission;
mod error;
pub mod genesis;
pub mod light;
pub mod module;
mod outlook;
pub mod outside;
pub mod params;
pub mod recovery;
pub mod rules;
pub mod seats;
mod snapshot;
mod state;
mod table;
mod transactions;
pub mod validators;

/// The code, seals and draws that [`duty`] and [`checking`] rest on.
pub use bhram_pieces as pieces;
pub use emergency::{Emergency, LockAsk, LockProof, LockRecord};
pub use error::{Error, Result};
pub use genesis::{Genesis, GenesisValidator, ZoneOrigin};
pub use light::{verify_headers, BlockProof, ModuleProof, NoteProof};
pub use module::{Module, ModuleId, ModuleVersion};
pub use outlook::{BondOutlook, NextMinimum};
pub use recovery::{RecoveryProof, RecoveryRecord};
pub use rules::{Rules, RulesProof, RulesRecord, Stop, Why};
pub use state::{
    EpochSummary, Ledger, Parent, Payout, PayoutReason, Receipt, ReleaseInfo, StakeInfo, Supply,
    TxReceipt, ValidatorInfo,
};
pub use validators::{Member, ValidatorSet};
