//! Bonded offline cash.
//!
//! A copy of an offline note cannot be made impossible in software. It
//! is made traceable, public and costly: every hand-over is a signature
//! that names one receiver and one bond, two such signatures to two
//! receivers are a proof, and the proof cuts the bond and flags the
//! wallet for good. Nothing here claims more than that.
//!
//! No clock, no randomness, no files and no network in this crate: the
//! caller passes them in. A test network without value; the code has
//! had no outside review.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod attest;
pub mod chain;
mod error;
pub mod frames;
mod journal;
pub mod ledger;
pub mod module;
pub mod nearby;
pub mod number;
pub mod params;
pub mod proof;
pub mod proximity;
pub mod session;
pub mod testbed;
mod types;

pub use chain::{verify_chain, verify_held, Chain, ReceiverClock};
pub use error::{Error, Result};
pub use journal::{find_copy, Accepted, Diary, Invitation, Journal, OwnWarning, Persist};
pub use params::Params;
pub use proof::{CopyProof, Flag, FlagStore, Offence};
pub use types::*;
