//! The constraints inside a hash block, as a *triple*: docs/RECURSION-SPEC.md, section 6.
//!
//! Bit (i, j) of a block is bit i of its word j. For each constraint word j' < 256 the triple gives three
//! linear forms of the block's bits as XORs of shifted and masked words; constraint (i, j') says bit i of
//! A_j' AND bit i of B_j' equals bit i of C_j'. The same triple holds in every block, and an all-zero block
//! satisfies it.
use crate::field::K;
use crate::table::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    /// Source word within the block.
    pub word: u8,
    /// Left by this many places if positive, right if negative.
    pub shift: i8,
    pub mask: u64,
}

impl Op {
    fn apply(&self, w: u64) -> u64 {
        let s = if self.shift >= 0 { w << self.shift } else { w >> (-self.shift) };
        s & self.mask
    }
}

/// For each of the 256 constraint words: the forms A, B, C.
#[derive(Clone, Debug, Default)]
pub struct Triple {
    pub rows: Vec<[Vec<Op>; 3]>,
}

impl Triple {
    /// The three sides of constraint word j' of a block.
    pub fn sides(&self, block: &[u64], j: usize) -> [u64; 3] {
        let r = &self.rows[j];
        [0, 1, 2].map(|s| r[s].iter().fold(0, |x, o| x ^ o.apply(block[o.word as usize])))
    }
    pub fn holds(&self, block: &[u64]) -> bool {
        (0..256).all(|j| {
            let [a, b, c] = self.sides(block, j);
            a & b == c
        })
    }
    /// The triple as circuit number 0 of the table of all matrices: rows (i, j') and columns (i', j), the bit
    /// position low; C, A and B are matrices 0, 1 and 2.
    pub fn entries(&self) -> Vec<Entry> {
        let mut set = std::collections::BTreeMap::new();
        for (jp, row) in self.rows.iter().enumerate() {
            for (side, ops) in row.iter().enumerate() {
                for o in ops {
                    for i in (0..64i32).filter(|i| o.mask >> i & 1 == 1) {
                        let src = i - o.shift as i32;
                        if (0..64).contains(&src) {
                            let at = ([1u8, 2, 0][side], (jp * 64) as u32 + i as u32, o.word as u32 * 64 + src as u32);
                            *set.entry(at).or_insert(false) ^= true;
                        }
                    }
                }
            }
        }
        set.into_iter().filter(|x| x.1).map(|((m, row, col), _)| Entry { m, row, col, k: K::ONE }).collect()
    }
    pub fn valid(&self) -> bool {
        self.rows.len() == 256 && self.rows.iter().flatten().flatten().all(|o| o.shift.unsigned_abs() < 64)
    }
}
