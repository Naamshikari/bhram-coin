//! All wallet logic, once. Screens and the command line only call this.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic,
    clippy::indexing_slicing, clippy::arithmetic_side_effects, clippy::string_slice))]

pub mod amount;
pub mod coins;
pub mod error;
pub mod request;
pub mod vault;
pub mod words;

pub use error::{Result, WalletError};
pub use words::{word_list, Secret};
