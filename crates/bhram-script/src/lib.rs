//! The gate for BHRAM's four locks.
//!
//! [`check_spends`] is the one gate every spend of an ordinary note
//! passes. The ledger calls it once per transaction, and nothing else in
//! the program may decide whether such a note can be spent. Contracts are
//! written in the language of `bhram-lang` and run by `bhram-programs`;
//! its tests write the four locks as contracts and compare the answers.
#![no_std]
#![forbid(unsafe_code)]

pub mod gate;

pub use gate::{check_spends, draw, drawable, BlockContext, GateError};
