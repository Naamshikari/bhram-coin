//! The Rust wallet as Kotlin and Swift see it.
//!
//! No rule about money lives here. This crate translates types, carries an
//! offline payment over the phone's radios (`talk`), and adds one rule: what
//! a passcode must look like. Everything both apps need is here once, so
//! that Kotlin and Swift hold only screens and hardware. Calls can take up
//! to a few seconds, so an app makes them away from its screen thread.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod art;
mod chip;
mod codes;
mod contracts;
mod device;
mod island;
mod join;
mod live;
mod net;
mod route;
mod talk;
mod types;
mod vaults;
mod view;
mod wallet;
mod watch;

pub use art::*;
pub use chip::*;
pub use codes::*;
pub use contracts::*;
pub use device::*;
pub use island::*;
pub use join::*;
pub use live::*;
pub use net::*;
pub use route::*;
pub use talk::*;
pub use types::*;
pub use vaults::*;
pub use view::*;
pub use wallet::*;
pub use watch::*;

uniffi::setup_scaffolding!();

use bhram_wallet::WalletError;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PhoneError {
    /// `code` is stable; `text` is for the person.
    #[error("{text}")]
    Wallet { code: String, text: String },
    #[error("{text}")]
    WeakPasscode { text: String },
    #[error("{text}")]
    Transfer { text: String },
}
impl From<WalletError> for PhoneError {
    fn from(e: WalletError) -> Self { Self::Wallet { code: e.code().into(), text: e.to_string() } }
}
impl From<bhram_offline::Error> for PhoneError {
    fn from(e: bhram_offline::Error) -> Self { Self::Transfer { text: e.to_string() } }
}
pub(crate) type Result<T> = core::result::Result<T, PhoneError>;

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|_| PhoneError::from(WalletError::Internal("no system randomness")))?;
    Ok(b)
}
pub(crate) fn genesis_of(hex: &str) -> Result<bhram_core::GenesisHash> {
    hex.parse().map_err(|_| PhoneError::from(WalletError::Internal("the genesis hash is not valid")))
}
pub(crate) fn broken<T>(_: T) -> PhoneError { WalletError::Internal("restart the app").into() }
