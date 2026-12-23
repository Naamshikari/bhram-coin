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

mod closing;
pub mod duty;
pub mod emergency;
pub mod emission;
mod error;
pub mod genesis;
pub mod light;
pub mod module;
mod outlook;
mod paid;
pub mod params;
pub mod recovery;
mod snapshot;
mod state;
mod table;
#[cfg(feature = "testkit")]
pub mod testkit;
mod transactions;
pub mod validators;

pub use emergency::{Emergency, LockAsk, LockProof, LockRecord};
pub use error::{Error, Result};
pub use genesis::{Genesis, GenesisValidator};
pub use light::{verify_headers, BlockProof, BookedProof, ModuleProof, NoteMark, NoteProof, Paid, PaidProof};
pub use module::{Module, ModuleId, ModuleVersion};
pub use paid::{evidence_bytes, only_pays, record_bytes, Beside, RecordBody, Voted, MAX_RECORD_BYTES, RETURNED};
pub use outlook::{BondOutlook, NextMinimum};
pub use recovery::{RecoveryProof, RecoveryRecord};
pub use state::{
    EpochSummary, Ledger, Parent, Payout, PayoutReason, Receipt, ReleaseInfo, StakeInfo, Supply,
    TxReceipt, ValidatorInfo,
};
pub use validators::{Member, ValidatorSet};
