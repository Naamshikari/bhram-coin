//! Every hash inside the proof is one BLAKE3 compression:
//! `blake3::keyed_hash(key, 64 bytes)`. Notes, addresses, nullifiers and
//! tree nodes each have their own key, derived from the network id, so
//! no value of one kind or network can stand for another.

use bhram_core::NETWORK_ID;
use std::sync::OnceLock;

pub type Digest = [u8; 32];

/// What a 64-byte block is hashed as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// `spend key || nullifier key` to the owner tag in an address.
    Owner,
    /// `owner || value || blinding` to a note commitment.
    Note,
    /// `left || right` to their parent.
    Node,
}

pub struct RoleKeys {
    pub owner: Digest,
    pub note: Digest,
    pub node: Digest,
}

pub fn role_keys() -> &'static RoleKeys {
    static KEYS: OnceLock<RoleKeys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let key = |tag: &str| {
            blake3::derive_key(&format!("BHRAM2 {NETWORK_ID} private pool v1 {tag}"), &[])
        };
        RoleKeys {
            owner: key("owner"),
            note: key("note"),
            node: key("node"),
        }
    })
}

impl Role {
    pub fn key(self) -> &'static Digest {
        let k = role_keys();
        match self {
            Self::Owner => &k.owner,
            Self::Note => &k.note,
            Self::Node => &k.node,
        }
    }
}

pub fn join(left: &Digest, right: &Digest) -> [u8; 64] {
    let mut block = [0u8; 64];
    let (l, r) = block.split_at_mut(32);
    l.copy_from_slice(left);
    r.copy_from_slice(right);
    block
}

pub fn hash(role: Role, block: &[u8; 64]) -> Digest {
    *blake3::keyed_hash(role.key(), block).as_bytes()
}

pub fn node(left: &Digest, right: &Digest) -> Digest {
    hash(Role::Node, &join(left, right))
}

/// The nullifier of a note: a PRF under the owner's nullifier key of the
/// commitment and its place. The place makes two identical commitments
/// two different notes, so nobody can pay someone a note that cancels
/// another of theirs.
pub fn nullifier(nk: &Digest, commitment: &Digest, position: u32, tree: u32) -> Digest {
    *blake3::keyed_hash(nk, &nullifier_block(commitment, position, tree)).as_bytes()
}

pub fn nullifier_block(commitment: &Digest, position: u32, tree: u32) -> [u8; 64] {
    let mut place = [0u8; 32];
    let (p, rest) = place.split_at_mut(4);
    p.copy_from_slice(&position.to_le_bytes());
    rest[..4].copy_from_slice(&tree.to_le_bytes());
    join(commitment, &place)
}

pub fn note_block(owner: &Digest, value: u64, blinding: &[u8; 24]) -> [u8; 64] {
    let mut right = [0u8; 32];
    let (v, b) = right.split_at_mut(8);
    v.copy_from_slice(&value.to_le_bytes());
    b.copy_from_slice(blinding);
    join(owner, &right)
}
