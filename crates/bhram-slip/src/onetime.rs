//! One-time hash signatures (WOTS with 16-byte hashes and 16 steps a
//! chain) under a small tree of `2^H` keys. A key may sign one message;
//! a second one lets others forge under that key, and only under it.
//!
//! Strength: about 128 bits against ordinary computers, category 1 as
//! SLH-DSA-128 against quantum ones, if BLAKE3 has no weakness. Every
//! hash names its place (tree, key, chain, step), so work against one
//! key does not help against another.

use crate::hash::{hash, keys, short};
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::error::{CoreError, Result};
use zeroize::{Zeroize, Zeroizing};

type Half = [u8; 16];

const DIGITS: usize = 32;
/// 32 digits of the message and 3 of their checksum.
pub const CHAINS: usize = DIGITS + 3;
const TOP: u8 = 15;

/// The public name of a place in the tree: key, chain, step, level.
fn place(key: u32, chain: u8, step: u8, level: u8) -> Half {
    let mut a = [0; 16];
    a[..4].copy_from_slice(&key.to_le_bytes());
    a[4] = chain;
    a[5] = step;
    a[6] = level;
    a
}

/// `value` moved from step `from` to step `to` of its chain.
fn walk(tree: &Half, key: u32, chain: u8, from: u8, to: u8, value: Half) -> Half {
    (from..to).fold(value, |v, step| {
        short(&keys().chain, &[tree, &place(key, chain, step, 0), &v])
    })
}

fn leaf(tree: &Half, key: u32, ends: &[Half; CHAINS]) -> Half {
    short(
        &keys().leaf,
        &[tree, &place(key, 0, 0, 0), ends.as_flattened()],
    )
}

fn digits(digest: &Half) -> [u8; CHAINS] {
    let mut d = [0; CHAINS];
    let mut missing = 0u16;
    for (pair, byte) in d.chunks_mut(2).zip(digest) {
        pair[0] = byte >> 4;
        pair[1] = byte & TOP;
        missing += u16::from(2 * TOP - pair[0] - pair[1]);
    }
    // At most 32 * 15 = 480, so three digits hold it. Raising a digit of
    // the message lowers one here, and no chain can be walked backwards.
    for (i, c) in d[DIGITS..].iter_mut().enumerate() {
        *c = (missing >> (8 - 4 * i) & 15) as u8;
    }
    d
}

/// The root is the public key of the whole tree.
fn climb<const H: usize>(tree: &Half, key: u32, leaf: Half, path: &[Half; H]) -> [u8; 32] {
    let (mut at, mut node, mut root) = (key, leaf, [0; 32]);
    for (level, other) in (1u8..).zip(path) {
        let (l, r) = if at & 1 == 0 {
            (node, *other)
        } else {
            (*other, node)
        };
        at >>= 1;
        let place = place(at, 0, 0, level);
        if usize::from(level) == H {
            root = hash(&keys().root, &[tree, &place, &l, &r]);
        } else {
            node = short(&keys().node, &[tree, &place, &l, &r]);
        }
    }
    root
}

/// The secret half: everything is computed from 32 secret bytes.
pub struct KeyTree<const H: usize> {
    secret: Zeroizing<[u8; 32]>,
    /// Public, and different for every tree.
    tree: Half,
    leaves: Vec<Half>,
    root: [u8; 32],
}

impl<const H: usize> KeyTree<H> {
    pub const KEYS: u32 = {
        assert!(H >= 1 && H <= 10);
        1 << H
    };

    pub fn new(secret: &[u8; 32]) -> Self {
        let mut t = Self {
            secret: Zeroizing::new(*secret),
            tree: short(secret, &[b"tree"]),
            leaves: Vec::new(),
            root: [0; 32],
        };
        for key in 0..Self::KEYS {
            let mut ends = [[0; 16]; CHAINS];
            for (chain, end) in (0u8..).zip(&mut ends) {
                *end = walk(&t.tree, key, chain, 0, TOP, *t.start(key, chain));
            }
            t.leaves.push(leaf(&t.tree, key, &ends));
        }
        t.root = climb(&t.tree, 0, t.leaves[0], &t.path(0));
        t
    }

    fn start(&self, key: u32, chain: u8) -> Zeroizing<Half> {
        Zeroizing::new(short(
            &self.secret,
            &[b"start", &key.to_le_bytes(), &[chain]],
        ))
    }

    fn path(&self, key: u32) -> [Half; H] {
        let mut row = self.leaves.clone();
        let mut at = key as usize;
        let mut path = [[0; 16]; H];
        for (level, p) in (1u8..).zip(&mut path) {
            *p = row[at ^ 1];
            at >>= 1;
            row = (0u32..)
                .zip(row.chunks_exact(2))
                .map(|(i, c)| {
                    let place = place(i, 0, 0, level);
                    short(&keys().node, &[&self.tree, &place, &c[0], &c[1]])
                })
                .collect();
        }
        path
    }

    pub fn root(&self) -> &[u8; 32] {
        &self.root
    }

    /// The same message under the same key gives the same bytes, so
    /// sending again after a crash shows nothing new. A different
    /// message under a used key must never get here: see [`crate::pen`].
    pub(crate) fn sign(&self, key: u32, message: &[u8; 32]) -> Result<Sig<H>> {
        if key >= Self::KEYS {
            return Err(CoreError::Invalid("one-time key number"));
        }
        let salt = short(&self.secret, &[b"salt", &key.to_le_bytes(), message]);
        let d = digits(&digest(&salt, &self.tree, &self.root, key, message));
        let mut chains = [[0; 16]; CHAINS];
        for ((chain, c), d) in (0u8..).zip(&mut chains).zip(d) {
            let mut start = self.start(key, chain);
            *c = walk(&self.tree, key, chain, 0, d, *start);
            start.zeroize();
        }
        Ok(Sig {
            tree: self.tree,
            salt,
            chains,
            path: self.path(key),
        })
    }
}

/// The salt is the signer's own. A payee who helped to write the message
/// cannot prepare two messages with one digest.
fn digest(salt: &Half, tree: &Half, root: &[u8; 32], key: u32, message: &[u8; 32]) -> Half {
    short(
        &keys().message,
        &[salt, tree, root, &key.to_le_bytes(), message],
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sig<const H: usize> {
    tree: Half,
    salt: Half,
    chains: [Half; CHAINS],
    path: [Half; H],
}

impl<const H: usize> Sig<H> {
    pub const BYTES: usize = 16 * (2 + CHAINS + H);

    pub fn verify(&self, root: &[u8; 32], key: u32, message: &[u8; 32]) -> Result<()> {
        if key >= KeyTree::<H>::KEYS {
            return Err(CoreError::Invalid("one-time key number"));
        }
        let d = digits(&digest(&self.salt, &self.tree, root, key, message));
        let mut ends = self.chains;
        for ((chain, e), d) in (0u8..).zip(&mut ends).zip(d) {
            *e = walk(&self.tree, key, chain, d, TOP, *e);
        }
        let leaf = leaf(&self.tree, key, &ends);
        if climb(&self.tree, key, leaf, &self.path) == *root {
            Ok(())
        } else {
            Err(CoreError::BadSignature)
        }
    }
}

impl<const H: usize> Encode for Sig<H> {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.tree);
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(self.chains.as_flattened());
        out.extend_from_slice(self.path.as_flattened());
    }
}
impl<const H: usize> Decode for Sig<H> {
    const MAX_BYTES: usize = Self::BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut s = Self {
            tree: r.array()?,
            salt: r.array()?,
            chains: [[0; 16]; CHAINS],
            path: [[0; 16]; H],
        };
        for part in s.chains.iter_mut().chain(&mut s.path) {
            *part = r.array()?;
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_signs_and_nothing_else_verifies() {
        let t = KeyTree::<2>::new(&[7; 32]);
        for key in 0..4 {
            let s = t.sign(key, &[1; 32]).unwrap();
            assert_eq!(s, t.sign(key, &[1; 32]).unwrap());
            s.verify(t.root(), key, &[1; 32]).unwrap();
            assert!(s.verify(t.root(), key, &[2; 32]).is_err());
            assert!(s.verify(t.root(), key ^ 1, &[1; 32]).is_err());
            assert!(s.verify(t.root(), key + 4, &[1; 32]).is_err());
            assert!(s.verify(&[0; 32], key, &[1; 32]).is_err());
        }
        assert!(t.sign(4, &[1; 32]).is_err());
    }

    #[test]
    fn every_byte_of_a_signature_counts() {
        let t = KeyTree::<2>::new(&[7; 32]);
        let bytes = t.sign(3, &[1; 32]).unwrap().to_bytes();
        assert_eq!(bytes.len(), Sig::<2>::BYTES);
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 1;
            let s = Sig::<2>::from_bytes(&b).unwrap();
            assert!(s.verify(t.root(), 3, &[1; 32]).is_err(), "byte {i}");
        }
        assert!(Sig::<2>::from_bytes(&bytes[1..]).is_err());
    }

    /// Whoever can walk every digit of one message forward to another
    /// could forge. The checksum forbids it for every pair.
    #[test]
    fn no_message_covers_another() {
        let mut all: Vec<[u8; CHAINS]> = (0..=255u8).map(|b| digits(&[b; 16])).collect();
        all.extend((0..500u32).map(|i| digits(&short(&[9; 32], &[&i.to_le_bytes()]))));
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert!(i == j || a.iter().zip(b).any(|(x, y)| x > y));
            }
        }
        // 480 = 0x1e0
        assert_eq!(digits(&[0; 16])[DIGITS..], [1, 14, 0]);
    }
}
