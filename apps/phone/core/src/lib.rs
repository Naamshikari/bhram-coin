//! The Rust wallet as Kotlin and Swift see it.
//!
//! No rule about money lives here. This crate translates types, keeps the
//! key that belongs to this one phone, and adds one rule: what a passcode
//! must look like. Calls can take up to a second or so, so an app makes them
//! away from its screen thread.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod device;
mod handover;
mod types;
mod wallet;

pub use device::*;
pub use handover::*;
pub use types::*;
pub use wallet::*;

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

/// Fresh random bytes from the system generator.
pub(crate) fn random<const N: usize>() -> Result<zeroize::Zeroizing<[u8; N]>> {
    let mut b = zeroize::Zeroizing::new([0u8; N]);
    getrandom::fill(b.as_mut_slice()).map_err(|_| PhoneError::from(WalletError::Internal("no system randomness")))?;
    Ok(b)
}
pub(crate) fn genesis_of(hex: &str) -> Result<bhram_core::GenesisHash> {
    hex.parse().map_err(|_| PhoneError::from(WalletError::Internal("the genesis hash is not valid")))
}
pub(crate) fn broken<T>(_: T) -> PhoneError { WalletError::Internal("restart the app").into() }
