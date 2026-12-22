//! The wallet for browsers. No rule about money lives here: this file only
//! turns JavaScript values into calls of `bhram-wallet` and back.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing,
    clippy::arithmetic_side_effects)]

#[cfg(target_arch = "wasm32")]
mod border;
#[cfg(target_arch = "wasm32")]
mod host;
#[cfg(target_arch = "wasm32")]
pub use border::*;
