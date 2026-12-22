//! A tier's tree of mature bonds. A removed bond becomes the empty leaf.

use crate::hash::{self, Digest};

pub const EMPTY: Digest = [0; 32];

#[derive(Clone)]
pub struct BondTree {
    depth: usize,
    /// `levels[0]` are the leaves; missing entries are empty subtrees.
    levels: Vec<Vec<Digest>>,
    zeros: Vec<Digest>,
}
impl BondTree {
    pub fn new(depth: usize) -> Self {
        let mut zeros = vec![EMPTY];
        for l in 0..depth {
            let z = zeros.get(l).copied().unwrap_or(EMPTY);
            zeros.push(hash::node(&z, &z));
        }
        Self {
            depth,
            levels: vec![Vec::new(); depth + 1],
            zeros,
        }
    }
    pub fn len(&self) -> usize {
        self.levels.first().map_or(0, Vec::len)
    }
    pub fn capacity(&self) -> usize {
        1usize.checked_shl(self.depth as u32).unwrap_or(usize::MAX)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn at(&self, level: usize, i: usize) -> Digest {
        self.levels
            .get(level)
            .and_then(|l| l.get(i))
            .copied()
            .unwrap_or_else(|| self.zeros.get(level).copied().unwrap_or(EMPTY))
    }
    /// `None` when full.
    pub fn push(&mut self, leaf: Digest) -> Option<u64> {
        let i = self.len();
        if (i as u128) >= 1u128 << self.depth {
            return None;
        }
        self.set(i, leaf);
        Some(i as u64)
    }
    pub fn set(&mut self, mut i: usize, leaf: Digest) {
        let mut v = leaf;
        for level in 0..=self.depth {
            if let Some(l) = self.levels.get_mut(level) {
                if l.len() <= i {
                    let z = self.zeros.get(level).copied().unwrap_or(EMPTY);
                    l.resize(i + 1, z);
                }
                if let Some(c) = l.get_mut(i) {
                    *c = v;
                }
            }
            if level == self.depth {
                break;
            }
            let sib = self.at(level, i ^ 1);
            v = if i & 1 == 0 {
                hash::node(&v, &sib)
            } else {
                hash::node(&sib, &v)
            };
            i >>= 1;
        }
    }
    pub fn root(&self) -> Digest {
        self.at(self.depth, 0)
    }
    /// Siblings from the leaf level up.
    pub fn path(&self, i: u64) -> Vec<Digest> {
        let mut i = i as usize;
        let mut out = Vec::with_capacity(self.depth);
        for level in 0..self.depth {
            out.push(self.at(level, i ^ 1));
            i >>= 1;
        }
        out
    }
}
