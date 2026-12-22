//! SHA3-256 with a domain separator on every use, and the 32-byte id
//! types, which are distinct so one cannot be passed for another.

use crate::encoding::{Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::params::NETWORK_ID;
use alloc::{string::String, vec::Vec};
use core::{fmt, str::FromStr};
use sha3::{Digest, Sha3_256};

/// `SHA3-256("BHRAM2" || len(network) || network || len(tag) || tag ||
/// (len(part) || part)*)`, lengths as `u64` little-endian. Every part is
/// length-prefixed, so two different part lists never share an input.
pub fn tagged_hash(tag: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha3_256::new();
    h.update(b"BHRAM2");
    for part in [NETWORK_ID.as_bytes(), tag.as_bytes()]
        .iter()
        .chain(parts.iter())
    {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().into()
}

/// Plain SHA3-256, for the one hash users compute outside BHRAM: the
/// hashlock preimage.
pub fn sha3_256(bytes: &[u8]) -> [u8; 32] {
    Sha3_256::digest(bytes).into()
}

pub fn to_hex(bytes: &[u8]) -> String {
    let digit = |n: u8| char::from(if n < 10 { b'0' + n } else { b'a' + n - 10 });
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(digit(b >> 4));
        s.push(digit(b & 15));
    }
    s
}

/// Lowercase hex only. `from_str_radix` is not used: it accepts a
/// leading `+`, and slicing a string by byte panics on non-ASCII input.
pub fn from_hex(s: &str, max_bytes: usize) -> Result<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.len() / 2 > max_bytes {
        return Err(CoreError::TooLarge("hex"));
    }
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        _ => Err(CoreError::Invalid("hex")),
    };
    bytes
        .chunks(2)
        .map(|p| match p {
            [hi, lo] => Ok(nibble(*hi)? << 4 | nibble(*lo)?),
            _ => Err(CoreError::Invalid("hex")),
        })
        .collect()
}

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
        pub struct $name(pub [u8; 32]);

        impl $name {
            pub const ZERO: Self = Self([0; 32]);
            pub fn as_bytes(&self) -> &[u8; 32] {
                &self.0
            }
            pub fn is_zero(&self) -> bool {
                self.0 == [0; 32]
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&to_hex(&self.0))
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self)
            }
        }
        impl FromStr for $name {
            type Err = CoreError;
            fn from_str(s: &str) -> Result<Self> {
                from_hex(s, 32)?
                    .try_into()
                    .map(Self)
                    .map_err(|_| CoreError::Invalid("hex length"))
            }
        }
        impl Encode for $name {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.0);
            }
        }
        impl Decode for $name {
            const MAX_BYTES: usize = 32;
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                r.array().map(Self)
            }
        }
    };
}

id_type!(
    /// A hash with no more specific type (state roots, merkle roots,
    /// ids of stakes and pending releases).
    Hash32
);
id_type!(
    /// Transaction id: hash of the unsigned part.
    TxHash
);
id_type!(
    /// Hash of a block header.
    BlockHash
);
id_type!(
    /// Hash of the genesis document. Signed into every transaction and
    /// vote, so nothing can be replayed on another chain, even one that
    /// was restarted under the same network id.
    GenesisHash
);
id_type!(
    /// Id of a note.
    NoteId
);
id_type!(
    /// Commitment to both public keys of an owner or validator, or to a
    /// multi_key member list. The payload of an [`crate::Address`].
    OwnerCommit
);

impl NoteId {
    /// The `index`-th output of a transaction.
    pub fn from_tx(tx: &TxHash, index: u32) -> Self {
        Self(tagged_hash("note", &[&tx.0, &index.to_le_bytes()]))
    }
    /// The `index`-th note written into genesis.
    pub fn genesis(index: u32) -> Self {
        Self(tagged_hash("genesis-note", &[&index.to_le_bytes()]))
    }
}

/// Merkle root over ordered leaves. Leaves and inner nodes use different
/// tags, an odd node is promoted unpaired instead of being duplicated,
/// and the leaf count is hashed in, so no two lists share a root.
pub fn merkle_root(tag: &str, leaves: &[[u8; 32]]) -> Hash32 {
    let mut level: Vec<[u8; 32]> = leaves
        .iter()
        .map(|l| tagged_hash("merkle-leaf", &[l]))
        .collect();
    while level.len() > 1 {
        level = level
            .chunks(2)
            .map(|pair| match pair {
                [a, b] => tagged_hash("merkle-node", &[a, b]),
                [a] => *a,
                _ => [0; 32],
            })
            .collect();
    }
    let top = level.first().copied().unwrap_or([0; 32]);
    let count = leaves.len() as u64;
    Hash32(tagged_hash(
        "merkle-root",
        &[tag.as_bytes(), &count.to_le_bytes(), &top],
    ))
}
