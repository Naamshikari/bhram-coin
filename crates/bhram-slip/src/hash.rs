//! Every hash of this crate is BLAKE3 under a fixed public key, one key
//! for each use, as in the private pool.

use bhram_core::NETWORK_ID;
use std::sync::OnceLock;

pub(crate) struct Keys {
    pub tag: [u8; 32],
    pub note: [u8; 32],
    pub tap: [u8; 32],
    pub chain: [u8; 32],
    pub leaf: [u8; 32],
    pub node: [u8; 32],
    pub root: [u8; 32],
    pub message: [u8; 32],
    pub payment: [u8; 32],
    pub slip: [u8; 32],
    pub pocket: [u8; 32],
}

pub(crate) fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let key = |tag: &str| {
            blake3::derive_key(&format!("BHRAM2 {NETWORK_ID} note keys v1 {tag}"), &[])
        };
        Keys {
            tag: key("tag"),
            note: key("note"),
            tap: key("tap"),
            chain: key("chain"),
            leaf: key("leaf"),
            node: key("node"),
            root: key("root"),
            message: key("message"),
            payment: key("payment"),
            slip: key("slip"),
            pocket: key("pocket"),
        }
    })
}

/// Parts of fixed length only, or a single part that varies: nothing
/// here marks where one part ends.
pub(crate) fn hash(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut h = blake3::Hasher::new_keyed(key);
    for p in parts {
        h.update(p);
    }
    *h.finalize().as_bytes()
}

pub(crate) fn short(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 16] {
    let mut out = [0; 16];
    out.copy_from_slice(&hash(key, parts)[..16]);
    out
}
