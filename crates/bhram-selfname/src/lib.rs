//! Research invention A: the self-naming bonded note (docs/SELFNAME.md).
//!
//! A note is armed online with a zero-knowledge proof. One opening at the
//! tap shows nothing about the payer; two openings for different
//! challenges give the bond secret, which cuts the bond. This prevents
//! no copy; it makes a copy name its maker. Test network, no value, no
//! outside review.
#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod circuit;
pub mod error;
pub mod hardware;
pub mod hash;
pub mod module;
pub mod note;
pub mod proof;
pub mod records;
pub mod rules;
pub mod second;
pub mod state;
pub mod trace;
pub mod tree;
pub mod wallet;

pub use error::{Error, Result};
pub use module::SelfName;
