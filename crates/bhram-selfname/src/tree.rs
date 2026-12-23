//! The tree of mature bonds, one record per node that is not empty. A
//! removed bond becomes the empty leaf.

use crate::error::Result;
use crate::hash::{self, Digest};
use crate::records::{key, read, write, Records, RecordsMut};
use bhram_core::Hash32;

pub const EMPTY: Digest = [0; 32];

pub struct BondTree {
    depth: usize,
    /// Root of an empty subtree, by height.
    zeros: Vec<Digest>,
}
/// Where the ledger keeps a node: `level` 0 are the leaves, and a wallet
/// reads its bond's path here.
pub fn node_key(level: usize, i: u64) -> Hash32 {
    key("node", &[&(level as u64).to_le_bytes(), &i.to_le_bytes()])
}
impl BondTree {
    pub fn new(depth: usize) -> Self {
        let mut zeros = vec![EMPTY];
        for l in 0..depth {
            let z = zeros.get(l).copied().unwrap_or(EMPTY);
            zeros.push(hash::node(&z, &z));
        }
        Self { depth, zeros }
    }
    pub fn capacity(&self) -> u64 {
        1u64.checked_shl(self.depth as u32).unwrap_or(u64::MAX)
    }
    fn zero(&self, level: usize) -> Digest {
        self.zeros.get(level).copied().unwrap_or(EMPTY)
    }
    fn at(&self, r: &impl Records, level: usize, i: u64) -> Result<Digest> {
        let node = read::<Hash32>(r, &node_key(level, i))?;
        Ok(node.map_or_else(|| self.zero(level), |h| h.0))
    }
    pub fn set(&self, r: &mut impl RecordsMut, mut i: u64, leaf: Digest) -> Result<()> {
        let mut v = leaf;
        for level in 0..=self.depth {
            let k = node_key(level, i);
            if v == self.zero(level) {
                r.delete(&k);
            } else {
                write(r, k, &Hash32(v))?;
            }
            if level == self.depth {
                break;
            }
            let sib = self.at(r, level, i ^ 1)?;
            v = if i & 1 == 0 {
                hash::node(&v, &sib)
            } else {
                hash::node(&sib, &v)
            };
            i >>= 1;
        }
        Ok(())
    }
    pub fn root(&self, r: &impl Records) -> Result<Digest> {
        self.at(r, self.depth, 0)
    }
    /// The root while there is no bond.
    pub fn empty_root(&self) -> Digest {
        self.zero(self.depth)
    }
    /// Siblings from the leaf level up.
    pub fn path(&self, r: &impl Records, mut i: u64) -> Result<Vec<Digest>> {
        let mut out = Vec::with_capacity(self.depth);
        for level in 0..self.depth {
            out.push(self.at(r, level, i ^ 1)?);
            i >>= 1;
        }
        Ok(out)
    }
}
