//! BHRAM's vote on online payments: every rule of
//! docs/CHRONOFOLD-VOTE.md, under the names it has there (W1, M1, C3,
//! P3, S2 ...). docs/VOTE-ENGINE.md says how a node uses this.
//!
//! Kernel code (7b): pure and deterministic. No clock, disk, network,
//! randomness or float; times come in as numbers, and what has to be on
//! disk before something is sent comes out as a [`member::Step`].
//!
//! [`records::Records`] is the shared part that every node computes from
//! the blocks. [`member::Member`] is one member's book. A
//! [`counter::Counter`] adds up votes. [`wallet::Purse`] is the payer's
//! and payee's part.
#![no_std]
#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::cloned_ref_to_slice_refs
    )
)]

extern crate alloc;
#[cfg(test)]
#[macro_use]
extern crate std;

pub mod bits;
mod codec;
pub mod count;
pub mod counter;
pub mod eras;
pub mod fate;
pub mod keeper;
pub mod list;
pub mod map;
pub mod member;
pub mod records;
pub mod streams;
pub mod tree;
pub mod types;
pub mod vote;
pub mod wallet;

#[cfg(any(test, feature = "sim"))]
pub mod sim;
#[cfg(test)]
mod tests;
