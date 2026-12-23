//! The Merkle tree of [`bhram_core::merkle`], grown one leaf at a time.
//! It keeps the full subtrees, so the root and any path of any earlier
//! size cost a few hashes instead of the whole list.

use alloc::vec::Vec;
use bhram_core::hash::tagged_hash;
use bhram_core::Hash32;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Tree {
    /// `levels[l][i]`: the full subtree over leaves `i * 2^l ..`.
    levels: Vec<Vec<[u8; 32]>>,
}

fn node(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    tagged_hash("merkle-node", &[a, b])
}
fn half_up(n: usize) -> usize {
    n.div_ceil(2)
}

impl Tree {
    pub fn len(&self) -> usize {
        self.levels.first().map_or(0, Vec::len)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn push(&mut self, leaf: &[u8; 32]) {
        let mut hash = tagged_hash("merkle-leaf", &[leaf]);
        let mut level = 0usize;
        loop {
            if self.levels.len() <= level {
                self.levels.push(Vec::new());
            }
            let Some(row) = self.levels.get_mut(level) else {
                return;
            };
            let left = if row.len() % 2 == 1 {
                row.last().copied()
            } else {
                None
            };
            row.push(hash);
            let Some(left) = left else { return };
            hash = node(&left, &hash);
            level = level.saturating_add(1);
        }
    }
    /// Back to the first `count` leaves.
    pub fn truncate(&mut self, count: usize) {
        let mut width = count;
        for row in &mut self.levels {
            row.truncate(width);
            width /= 2;
        }
    }
    /// Node `at` of `level` in the tree over the first `count` leaves.
    fn at(&self, level: usize, at: usize, count: usize) -> Option<[u8; 32]> {
        let shift = u32::try_from(level).ok()?;
        let end = at.checked_add(1)?.checked_shl(shift)?;
        if end <= count {
            return self.levels.get(level)?.get(at).copied();
        }
        let below = level.checked_sub(1)?;
        let left_at = at.checked_mul(2)?;
        let right_at = left_at.checked_add(1)?;
        let left = self.at(below, left_at, count)?;
        if right_at.checked_shl(shift.checked_sub(1)?)? < count {
            Some(node(&left, &self.at(below, right_at, count)?))
        } else {
            Some(left)
        }
    }
    /// Root over the first `count` leaves; `None` if there are fewer.
    pub fn root(&self, tag: &str, count: usize) -> Option<Hash32> {
        if count > self.len() {
            return None;
        }
        let top = if count == 0 {
            [0; 32]
        } else {
            let (mut level, mut width) = (0usize, count);
            while width > 1 {
                width = half_up(width);
                level = level.checked_add(1)?;
            }
            self.at(level, 0, count)?
        };
        Some(Hash32(tagged_hash(
            "merkle-root",
            &[tag.as_bytes(), &(count as u64).to_le_bytes(), &top],
        )))
    }
    /// Path of leaf `index` in the tree over the first `count` leaves.
    pub fn path(&self, count: usize, index: usize) -> Option<Vec<Hash32>> {
        if count > self.len() || index >= count {
            return None;
        }
        let (mut level, mut width, mut at) = (0usize, count, index);
        let mut path = Vec::new();
        while width > 1 {
            let other = at ^ 1;
            if other < width {
                path.push(Hash32(self.at(level, other, count)?));
            }
            at /= 2;
            width = half_up(width);
            level = level.checked_add(1)?;
        }
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_core::merkle::{merkle_path, merkle_root};

    /// Every size and every leaf up to 70: the same root and path as the
    /// one tree of bhram-core.
    #[test]
    fn same_as_core() {
        let leaves: Vec<[u8; 32]> = (0..70u8).map(|i| [i; 32]).collect();
        let mut tree = Tree::default();
        for l in &leaves {
            tree.push(l);
        }
        for n in 0..=leaves.len() {
            assert_eq!(tree.root("t", n), Some(merkle_root("t", &leaves[..n])));
            for i in 0..n {
                assert_eq!(tree.path(n, i), merkle_path(&leaves[..n], i).ok());
            }
            assert_eq!(tree.path(n, n), None);
        }
        assert_eq!(tree.root("t", 71), None);
        for n in (0..70).rev() {
            tree.truncate(n);
            let mut fresh = Tree::default();
            leaves[..n].iter().for_each(|l| fresh.push(l));
            assert_eq!(tree.root("t", n), fresh.root("t", n));
            tree.push(&leaves[n]);
            assert_eq!(tree.root("t", n + 1), Some(merkle_root("t", &leaves[..=n])));
            tree.truncate(n);
        }
    }
}
