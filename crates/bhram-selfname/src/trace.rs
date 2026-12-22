//! Fills the trace of [`crate::circuit`]. Not trusted by the verifier: a
//! mistake here gives a proof that is refused, never a false one.
//! `compress` is bhram-private's, unchanged in substance.

use crate::circuit::col::*;
use crate::circuit::*;
use crate::hash::{self, Digest, Role};
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrix;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Everything the arming proof hides.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Witness {
    pub s: Digest,
    /// `x[i,0]`; `x[i,1]` is `x[i,0] + s`.
    pub x0: Vec<Digest>,
    pub slot: u32,
    pub window: u32,
    /// Bond tree siblings, leaf level first, and the bond's position.
    pub path: Vec<Digest>,
    pub position: u64,
}

pub struct Trace {
    pub values: Vec<F>,
    pub slot: usize,
}

fn block_words(block: &[u8; 64]) -> [u32; 16] {
    let mut out = [0u32; 16];
    for (w, c) in out.iter_mut().zip(block.chunks(4)) {
        *w = c.iter().rev().fold(0, |acc, b| acc << 8 | u32::from(*b));
    }
    out
}

impl Trace {
    pub fn new(shape: Shape) -> Self {
        Self {
            values: F::zero_vec(shape.rows() * WIDTH),
            slot: 0,
        }
    }
    pub fn put(&mut self, row: usize, column: usize, v: u32) {
        let at = (self.slot * ROWS_PER_SLOT + row) * WIDTH + column;
        if let Some(cell) = self.values.get_mut(at) {
            *cell = F::from_u32(v);
        }
    }
    fn put_bits(&mut self, row: usize, column: usize, word: u32) {
        for i in 0..32 {
            self.put(row, column + i, (word >> i) & 1);
        }
    }
    pub fn put_limbs(&mut self, row: usize, column: usize, word: u32) {
        self.put(row, column, word & 0xffff);
        self.put(row, column + 1, word >> 16);
    }
    fn put_digest_all(&mut self, column: usize, d: &Digest) {
        for (i, w) in words(d).iter().enumerate() {
            for r in 0..ROWS_PER_SLOT {
                self.put_limbs(r, column + 2 * i, *w);
            }
        }
    }

    pub fn compress(&mut self, key: &Digest, block: &[u8; 64]) -> Digest {
        let key = words(key);
        let mut m = block_words(block);
        for (w, word) in m.iter().enumerate() {
            self.put_bits(w / 8, 32 * (w % 8), *word);
        }
        let store_message = |t: &mut Self, row: usize, m: &[u32; 16]| {
            for (w, word) in m.iter().enumerate() {
                t.put_limbs(row, M + 2 * w, *word);
            }
        };
        store_message(self, 0, &m);
        store_message(self, 1, &m);
        let mut a: [u32; 4] = core::array::from_fn(|l| key[l]);
        let mut b: [u32; 4] = core::array::from_fn(|l| key[4 + (l + 1) % 4]);
        let mut c: [u32; 4] = core::array::from_fn(|l| IV[(l + 2) % 4]);
        let mut d: [u32; 4] = core::array::from_fn(|l| TAIL[(l + 3) % 4]);
        for step in 0..=28 {
            let row = 2 + step;
            store_message(self, row, &m);
            for l in 0..4 {
                self.put_limbs(row, A + 2 * l, a[l]);
                self.put_limbs(row, C + 2 * l, c[l]);
                self.put_bits(row, B + 32 * l, b[l]);
                self.put_bits(row, D + 32 * l, d[l]);
            }
            if step == 28 {
                break;
            }
            let h = step % 4;
            let shift = match h {
                0 => [3, 2, 1],
                2 => [1, 2, 3],
                _ => [0, 0, 0],
            };
            let (r1, r2) = ROT[h % 2];
            let old = (a, b, c, d);
            for l in 0..4 {
                let x = m[TAKES[h][l]];
                let bi = old.1[(l + shift[0]) % 4];
                let low = (old.0[l] & 0xffff) + (bi & 0xffff) + (x & 0xffff);
                let high = (old.0[l] >> 16) + (bi >> 16) + (x >> 16) + (low >> 16);
                self.put(row + 1, CARRY + 2 * l, low >> 16);
                self.put(row + 1, CARRY + 2 * l + 1, high >> 16);
                a[l] = old.0[l].wrapping_add(bi).wrapping_add(x);
                d[l] = (old.3[(l + shift[2]) % 4] ^ a[l]).rotate_right(r1 as u32);
                c[l] = old.2[(l + shift[1]) % 4].wrapping_add(d[l]);
                b[l] = (bi ^ c[l]).rotate_right(r2 as u32);
            }
            if h == 3 {
                m = core::array::from_fn(|i| m[PERM[i]]);
            }
        }
        store_message(self, 31, &m);
        let mut out = [0u32; 8];
        for j in 0..4 {
            out[j] = a[j] ^ c[(j + 2) % 4];
            out[4 + j] = b[(j + 3) % 4] ^ d[(j + 1) % 4];
            self.put_bits(31, B + 32 * j, a[j]);
            self.put_bits(31, D + 32 * j, out[j]);
            self.put_limbs(31, A + 2 * j, out[j]);
            self.put_limbs(31, C + 2 * j, out[4 + j]);
        }
        self.slot += 1;
        let mut digest = [0u8; 32];
        for (c, w) in digest.chunks_mut(4).zip(out) {
            c.copy_from_slice(&w.to_le_bytes());
        }
        digest
    }
}

/// The trace and the public values it leads to. `None` if the witness
/// does not fit the shape.
pub fn generate(shape: Shape, w: &Witness) -> Option<(RowMajorMatrix<F>, Digest, Digest, Digest)> {
    generate_with(shape, w, None)
}

/// As [`generate`], but pair `bad.0` uses `x1 = bad.1` instead of
/// `x0 + s`, everything else computed honestly from it. Tests use it to
/// play a cheat whose pair would not name him.
#[doc(hidden)]
pub fn generate_with(
    shape: Shape,
    w: &Witness,
    bad: Option<(usize, Digest)>,
) -> Option<(RowMajorMatrix<F>, Digest, Digest, Digest)> {
    if w.x0.len() != shape.pairs || w.path.len() != shape.depth || w.slot >> shape.slot_bits != 0 {
        return None;
    }
    let mut t = Trace::new(shape);
    let mut chain = *Role::Chain.key();
    for (i, x0) in w.x0.iter().enumerate() {
        let i32 = i as u32;
        t.put_digest_all(NK, &chain);
        let l0 = t.compress(Role::Leaf.key(), &hash::leaf_block(x0, i32, 0));
        let x1 = match bad {
            Some((j, v)) if j == i => v,
            _ => hash::add(x0, &w.s),
        };
        // Carries of x0 + s on row 0 of LEAF(i,1), and L(i,0) held there.
        for (l, (a, b)) in x0.chunks(2).zip(w.s.chunks(2)).enumerate() {
            let a = u32::from(u16::from_le_bytes([a[0], a[1]]));
            let b = u32::from(u16::from_le_bytes([b[0], b[1]]));
            t.put(0, XC + l, (a + b) >> 16);
        }
        t.put_digest_all(HOLD, &l0);
        t.put_digest_all(NK, &chain);
        let l1 = t.compress(Role::Leaf.key(), &hash::leaf_block(&x1, i32, 1));
        t.put_digest_all(NK, &chain);
        chain = t.compress(&chain, &hash::join(&l0, &l1));
    }
    let r = chain;
    let rest_from = t.slot;
    let mut node = t.compress(Role::Bond.key(), &hash::bond_block(&w.s));
    for (level, sibling) in w.path.iter().enumerate() {
        let bit = ((w.position >> level) & 1) as u32;
        let block = if bit == 0 {
            hash::join(&node, sibling)
        } else {
            hash::join(sibling, &node)
        };
        t.put(0, DIR, bit);
        node = t.compress(Role::Node.key(), &block);
    }
    let tag = t.compress(Role::Tag.key(), &hash::tag_block(&w.s, w.window, w.slot));
    while t.slot < shape.slots() {
        t.compress(Role::Leaf.key(), &[0u8; 64]);
    }
    let end = t.slot;
    for slot in rest_from..end {
        t.slot = slot;
        t.put_digest_all(NK, &chain);
    }
    for slot in 0..end {
        t.slot = slot;
        t.put_digest_all(S, &w.s);
    }
    Some((RowMajorMatrix::new(t.values, WIDTH), r, node, tag))
}
