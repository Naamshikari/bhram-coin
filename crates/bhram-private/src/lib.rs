//! The BHRAM 2 private pool: money moves in and out in the open, and
//! inside it nobody but the two sides sees who paid whom or how much.
//!
//! * [`circuit`]: what is proven. [`proof`]: how.
//! * [`halves`]: the proof for notes with one-time keys, in two halves.
//! * [`onetime`], [`pay`]: wallet and ledger rule for those notes, switched off.
//! * [`second`]: the second, independent verifier; every proof needs both.
//! * [`trap`]: what a proof of a broken pool looks like, and pays.
//! * [`state`]: what every node keeps, including the turnstile: the pool
//!   can never pay out more than was paid in, even if a proof lied.
//! * [`wallet`], [`keys`], [`sealed`]: the owner's side.
//!
//! See docs/PRIVATE-POOL.md for the choices, their strength and limits.
//! This is a test network without value, and neither the circuit nor
//! this code has had an outside review.
#![forbid(unsafe_code)]

pub mod body;
pub mod circuit;
pub mod error;
pub mod halves;
pub mod hash;
pub mod keys;
#[cfg(feature = "ledger")]
pub mod module;
pub mod onetime;
pub mod pay;
pub mod proof;
pub mod sealed;
pub mod second;
pub mod state;
pub mod trace;
pub mod trap;
pub mod tree;
pub mod wallet;

pub use body::{Body, Compact, FEE_STEPS, FORWARD, KINDS, SHIELD, TRANSFER, UNSHIELD};
pub use error::PoolError;
pub use keys::{PoolAddress, SpendingKey, ViewingKey};
pub use second::{Dispute, DISPUTE};
pub use trap::Trap;
pub use wallet::{shield, PoolWallet, Terms, ToModule};
