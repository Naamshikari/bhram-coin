//! The Rust wallet as Kotlin and Swift would see it.
//!
//! No wallet rule lives here. This file only translates types and adds one
//! rule for phones: what a passcode must look like. Calls block for up to a
//! second or so, so an app makes them away from its screen thread.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use bhram_wallet::bhram::Bhram;
use bhram_wallet::host::{self, files::SystemClock, Expect, Node, Reply, Slot, Storage, StorageError, Swap, Unreachable};
use bhram_wallet::node::HttpChain;
use bhram_wallet::{Presence, Secret, Wallet, WalletError};
use pollster::block_on;
use std::sync::{Arc, Mutex, MutexGuard};
use zeroize::Zeroizing;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PhoneError {
    /// `code` is stable; `text` is for the person.
    #[error("{text}")]
    Wallet { code: String, text: String },
    #[error("{text}")]
    WeakPasscode { text: String },
}
impl From<WalletError> for PhoneError {
    fn from(e: WalletError) -> Self { Self::Wallet { code: e.code().into(), text: e.to_string() } }
}
type Result<T> = core::result::Result<T, PhoneError>;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum DeviceError {
    #[error("{reason}")]
    Failed { reason: String },
}
// A crash inside the app's own code arrives here as an error.
impl From<uniffi::UnexpectedUniFFICallbackError> for DeviceError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self { Self::Failed { reason: e.reason } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StoreSlot { Wallet, Guard }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StoreExpect { Anything, Nothing, Digest { sha3_256: Vec<u8> } }

/// Written in Kotlin or Swift: two small records, encrypted with a key held
/// by the phone's security chip and released only after the owner unlocks.
#[uniffi::export(with_foreign)]
pub trait DeviceStore: Send + Sync {
    fn load(&self, slot: StoreSlot) -> core::result::Result<Option<Vec<u8>>, DeviceError>;
    /// Compare and replace in one step. False: something else was stored.
    fn swap(&self, slot: StoreSlot, expect: StoreExpect, new: Vec<u8>) -> core::result::Result<bool, DeviceError>;
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct NodeReply { pub status: u16, pub body: Vec<u8> }

/// Written in Kotlin or Swift: the connection to the chosen node.
#[uniffi::export(with_foreign)]
pub trait NodeLink: Send + Sync {
    fn get(&self, path: String) -> core::result::Result<NodeReply, DeviceError>;
    fn post(&self, path: String, json: String) -> core::result::Result<NodeReply, DeviceError>;
}

struct Store(Arc<dyn DeviceStore>);
impl Storage for Store {
    async fn load(&self, slot: Slot) -> core::result::Result<Option<Vec<u8>>, StorageError> {
        self.0.load(slot_of(slot)).map_err(|e| StorageError(e.to_string()))
    }
    async fn swap(&self, slot: Slot, expect: Expect, new: &[u8]) -> core::result::Result<Swap, StorageError> {
        let expect = match expect {
            Expect::Anything => StoreExpect::Anything,
            Expect::Nothing => StoreExpect::Nothing,
            Expect::Digest(d) => StoreExpect::Digest { sha3_256: d.to_vec() },
        };
        match self.0.swap(slot_of(slot), expect, new.to_vec()) {
            Ok(true) => Ok(Swap::Done),
            Ok(false) => Ok(Swap::Conflict),
            Err(e) => Err(StorageError(e.to_string())),
        }
    }
}
fn slot_of(s: Slot) -> StoreSlot { match s { Slot::Wallet => StoreSlot::Wallet, Slot::Guard => StoreSlot::Guard } }

struct Link(Arc<dyn NodeLink>);
fn reply(r: core::result::Result<NodeReply, DeviceError>) -> core::result::Result<Reply, Unreachable> {
    r.map(|r| Reply { status: r.status, body: r.body }).map_err(|_| Unreachable)
}
impl Node for Link {
    async fn get(&self, path: &str) -> core::result::Result<Reply, Unreachable> { reply(self.0.get(path.into())) }
    async fn post(&self, path: &str, json: &str) -> core::result::Result<Reply, Unreachable> {
        reply(self.0.post(path.into(), json.into()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PhonePresence { None, Locked, Open }

/// The digest a `DeviceStore` compares.
#[uniffi::export]
pub fn sha3_256(bytes: Vec<u8>) -> Vec<u8> { host::digest(&bytes).to_vec() }

pub const MIN_DIGITS: usize = 10;

/// Digits only: at least 10, and not a row like 1234567890 or few different
/// digits. With letters: the wallet's own minimum applies.
#[uniffi::export]
pub fn check_passcode(passcode: &str) -> Result<()> {
    let weak = |t: &str| Err(PhoneError::WeakPasscode { text: t.into() });
    if passcode.is_empty() || !passcode.chars().all(char::is_numeric) { return Ok(()); }
    if passcode.chars().count() < MIN_DIGITS {
        return weak("A code of digits only needs at least 10 digits. A few unrelated words are better.");
    }
    let d: Vec<i64> = passcode.chars().map(|c| i64::from(u32::from(c))).collect();
    let steps: Vec<i64> = d.iter().zip(d.iter().skip(1)).map(|(a, b)| (b - a).rem_euclid(10)).collect();
    if steps.iter().all(|s| Some(s) == steps.first()) { return weak("This code is a simple row of digits. Choose another."); }
    let mut kinds = d; kinds.sort_unstable(); kinds.dedup();
    if kinds.len() < 4 { return weak("This code uses too few different digits. Choose another."); }
    Ok(())
}

type Inner = Wallet<Store, HttpChain<Link>, Bhram, SystemClock>;

#[derive(uniffi::Object)]
pub struct PhoneWallet { inner: Mutex<Inner> }

impl PhoneWallet {
    fn wallet(&self) -> Result<MutexGuard<'_, Inner>> {
        // After a crash in the middle of a call the memory is not trusted.
        self.inner.lock().map_err(|_| WalletError::Internal("restart the app").into())
    }
}

#[uniffi::export]
impl PhoneWallet {
    #[uniffi::constructor]
    pub fn new(store: Arc<dyn DeviceStore>, node: Arc<dyn NodeLink>, genesis: &str) -> Result<Self> {
        let g: bhram_core::GenesisHash = genesis.parse()
            .map_err(|_| PhoneError::from(WalletError::Internal("the genesis hash is not valid")))?;
        Ok(Self { inner: Mutex::new(Wallet::new(Store(store), HttpChain::new(Link(node), g), Bhram::new(g), SystemClock)) })
    }
    pub fn presence(&self) -> Result<PhonePresence> {
        Ok(match block_on(self.wallet()?.presence())? {
            Presence::None => PhonePresence::None, Presence::Locked => PhonePresence::Locked, Presence::Open => PhonePresence::Open })
    }
    /// Returns the new address.
    pub fn create(&self, passcode: String) -> Result<String> {
        let p = Zeroizing::new(passcode);
        check_passcode(&p)?;
        Ok(block_on(self.wallet()?.create(&p))?.address)
    }
    pub fn restore(&self, passcode: String, words: String) -> Result<String> {
        let (p, w) = (Zeroizing::new(passcode), Zeroizing::new(words));
        check_passcode(&p)?;
        Ok(block_on(self.wallet()?.restore(&p, Secret::from_words(&w)?))?.address)
    }
    pub fn unlock(&self, passcode: String) -> Result<String> {
        let p = Zeroizing::new(passcode);
        Ok(block_on(self.wallet()?.open(&p))?.address)
    }
    pub fn lock(&self) -> Result<()> { self.wallet()?.lock(); Ok(()) }
    pub fn change_passcode(&self, old: String, new: String) -> Result<()> {
        let (o, n) = (Zeroizing::new(old), Zeroizing::new(new));
        check_passcode(&n)?;
        Ok(block_on(self.wallet()?.change_password(&o, &n))?)
    }
    /// The 24 words. The copy handed to the app cannot be wiped from here.
    pub fn reveal(&self, passcode: String) -> Result<String> {
        let p = Zeroizing::new(passcode);
        Ok(block_on(self.wallet()?.reveal(&p))?.to_string())
    }
    /// Newest block height that was checked.
    pub fn sync(&self) -> Result<u64> { Ok(block_on(self.wallet()?.sync())?.height) }
}
