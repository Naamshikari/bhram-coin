//! What the phone provides, and the key that belongs to this phone alone.
use crate::{broken, random, Result};
use bhram_core::KeyPair;
use bhram_wallet::host::{self, Expect, Node, Reply, Slot, Storage, StorageError, Swap, Unreachable};
use bhram_wallet::WalletError;
use std::sync::Arc;
use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum DeviceError {
    #[error("{reason}")]
    Failed { reason: String },
}
// A crash inside the app's own code arrives here as an error.
impl From<uniffi::UnexpectedUniFFICallbackError> for DeviceError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self { Self::Failed { reason: e.reason } }
}

/// `Device`: secret of this phone. Never in a backup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum StoreSlot { Wallet, Guard, Device }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StoreExpect { Anything, Nothing, Digest { sha3_256: Vec<u8> } }

/// Written in Kotlin or Swift: small records, encrypted with a key held by
/// the phone's security chip and released only after the owner unlocks.
#[uniffi::export(with_foreign)]
pub trait DeviceStore: Send + Sync {
    fn load(&self, slot: StoreSlot) -> core::result::Result<Option<Vec<u8>>, DeviceError>;
    /// Compare and replace in one step. False: something else was stored.
    fn swap(&self, slot: StoreSlot, expect: StoreExpect, new: Vec<u8>) -> core::result::Result<bool, DeviceError>;
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct NodeReply { pub status: u16, pub body: Vec<u8> }

/// Written in Kotlin or Swift: the connection to the chosen node. An error
/// means no complete answer; the request may still have arrived.
#[uniffi::export(with_foreign)]
pub trait NodeLink: Send + Sync {
    fn get(&self, path: String) -> core::result::Result<NodeReply, DeviceError>;
    fn post(&self, path: String, json: String) -> core::result::Result<NodeReply, DeviceError>;
}

/// The digest a `DeviceStore` compares.
#[uniffi::export]
pub fn sha3_256(bytes: Vec<u8>) -> Vec<u8> { host::digest(&bytes).to_vec() }

pub(crate) struct Store(pub Arc<dyn DeviceStore>);
fn slot_of(s: Slot) -> StoreSlot { match s { Slot::Wallet => StoreSlot::Wallet, Slot::Guard => StoreSlot::Guard } }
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

pub(crate) struct Link(pub Arc<dyn NodeLink>);
fn reply(r: core::result::Result<NodeReply, DeviceError>) -> core::result::Result<Reply, Unreachable> {
    r.map(|r| Reply { status: r.status, body: r.body }).map_err(|_| Unreachable)
}
impl Node for Link {
    async fn get(&self, path: &str) -> core::result::Result<Reply, Unreachable> { reply(self.0.get(path.into())) }
    async fn post(&self, path: &str, json: &str) -> core::result::Result<Reply, Unreachable> { reply(self.0.post(path.into(), json.into())) }
}

/// Signs hand-overs. Made on this phone, once, and never leaves it: not in
/// the 24 words, not in a backup. Two phones of one person have two of them.
#[derive(uniffi::Object)]
pub struct DeviceKey { pub(crate) key: KeyPair }

#[uniffi::export]
impl DeviceKey {
    /// The stored key, or a new one if there is none.
    #[uniffi::constructor]
    pub fn open(store: Arc<dyn DeviceStore>) -> Result<Self> {
        let failed = |e: DeviceError| WalletError::Storage(e.to_string());
        let mut seed = store.load(StoreSlot::Device).map_err(failed)?.map(Zeroizing::new);
        if seed.is_none() {
            let new = random::<32>()?;
            store.swap(StoreSlot::Device, StoreExpect::Nothing, new.to_vec()).map_err(failed)?;
            // Read back: another start of the app may have been first.
            seed = store.load(StoreSlot::Device).map_err(failed)?.map(Zeroizing::new);
        }
        let seed = seed.ok_or(WalletError::Storage("the phone key was not kept".into()))?;
        let seed: Zeroizing<[u8; 32]> = Zeroizing::new(seed.as_slice().try_into().map_err(|_| WalletError::BadFile("the phone key"))?);
        Ok(Self { key: KeyPair::from_seed(&seed).map_err(broken)? })
    }
    /// Public name of this phone, hex.
    pub fn name(&self) -> String { self.key.commit().to_string() }
}

/// ECDSA signatures leave both chips as DER; the network wants r and s.
#[uniffi::export]
pub fn chip_signature_from_der(der: Vec<u8>) -> Result<Vec<u8>> {
    let s = p256::ecdsa::Signature::from_der(&der).map_err(|_| bhram_offline::Error::Attest("not a chip signature"))?;
    Ok(s.to_bytes().to_vec())
}
