//! The law kernel. See docs/LAW-KERNEL.md.
//!
//! [`check_block`] looks at a block from outside: the books before and
//! after it, the notes that disappeared and appeared, and the block's
//! transactions. It does its own sums and decides for itself who may spend
//! what, and takes no answer of the ledger or the script gate for granted.
//! A block that breaks a law is refused, whatever rules are in force.
//!
//! [`rules`] says what new rules can be: data about modules, never about a
//! note, an owner or a law. [`exit`] is the rate at which money leaves a
//! module.
//!
//! No part of this crate can be changed by a vote. It trusts `bhram-core`
//! for hashes, encodings and the signatures behind `Tx::signers`.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod exit;
mod money;
pub mod rules;
mod spend;

pub use money::{
    check_block, Books, BucketBook, Change, Flows, Holding, Punished, Records, Release,
};
pub use rules::{ModuleRule, RuleChange};

use std::fmt;

/// 369,000,000 BHRAM in micro. Written down here a second time on purpose.
pub const CAP: u64 = 369_000_000 * 1_000_000;

/// A law and what broke it. The block is refused; no rule can allow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breach {
    /// Money appeared or vanished.
    FromNothing(&'static str),
    /// More than 369,000,000 BHRAM.
    AboveTheCap,
    /// A coin left its owner without what its owner's rule asks for.
    WithoutItsOwner(&'static str),
    /// Something final was changed.
    NotFinal(&'static str),
    /// A module paid out more than it holds or faster than it may.
    Exit(&'static str),
}
impl fmt::Display for Breach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FromNothing(w) => write!(f, "nothing comes from nothing: {w}"),
            Self::AboveTheCap => f.write_str("never more than 369,000,000 BHRAM"),
            Self::WithoutItsOwner(w) => write!(f, "no coin leaves its owner without his rule: {w}"),
            Self::NotFinal(w) => write!(f, "final stays final: {w}"),
            Self::Exit(w) => write!(f, "a module pays only what it holds, at its rate: {w}"),
        }
    }
}
impl std::error::Error for Breach {}
