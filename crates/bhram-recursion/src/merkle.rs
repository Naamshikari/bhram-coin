//! Merkle trees over the columns of an encoded table, with BLAKE3.
//!
//! Plain BLAKE3 calls with a one-byte domain at the front, so that a leaf can never pass for a node
//! (rule from the note's hash-modes page: fixed keys or plain calls, never data in the key):
//! leaf = BLAKE3(0x00 || salt (32 bytes) || the column's words, 8 bytes LE each), node = BLAKE3(0x01 || l || r).
//! The salt hides an unopened column; it is part of the opening.
pub type Digest = [u8; 32];

pub fn leaf(salt: &Digest, column: &[u64]) -> Digest {
    let mut h = blake3::Hasher::new();
    h.update(&[0]);
    h.update(salt);
    for w in column {
        h.update(&w.to_le_bytes());
    }
    *h.finalize().as_bytes()
}

pub fn node(l: &Digest, r: &Digest) -> Digest {
    let mut h = blake3::Hasher::new();
    h.update(&[1]);
    h.update(l);
    h.update(r);
    *h.finalize().as_bytes()
}

/// All levels of a tree, leaves first. The number of leaves must be a power of two.
pub struct Tree {
    levels: Vec<Vec<Digest>>,
}

impl Tree {
    pub fn new(leaves: Vec<Digest>) -> Tree {
        assert!(leaves.len().is_power_of_two());
        let mut levels = vec![leaves];
        while levels.last().map_or(0, Vec::len) > 1 {
            let up = levels.last().unwrap().chunks(2).map(|p| node(&p[0], &p[1])).collect();
            levels.push(up);
        }
        Tree { levels }
    }
    pub fn root(&self) -> Digest {
        self.levels.last().unwrap()[0]
    }
    pub fn depth(&self) -> usize {
        self.levels.len() - 1
    }
    /// The siblings that the leaves at `at` (ascending, distinct) need, in the order [`verify`] reads them.
    pub fn open(&self, at: &[usize]) -> Vec<Digest> {
        let mut out = vec![];
        let mut cur: Vec<usize> = at.to_vec();
        for level in &self.levels[..self.depth()] {
            let mut next = vec![];
            let mut i = 0;
            while i < cur.len() {
                let p = cur[i];
                if i + 1 < cur.len() && cur[i + 1] == p ^ 1 {
                    i += 2;
                } else {
                    out.push(level[p ^ 1]);
                    i += 1;
                }
                next.push(p / 2);
            }
            cur = next;
        }
        out
    }
}

/// Checks leaves (index, digest), ascending and distinct, against `root` in a tree of `depth`, with the
/// siblings of [`Tree::open`]. Refuses unless every sibling is used exactly once.
pub fn verify(root: &Digest, depth: usize, leaves: &[(usize, Digest)], siblings: &[Digest]) -> bool {
    if leaves.is_empty() || leaves.windows(2).any(|w| w[0].0 >= w[1].0) || leaves.last().unwrap().0 >> depth != 0 {
        return false;
    }
    let mut cur: Vec<(usize, Digest)> = leaves.to_vec();
    let mut s = siblings.iter();
    for _ in 0..depth {
        let mut next = vec![];
        let mut i = 0;
        while i < cur.len() {
            let (p, d) = cur[i];
            let (l, r) = if i + 1 < cur.len() && cur[i + 1].0 == p ^ 1 {
                i += 2;
                (d, cur[i - 1].1)
            } else {
                i += 1;
                let Some(o) = s.next() else { return false };
                if p & 1 == 0 { (d, *o) } else { (*o, d) }
            };
            next.push((p / 2, node(&l, &r)));
        }
        cur = next;
    }
    s.next().is_none() && cur.len() == 1 && cur[0].1 == *root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openings_verify_and_damage_is_refused() {
        let leaves: Vec<Digest> = (0..64u64).map(|i| leaf(&[i as u8; 32], &[i, i * 3])).collect();
        let t = Tree::new(leaves.clone());
        for at in [vec![0], vec![5, 6, 7], vec![1, 2, 40, 63], (0..64).collect()] {
            let sib = t.open(&at);
            let ls: Vec<_> = at.iter().map(|&i| (i, leaves[i])).collect();
            assert!(verify(&t.root(), 6, &ls, &sib));
            // one bit of any part
            let mut bad = ls.clone();
            bad[0].1[3] ^= 1;
            assert!(!verify(&t.root(), 6, &bad, &sib));
            if !sib.is_empty() {
                let mut s2 = sib.clone();
                s2[0][0] ^= 1;
                assert!(!verify(&t.root(), 6, &ls, &s2));
                assert!(!verify(&t.root(), 6, &ls, &sib[1..]));
            }
            let mut more = sib.clone();
            more.push([0; 32]);
            assert!(!verify(&t.root(), 6, &ls, &more));
        }
        assert!(!verify(&t.root(), 6, &[(64, leaves[0])], &[]));
        assert!(!verify(&t.root(), 6, &[(3, leaves[3]), (3, leaves[3])], &t.open(&[3])));
        // a node is never a leaf: their domains differ
        assert_ne!(leaf(&[0; 32], &[]), node(&[0; 32], &[0; 32]));
    }
}
