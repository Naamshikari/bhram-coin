//! BHRAM Script.
//!
//! [`check_spends`] is the one gate every spend passes. The ledger calls
//! it once per transaction, and nothing else in the program may decide
//! whether a note can be spent.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod gate;

pub use gate::{check_spends, draw, drawable, BlockContext, GateError};
