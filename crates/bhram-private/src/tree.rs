//! The append-only tree of note commitments. The ledger keeps only the
//! frontier (28 hashes); a wallet keeps the leaves to build paths.
//!
//! A tree holds 2^28 notes. When one is full the next begins, and the
//! tree number is part of every nullifier.

use crate::circuit::DEPTH;
use crate::hash::{node, Digest};
use std::sync::OnceLock;

pub const CAPACITY: u32 = 1 << DEPTH;

/// `[level]`: root of an empty subtree of that height. An unused leaf is
/// 32 zero bytes, which no known note hashes to.
pub fn empty() -> &'static [Digest; DEPTH + 1] {
    static EMPTY: OnceLock<[Digest; DEPTH + 1]> = OnceLock::new();
    EMPTY.get_or_init(|| {
        let mut level = [0u8; 32];
        core::array::from_fn(|i| {
            if i > 0 {
                level = node(&level, &level);
            }
            level
        })
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frontier {
    pub count: u32,
    pub left: [Digest; DEPTH],
    pub root: Digest,
}

impl Default for Frontier {
    fn default() -> Self {
        Self {
            count: 0,
            left: [[0; 32]; DEPTH],
            root: empty()[DEPTH],
        }
    }
}

impl Frontier {
    pub fn is_full(&self) -> bool {
        self.count >= CAPACITY
    }
    /// `false`, changing nothing, if the tree is full.
    pub fn append(&mut self, leaf: Digest) -> bool {
        if self.is_full() {
            return false;
        }
        let mut current = leaf;
        let mut saved = false;
        for (level, (left, blank)) in self.left.iter_mut().zip(empty()).enumerate() {
            if self.count >> level & 1 == 1 {
                current = node(left, &current);
            } else {
                // The first left child on the way up now waits for its
                // sibling; those above it are not complete yet.
                if !saved {
                    *left = current;
                    saved = true;
                }
                current = node(&current, blank);
            }
        }
        self.root = current;
        self.count += 1;
        true
    }
}

/// All leaves of one tree and every node above them.
#[derive(Debug, Clone)]
pub struct WalletTree {
    pub number: u32,
    levels: Vec<Vec<Digest>>,
}

impl WalletTree {
    pub fn new(number: u32) -> Self {
        Self {
            number,
            levels: vec![Vec::new(); DEPTH + 1],
        }
    }
    pub fn count(&self) -> u32 {
        self.levels.first().map_or(0, |l| l.len() as u32)
    }
    pub fn append(&mut self, leaf: Digest) -> bool {
        if self.count() >= CAPACITY {
            return false;
        }
        let mut index = self.count() as usize;
        let mut current = leaf;
        for (blank, level) in empty().iter().zip(self.levels.iter_mut()) {
            if index < level.len() {
                level[index] = current;
            } else {
                level.push(current);
            }
            current = if index % 2 == 1 {
                node(&level[index - 1], &current)
            } else {
                node(&current, blank)
            };
            index /= 2;
        }
        true
    }
    pub fn root(&self) -> Digest {
        self.levels
            .get(DEPTH)
            .and_then(|l| l.first())
            .copied()
            .unwrap_or(empty()[DEPTH])
    }
    pub fn leaf(&self, position: u32) -> Option<&Digest> {
        self.levels.first()?.get(position as usize)
    }
    pub fn path(&self, position: u32) -> Option<[Digest; DEPTH]> {
        self.leaf(position)?;
        let mut path = [[0; 32]; DEPTH];
        for (i, (out, (level, blank))) in path
            .iter_mut()
            .zip(self.levels.iter().zip(empty()))
            .enumerate()
        {
            let sibling = (position as usize >> i) ^ 1;
            *out = level.get(sibling).copied().unwrap_or(*blank);
        }
        Some(path)
    }
}
