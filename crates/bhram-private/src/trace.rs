//! Fills in the trace of [`crate::circuit`] from the private data. This
//! side is not trusted by the verifier: a mistake here gives a proof
//! that is refused, never a false one that is accepted.

use crate::circuit::col::*;
use crate::circuit::*;
use crate::hash::{self, Digest, Role};
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrix;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// A note being spent, with the secrets that allow it.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct InputWitness {
    pub spend_key: Digest,
    pub nullifier_key: Digest,
    pub value: u64,
    pub blinding: [u8; 24],
    pub position: u32,
    /// Sibling at each level, leaves first.
    pub path: [Digest; DEPTH],
    /// A dummy has value zero and is in no tree.
    pub dummy: bool,
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct OutputWitness {
    pub owner: Digest,
    pub value: u64,
    pub blinding: [u8; 24],
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Witness {
    pub inputs: [InputWitness; 2],
    pub outputs: [OutputWitness; 2],
}

impl InputWitness {
    pub fn owner(&self) -> Digest {
        hash::hash(
            Role::Owner,
            &hash::join(&self.spend_key, &self.nullifier_key),
        )
    }
    pub fn commitment(&self) -> Digest {
        hash::hash(
            Role::Note,
            &hash::note_block(&self.owner(), self.value, &self.blinding),
        )
    }
    pub fn nullifier(&self, tree: u32) -> Digest {
        hash::nullifier(&self.nullifier_key, &self.commitment(), self.position, tree)
    }
}
impl OutputWitness {
    pub fn commitment(&self) -> Digest {
        hash::hash(
            Role::Note,
            &hash::note_block(&self.owner, self.value, &self.blinding),
        )
    }
}

/// The trace while it is being filled, slot by slot.
pub struct Trace {
    /// Columns of the circuit it is for.
    pub width: usize,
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
    pub fn put(&mut self, row: usize, column: usize, v: u32) {
        let at = (self.slot * ROWS_PER_SLOT + row) * self.width + column;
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
    /// Same value in every row of the slot.
    pub fn put_all(&mut self, column: usize, v: u32) {
        for r in 0..ROWS_PER_SLOT {
            self.put(r, column, v);
        }
    }

    /// Compute one compression into the next slot.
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

        // State by lane of the last half-round.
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

pub fn generate(w: &Witness, tree: u32, value_in: u64, value_out: u64) -> RowMajorMatrix<F> {
    let mut t = Trace {
        width: WIDTH,
        values: F::zero_vec(ROWS * WIDTH),
        slot: 0,
    };
    // Running totals as signed numbers, before each slot.
    let mut sums = [0i64; 2];
    let mut sum_rows: Vec<[i64; 2]> = Vec::with_capacity(ROWS);
    let settle = |sums: &mut [i64; 2], rows: &mut Vec<[i64; 2]>, value: Option<(u64, i64)>| {
        for r in 0..ROWS_PER_SLOT {
            rows.push(*sums);
            if let (1, Some((v, sign))) = (r, value) {
                for (s, part) in sums.iter_mut().zip(split_value(v)) {
                    *s += sign * i64::from(part);
                }
            }
        }
    };

    for input in &w.inputs {
        let nk = words(&input.nullifier_key);
        let first = t.slot;
        let owner = t.compress(
            Role::Owner.key(),
            &hash::join(&input.spend_key, &input.nullifier_key),
        );
        settle(&mut sums, &mut sum_rows, None);
        let commitment = t.compress(
            Role::Note.key(),
            &hash::note_block(&owner, input.value, &input.blinding),
        );
        settle(&mut sums, &mut sum_rows, Some((input.value, 1)));
        t.compress(
            &input.nullifier_key,
            &hash::nullifier_block(&commitment, input.position, tree),
        );
        settle(&mut sums, &mut sum_rows, None);
        let mut node = commitment;
        for (level, sibling) in input.path.iter().enumerate() {
            let bit = (input.position >> level) & 1;
            let block = if bit == 0 {
                hash::join(&node, sibling)
            } else {
                hash::join(sibling, &node)
            };
            t.put(0, DIR, bit);
            let level = level as u32;
            // What is left of the position once this level's bit is used.
            t.put_all(POS, input.position >> (level + 1) << (level + 1));
            node = t.compress(Role::Node.key(), &block);
            settle(&mut sums, &mut sum_rows, None);
        }
        let last = t.slot;
        for slot in first..last {
            t.slot = slot;
            t.put_all(REAL, u32::from(!input.dummy));
            if slot > first {
                for (i, word) in nk.iter().enumerate() {
                    for r in 0..ROWS_PER_SLOT {
                        t.put_limbs(r, NK + 2 * i, *word);
                    }
                }
            } else if first > 0 {
                // Still the first input's key.
                for (i, word) in words(&w.inputs[0].nullifier_key).iter().enumerate() {
                    for r in 0..ROWS_PER_SLOT {
                        t.put_limbs(r, NK + 2 * i, *word);
                    }
                }
            }
        }
        t.slot = last;
    }
    for output in &w.outputs {
        for (i, word) in words(&w.inputs[1].nullifier_key).iter().enumerate() {
            for r in 0..ROWS_PER_SLOT {
                t.put_limbs(r, NK + 2 * i, *word);
            }
        }
        t.compress(
            Role::Note.key(),
            &hash::note_block(&output.owner, output.value, &output.blinding),
        );
        settle(&mut sums, &mut sum_rows, Some((output.value, -1)));
    }

    for (row, s) in t.values.chunks_mut(WIDTH).zip(&sum_rows) {
        row[SUM_LO] = F::from_i64(s[0]);
        row[SUM_HI] = F::from_i64(s[1]);
    }
    // Carry between the two halves of the balance.
    let low = sums[0] + i64::from(split_value(value_in)[0]) - i64::from(split_value(value_out)[0]);
    let carry = (low >> LOW_BITS).clamp(-2, 2) + 2;
    t.slot = SLOTS - 1;
    t.put(31, CARRY, carry.min(2) as u32);
    t.put(31, CARRY + 1, (carry - carry.min(2)) as u32);

    RowMajorMatrix::new(t.values, WIDTH)
}
