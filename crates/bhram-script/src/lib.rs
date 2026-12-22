//! BHRAM Script.
//!
//! [`check_spends`] is the one gate every spend passes. The ledger calls
//! it once per transaction, and nothing else in the program may decide
//! whether a note can be spent.
//!
//! [`lang`] is a small language in which a coin is a linear value: never
//! copied, never lost. It has no loops and no recursion. Release 1
//! accepts only the four lock templates on the payment path: a
//! transaction has no field that could carry a program, so a program
//! written by a user cannot govern money. [`templates`] writes each lock
//! as a program, and the tests run both and compare the answers.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod gate;
pub mod lang;
pub mod templates;

pub use gate::{check_spends, draw, drawable, BlockContext, GateError};
pub use lang::{check_program, run, HostInputs, LangError, Outcome};
