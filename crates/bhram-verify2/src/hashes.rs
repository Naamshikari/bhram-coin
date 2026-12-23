//! The hashes of section 1: BLAKE3 keyed mode with derived keys, and
//! `tagged`, SHA3-256 with length prefixes.

use sha3::{Digest, Sha3_256};

pub const NETWORK: &str = "bhram-testnet-4";

/// K_x = BLAKE3 derive_key(context = "BHRAM2 bhram-testnet-4 private pool v1 x", empty input).
pub fn key(x: &str) -> [u8; 32] {
    derived("v1", x)
}

/// The keys of section 12: the same with "v2" (x = tag, tap).
pub fn key2(x: &str) -> [u8; 32] {
    derived("v2", x)
}

/// The keys of the self-naming note (SELFNAME-SPEC 1): x = leaf, chain,
/// bond, node, tag.
pub fn selfname_key(x: &str) -> [u8; 32] {
    let ctx = ["BHRAM2 ", NETWORK, " selfname v1 ", x].concat();
    blake3::derive_key(&ctx, &[])
}

fn derived(version: &str, x: &str) -> [u8; 32] {
    let ctx = ["BHRAM2 ", NETWORK, " private pool ", version, " ", x].concat();
    blake3::derive_key(&ctx, &[])
}

/// BK(key, m) for a 64-byte message.
pub fn bk(key: &[u8; 32], m: &[u8; 64]) -> [u8; 32] {
    *blake3::keyed_hash(key, m).as_bytes()
}

pub fn owner(ask: &[u8; 32], nk: &[u8; 32]) -> [u8; 32] {
    let mut m = [0u8; 64];
    m[..32].copy_from_slice(ask);
    m[32..].copy_from_slice(nk);
    bk(&key("owner"), &m)
}

pub fn note(owner: &[u8; 32], v: u64, b: &[u8; 24]) -> [u8; 32] {
    let mut m = [0u8; 64];
    m[..32].copy_from_slice(owner);
    m[32..40].copy_from_slice(&v.to_le_bytes());
    m[40..].copy_from_slice(b);
    bk(&key("note"), &m)
}

pub fn null(nk: &[u8; 32], cm: &[u8; 32], pos: u32, tree: u32) -> [u8; 32] {
    let mut m = [0u8; 64];
    m[..32].copy_from_slice(cm);
    m[32..36].copy_from_slice(&pos.to_le_bytes());
    m[36..40].copy_from_slice(&tree.to_le_bytes());
    bk(nk, &m)
}

pub fn parent(l: &[u8; 32], r: &[u8; 32]) -> [u8; 32] {
    let mut m = [0u8; 64];
    m[..32].copy_from_slice(l);
    m[32..].copy_from_slice(r);
    bk(&key("node"), &m)
}

/// tagged(tag, parts...) = SHA3-256("BHRAM2" || for each of network, tag,
/// parts: length as u64 LE, then the bytes).
pub fn tagged(tag: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha3_256::new();
    h.update(b"BHRAM2");
    let mut put = |s: &[u8]| {
        h.update((s.len() as u64).to_le_bytes());
        h.update(s);
    };
    put(NETWORK.as_bytes());
    put(tag);
    for p in parts {
        put(p);
    }
    h.finalize().into()
}
