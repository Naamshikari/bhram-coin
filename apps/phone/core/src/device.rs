//! What the phone provides: storage and the connection to a node.
use crate::{PhoneError, Result};
use bhram_wallet::host::{self, Expect, Node, Reply, Slot, Storage, StorageError, Swap, Unreachable};
use std::sync::Arc;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum DeviceError {
    #[error("{reason}")]
    Failed { reason: String },
}
// A crash inside the app's own code arrives here as an error.
impl From<uniffi::UnexpectedUniFFICallbackError> for DeviceError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self { Self::Failed { reason: e.reason } }
}

/// `Phone`, `Island`, `Keeper`: this phone's offline cash, island payments and
/// its own signing keys. They must never be in a backup or on a second phone: two phones with one key could sign
/// two payments for one note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum StoreSlot { Wallet, Guard, Phone, Island, Keeper }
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

/// Largest answer an app should read from a node.
pub const MAX_REPLY: u32 = 32_000_000;

/// The digest a `DeviceStore` compares.
#[uniffi::export]
pub fn sha3_256(bytes: Vec<u8>) -> Vec<u8> { host::digest(&bytes).to_vec() }

/// Cleans what a person typed. https anywhere; plain http only to this
/// device or to a home network address.
#[uniffi::export]
pub fn node_address(text: &str) -> Result<String> {
    let no = |t: &str| Err(PhoneError::Transfer { text: t.into() });
    let raw = text.trim().trim_end_matches('/');
    let (scheme, rest) = raw.split_once("://").unwrap_or(("https", raw));
    let scheme = scheme.to_ascii_lowercase();
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) => match p.parse::<u16>() { Ok(p) if p > 0 => (h, format!(":{p}")), _ => return no("This is not a web address.") },
        None => (rest, String::new()),
    };
    let host = host.to_ascii_lowercase();
    if !host_name(&host) { return no("This is not a web address."); }
    let ip = host.parse::<std::net::Ipv4Addr>().ok();
    let near = host == "localhost" || ip.is_some_and(|i| i.is_loopback() || i.is_private());
    if ip.is_none() && host != "localhost" && !host.contains('.') { return no("This is not a web address."); }
    match scheme.as_str() {
        "https" => Ok(format!("https://{host}{port}")),
        "http" if near => Ok(format!("http://{host}{port}")),
        _ => no("The address must start with https://"),
    }
}

fn host_name(host: &str) -> bool {
    let label = |l: &str| !l.is_empty() && l.len() < 64 && !l.starts_with('-') && !l.ends_with('-')
        && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    host.len() <= 253 && host.split('.').all(label)
}

/// "127.0.0.1:1080": a SOCKS5 proxy, for example another app on this phone.
#[uniffi::export]
pub fn proxy_address(text: &str) -> Result<String> {
    let t = text.trim().to_ascii_lowercase();
    let t = t.strip_prefix("socks5://").unwrap_or(&t);
    match t.rsplit_once(':') {
        Some((h, p)) if host_name(h) && p.parse::<u16>().is_ok_and(|p| p > 0) => Ok(t.into()),
        _ => Err(PhoneError::Transfer { text: "This is not the address of a proxy. It looks like 127.0.0.1:1080.".into() }),
    }
}

pub(crate) struct Store(pub Arc<dyn DeviceStore>);
fn slot_of(s: Slot) -> StoreSlot { match s { Slot::Wallet => StoreSlot::Wallet, Slot::Guard => StoreSlot::Guard, Slot::Phone => StoreSlot::Phone, Slot::Island => StoreSlot::Island, Slot::Keeper => StoreSlot::Keeper } }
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

fn reply(r: core::result::Result<NodeReply, DeviceError>) -> core::result::Result<Reply, Unreachable> {
    r.map(|r| Reply { status: r.status, body: r.body }).map_err(|_| Unreachable)
}
impl Node for crate::route::Link {
    async fn get(&self, path: &str) -> core::result::Result<Reply, Unreachable> { reply(self.0.get(path.into())) }
    async fn post(&self, path: &str, json: &str) -> core::result::Result<Reply, Unreachable> { reply(self.0.post(path.into(), json.into())) }
}
