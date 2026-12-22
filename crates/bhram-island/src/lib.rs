//! Island notes. A test network without value; no outside review yet.
//!
//! A note is locked on chain to one island: seven bonded neighbours, the
//! keepers. Without internet, a payment is *Island-final* once five of
//! them wrote down and signed the first payment they saw for that note.
//! With at most two bad keepers no second payment can get five. Without
//! five, and only for a short time after locking, the payee may accept
//! the payer's bond instead; a copy is then possible but costly.
//! Protocol, limits and model check: docs/ISLAND.md.
//!
//! No clock, no randomness, no files and no network in this crate: the
//! caller passes them in.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod error;
pub mod journal;
pub mod keeper;
pub mod ledger;
pub mod module;
pub mod params;
pub mod payee;
pub mod payer;
pub mod radio;
mod types;

pub use error::{Error, Result};
pub use params::Params;
pub use types::*;
