//! Every hash inside the arming proof is one BLAKE3 keyed compression of
//! a 64-byte block. Each role has its own key, derived from the network
//! id, so no value of one role or network stands for another.
//!
//! Values `s` and `x` are 32 bytes read as 16 little-endian limbs of
//! 16 bits; `x + s` is limb-wise addition mod 2^16.

use bhram_core::NETWORK_ID;
use std::sync::OnceLock;

pub type Digest = [u8; 32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// `x || i || b || 0` to a leaf.
    Leaf,
    /// Key of the first chain step.
    Chain,
    /// `s || 0` to the bond id `B`.
    Bond,
    /// `left || right` to their parent in the bond tree.
    Node,
    /// `s || window || slot || 0` to the slot tag.
    Tag,
}

pub struct RoleKeys {
    pub leaf: Digest,
    pub chain: Digest,
    pub bond: Digest,
    pub node: Digest,
    pub tag: Digest,
}

pub fn role_keys() -> &'static RoleKeys {
    static KEYS: OnceLock<RoleKeys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let key =
            |t: &str| blake3::derive_key(&format!("BHRAM2 {NETWORK_ID} selfname v1 {t}"), &[]);
        RoleKeys {
            leaf: key("leaf"),
            chain: key("chain"),
            bond: key("bond"),
            node: key("node"),
            tag: key("tag"),
        }
    })
}

impl Role {
    pub fn key(self) -> &'static Digest {
        let k = role_keys();
        match self {
            Self::Leaf => &k.leaf,
            Self::Chain => &k.chain,
            Self::Bond => &k.bond,
            Self::Node => &k.node,
            Self::Tag => &k.tag,
        }
    }
}

pub fn compress(key: &Digest, block: &[u8; 64]) -> Digest {
    *blake3::keyed_hash(key, block).as_bytes()
}

pub fn join(left: &Digest, right: &Digest) -> [u8; 64] {
    let mut block = [0u8; 64];
    block[..32].copy_from_slice(left);
    block[32..].copy_from_slice(right);
    block
}

fn with_words(first: &Digest, w8: u32, w9: u32) -> [u8; 64] {
    let mut block = [0u8; 64];
    block[..32].copy_from_slice(first);
    block[32..36].copy_from_slice(&w8.to_le_bytes());
    block[36..40].copy_from_slice(&w9.to_le_bytes());
    block
}

pub fn leaf_block(x: &Digest, i: u32, b: u32) -> [u8; 64] {
    with_words(x, i, b)
}
pub fn leaf(x: &Digest, i: u32, b: u32) -> Digest {
    compress(Role::Leaf.key(), &leaf_block(x, i, b))
}
pub fn chain_step(prev: &Digest, l0: &Digest, l1: &Digest) -> Digest {
    compress(prev, &join(l0, l1))
}
pub fn bond_block(s: &Digest) -> [u8; 64] {
    with_words(s, 0, 0)
}
pub fn bond_id(s: &Digest) -> Digest {
    compress(Role::Bond.key(), &bond_block(s))
}
pub fn node(left: &Digest, right: &Digest) -> Digest {
    compress(Role::Node.key(), &join(left, right))
}
pub fn tag_block(s: &Digest, window: u32, slot: u32) -> [u8; 64] {
    with_words(s, window, slot)
}
pub fn tag(s: &Digest, window: u32, slot: u32) -> Digest {
    compress(Role::Tag.key(), &tag_block(s, window, slot))
}

/// Limb-wise `a + b` mod 2^16.
pub fn add(a: &Digest, b: &Digest) -> Digest {
    limbwise(a, b, u16::wrapping_add)
}
/// Limb-wise `a - b` mod 2^16.
pub fn sub(a: &Digest, b: &Digest) -> Digest {
    limbwise(a, b, u16::wrapping_sub)
}
fn limbwise(a: &Digest, b: &Digest, f: fn(u16, u16) -> u16) -> Digest {
    let mut out = [0u8; 32];
    for ((o, x), y) in out.chunks_mut(2).zip(a.chunks(2)).zip(b.chunks(2)) {
        let x = u16::from_le_bytes([x[0], x[1]]);
        let y = u16::from_le_bytes([y[0], y[1]]);
        o.copy_from_slice(&f(x, y).to_le_bytes());
    }
    out
}
