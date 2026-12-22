//! BLAKE3 compressions as an algebraic table, 32 rows each.
//!
//! The arithmetic is the pool circuit's (`bhram_private::circuit`), with
//! a free chaining value, block length, counter and flags. A slot talks
//! to the rest of the circuit over the word bus, one word per row:
//!
//! ```text
//! rows 0..8    chaining value words (in a NODE slot, row 0: path bit)
//! rows 8..24   message words
//! rows 24..32  digest words
//! ```
//!
//! A NODE slot is one step up a Merkle path. Its message holds the
//! digest of the slot just before it on the side the path bit says, and
//! a sibling that nothing else constrains.

use crate::wires::{Bus, F};
use bhram_private::circuit::{IV, PERM, ROT, TAKES};
use p3_air::{Air, AirBuilder, BaseAir, WindowAccess};
use p3_field::PrimeCharacteristicRing;
use p3_lookup::InteractionBuilder;
use p3_matrix::dense::RowMajorMatrix;
use std::borrow::Cow;

pub const ROWS: usize = 32;

mod col {
    pub const B: usize = 0; // [4 lanes][32 bits]
    pub const D: usize = 128;
    pub const A: usize = 256; // [4][2 limbs]
    pub const C: usize = 264;
    pub const CARRY: usize = 272;
    pub const M: usize = 280; // [16 words][2 limbs]
    /// Chaining value in rows 0..8, digest in rows 8..32.
    pub const K: usize = 312; // [8 words][2 limbs]
    pub const DIR: usize = 328;
    /// The word this row puts on the bus.
    pub const BUS: usize = 329; // [2 limbs]
    pub const WIDTH: usize = 331;
}
use col::*;
pub const WIDTH: usize = col::WIDTH;

/// Fixed columns.
pub mod pre {
    pub const ADDR: usize = 0;
    pub const MULT: usize = 1;
    /// Flags, block length and counter; read on row 2.
    pub const TAIL: usize = 2;
    /// This slot is a NODE.
    pub const NODE: usize = 3;
    /// On row 31 only: the next slot is a NODE above this one.
    pub const LINK: usize = 4;
    pub const WIDTH: usize = 5;
}

pub const IV8: [u32; 8] = [
    IV[0],
    IV[1],
    IV[2],
    IV[3],
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];
pub const CHUNK_START: u32 = 1;
pub const CHUNK_END: u32 = 2;
pub const PARENT: u32 = 4;
pub const ROOT: u32 = 8;

/// flags | length << 8 | counter << 16
pub const fn tail(flags: u32, len: u32, counter: u32) -> u32 {
    flags | len << 8 | counter << 16
}
pub const NODE_TAIL: u32 = tail(CHUNK_START | CHUNK_END | ROOT, 64, 0);

/// `[r][w]`: where message word `w` is held in the M columns on row `r`.
const PLACE: [[usize; 16]; 24] = {
    let mut at = [0usize; 16];
    let mut i = 0;
    while i < 16 {
        at[i] = i;
        i += 1;
    }
    let mut out = [[0usize; 16]; 24];
    let mut row = 0;
    while row < 24 {
        i = 0;
        while i < 16 {
            out[row][at[i]] = i;
            i += 1;
        }
        // The message is permuted from row 5 to 6, 9 to 10 and so on.
        if row >= 2 && (row - 2) % 4 == 3 {
            let mut next = [0usize; 16];
            i = 0;
            while i < 16 {
                next[i] = at[PERM[i]];
                i += 1;
            }
            at = next;
        }
        row += 1;
    }
    out
};

/// Periodic selectors: one per row, then sums of them.
const HALF: usize = 32;
const KEEP_M: usize = 36;
const KEEP_K: usize = 37;
const SELECTORS: usize = 38;

fn selectors() -> Vec<Vec<F>> {
    let mut s = vec![F::zero_vec(ROWS); SELECTORS];
    for r in 0..ROWS {
        s[r][r] = F::ONE;
        if (2..30).contains(&r) {
            s[HALF + (r - 2) % 4][r] = F::ONE;
        }
        if r < 31 && !((2..30).contains(&r) && (r - 2) % 4 == 3) {
            s[KEEP_M][r] = F::ONE;
        }
        if r != 7 && r != 31 {
            s[KEEP_K][r] = F::ONE;
        }
    }
    s
}

#[derive(Clone)]
pub struct BlakeAir {
    selectors: Vec<Vec<F>>,
    pub fixed: Option<RowMajorMatrix<F>>,
}

impl BlakeAir {
    pub fn new(fixed: Option<RowMajorMatrix<F>>) -> Self {
        Self {
            selectors: selectors(),
            fixed,
        }
    }
}

impl BaseAir<F> for BlakeAir {
    fn width(&self) -> usize {
        WIDTH
    }
    fn preprocessed_width(&self) -> usize {
        pre::WIDTH
    }
    fn preprocessed_trace(&self) -> Option<RowMajorMatrix<F>> {
        self.fixed.clone()
    }
    fn preprocessed_next_row_columns(&self) -> Vec<usize> {
        vec![]
    }
    fn num_periodic_columns(&self) -> usize {
        SELECTORS
    }
    fn periodic_columns(&self) -> Cow<'_, [Vec<F>]> {
        Cow::Borrowed(&self.selectors)
    }
}

fn limb(word: u32, half: usize) -> u32 {
    (word >> (16 * half)) & 0xffff
}

impl<AB: AirBuilder<F = F> + InteractionBuilder> Air<AB> for BlakeAir {
    // Indices below are all compile-time layout constants.
    fn eval(&self, builder: &mut AB) {
        let main = builder.main();
        let (cur, next) = (main.current_slice(), main.next_slice());
        let fixed = builder.preprocessed().clone();
        let fixed: Vec<AB::Expr> = fixed.current_slice().iter().map(|v| (*v).into()).collect();
        let sel: Vec<AB::Expr> = builder
            .periodic_values()
            .iter()
            .map(|v| (*v).into())
            .collect();
        let sel = |i: usize| sel[i].clone();
        let node = || fixed[pre::NODE].clone();

        let c32 = |v: u32| AB::Expr::from(F::from_u32(v));
        let two16 = c32(1 << 16);
        // 2^32 as a field element.
        let two32 = AB::Expr::from(F::from_u64(1 << 32));

        // Low or high 16 bits of a 32-bit word given bit by bit.
        fn pack<E: PrimeCharacteristicRing>(half: usize, bit: impl Fn(usize) -> E) -> E {
            (0..16)
                .rev()
                .fold(E::ZERO, |acc, i| acc.double() + bit(16 * half + i))
        }
        let xor = |x: AB::Var, y: AB::Var| -> AB::Expr { x + y - (x * y).double() };
        let b = |row: &[AB::Var], lane: usize, bit: usize| row[B + 32 * lane + bit];
        let d = |row: &[AB::Var], lane: usize, bit: usize| row[D + 32 * lane + bit];
        let at = |row: &[AB::Var], base: usize, i: usize, half: usize| row[base + 2 * i + half];

        for i in 0..256 {
            builder.assert_bool(cur[i]);
        }
        builder.assert_bool(cur[DIR]);
        for i in 0..8 {
            let k: AB::Expr = cur[CARRY + i].into();
            builder.assert_zero(k.clone() * (k.clone() - AB::Expr::ONE) * (k - AB::Expr::TWO));
        }

        // Rows 0 and 1: message words are 32-bit numbers.
        for w in 0..16 {
            for half in 0..2 {
                let packed = pack(half, |i| cur[32 * (w % 8) + i].into());
                builder
                    .when(sel(w / 8))
                    .assert_eq(cur[M + 2 * w + half], packed);
            }
        }
        // The message, permuted after each round.
        for w in 0..16 {
            for half in 0..2 {
                let n = next[M + 2 * w + half];
                builder
                    .when(sel(KEEP_M))
                    .assert_eq(n, cur[M + 2 * w + half]);
                builder
                    .when(sel(HALF + 3))
                    .assert_eq(n, cur[M + 2 * PERM[w] + half]);
            }
        }
        for l in 0..16 {
            builder.when(sel(KEEP_K)).assert_eq(next[K + l], cur[K + l]);
        }

        // Row 2: starting state, stored the way a diagonal half-round
        // leaves it, so the first half-round needs no special case.
        for lane in 0..4 {
            for half in 0..2 {
                let b_limb = pack(half, |i| b(cur, lane, i).into());
                let key_b = 4 + (lane + 1) % 4;
                let mut on = builder.when(sel(2));
                on.assert_eq(at(cur, A, lane, half), at(cur, K, lane, half));
                on.assert_eq(b_limb, at(cur, K, key_b, half));
                on.assert_eq(at(cur, C, lane, half), c32(limb(IV[(lane + 2) % 4], half)));
            }
        }
        // D is flags, counter low, counter high, length. All are below
        // 2^8, so one fixed number names them and every other bit is 0.
        let byte = |lane: usize| {
            (0..8)
                .rev()
                .fold(AB::Expr::ZERO, |acc, i| acc.double() + d(cur, lane, i))
        };
        let state = byte(0) + byte(3) * c32(1 << 8) + byte(1) * two16.clone();
        builder.when(sel(2)).assert_eq(state, fixed[pre::TAIL].clone());
        let rest = (0..128)
            .filter(|i| i % 32 >= 8 || i / 32 == 2)
            .fold(AB::Expr::ZERO, |acc, i| acc + cur[D + i]);
        builder.when(sel(2)).assert_zero(rest);
        // A NODE hashes one whole block, from the standard start.
        for l in 0..16 {
            builder
                .when(sel(2) * node())
                .assert_eq(cur[K + l], c32(limb(IV8[l / 2], l % 2)));
        }

        // The 28 half-rounds. Each computes, for every lane,
        //   a' = a + b + m;  d' = (d ^ a') >>> r1
        //   c' = c + d';     b' = (b ^ c') >>> r2
        for h in 0..4 {
            let (r1, r2) = ROT[h % 2];
            for lane in 0..4 {
                // Which stored lane holds this lane's b, c, d.
                let (lb, lc, ld) = match h {
                    0 => ((lane + 3) % 4, (lane + 2) % 4, (lane + 1) % 4),
                    2 => ((lane + 1) % 4, (lane + 2) % 4, (lane + 3) % 4),
                    _ => (lane, lane, lane),
                };
                let word = TAKES[h][lane];
                // Bits of a' and c', recovered from the xors.
                let a_new = |i: usize| xor(d(cur, ld, i), d(next, lane, (i + 32 - r1) % 32));
                let c_new = |i: usize| xor(b(cur, lb, i), b(next, lane, (i + 32 - r2) % 32));

                let mut on = builder.when(sel(HALF + h));
                for half in 0..2 {
                    on.assert_eq(at(next, A, lane, half), pack(half, a_new));
                    on.assert_eq(at(next, C, lane, half), pack(half, c_new));
                    let b_limb: AB::Expr = pack(half, |i| b(cur, lb, i).into());
                    let mut sum: AB::Expr =
                        at(cur, A, lane, half) + b_limb + at(cur, M, word, half);
                    if half == 1 {
                        sum += next[CARRY + 2 * lane].into();
                    }
                    on.assert_eq(
                        sum,
                        at(next, A, lane, half) + two16.clone() * next[CARRY + 2 * lane + half],
                    );
                }
                // c + d' - c' is 0 or 2^16 in the low half, and 0 or
                // 2^32 in all. All limbs are 16-bit, so no wrap-around
                // of the field can imitate either.
                let diff = |half: usize| -> AB::Expr {
                    let d_limb: AB::Expr = pack(half, |i| d(next, lane, i).into());
                    at(cur, C, lc, half) + d_limb - at(next, C, lane, half)
                };
                let low = diff(0);
                let all = diff(1) * two16.clone() + low.clone();
                on.assert_zero(low.clone() * (low - two16.clone()));
                on.assert_zero(all.clone() * (all - two32.clone()));
            }
        }

        // Row 30 to 31: digest word i = v[i] ^ v[i + 8]. Row 31 keeps the
        // digest in the A and C columns, bits of v[0..4] in B and bits of
        // digest words 0..4 in D.
        for j in 0..4 {
            let (lane_c, lane_b, lane_d) = ((j + 2) % 4, (j + 3) % 4, (j + 1) % 4);
            for half in 0..2 {
                let mut on = builder.when(sel(30));
                on.assert_eq(at(cur, A, j, half), pack(half, |i| b(next, j, i).into()));
                on.assert_eq(
                    at(cur, C, lane_c, half),
                    pack(half, |i| xor(b(next, j, i), d(next, j, i))),
                );
                on.assert_eq(at(next, A, j, half), pack(half, |i| d(next, j, i).into()));
                on.assert_eq(
                    at(next, C, j, half),
                    pack(half, |i| xor(b(cur, lane_b, i), d(cur, lane_d, i))),
                );
            }
        }
        for l in 0..16 {
            builder.when(sel(31)).assert_eq(cur[K + l], cur[A + l]);
            // Up the path, on the side the path bit says.
            let dir: AB::Expr = next[DIR].into();
            let (left, right) = (next[M + l], next[M + 16 + l]);
            builder.when(fixed[pre::LINK].clone()).assert_zero(
                (left - cur[K + l]) + dir * (right - left),
            );
        }

        // The word on the bus.
        for half in 0..2 {
            let mut word = AB::Expr::ZERO;
            for w in 0..8 {
                word += sel(w) * at(cur, K, w, half) + sel(24 + w) * at(cur, K, w, half);
            }
            for w in 0..16 {
                word += sel(8 + w) * at(cur, M, PLACE[8 + w][w], half);
            }
            let bit: AB::Expr = if half == 0 { cur[DIR].into() } else { AB::Expr::ZERO };
            word += sel(0) * node() * (bit - at(cur, K, 0, half));
            builder.assert_eq(cur[BUS + half], word);
        }
        Bus::Word.push(
            builder,
            fixed[pre::ADDR].clone(),
            [cur[BUS].into(), cur[BUS + 1].into()],
            fixed[pre::MULT].clone(),
        );
    }
}

/// One BLAKE3 compression, for the values.
pub fn compress(cv: &[u32; 8], block: &[u32; 16], tail: u32) -> [u32; 8] {
    run(cv, block, tail, |_, _, _, _, _, _, _| {})
}

type Lanes = [u32; 4];

/// `see(row, message, a, b, c, d, carries)` for rows 2 to 30.
fn run(
    cv: &[u32; 8],
    block: &[u32; 16],
    tail: u32,
    mut see: impl FnMut(usize, &[u32; 16], &Lanes, &Lanes, &Lanes, &Lanes, &[u32; 8]),
) -> [u32; 8] {
    let mut m = *block;
    let start = [tail >> 16, 0, (tail >> 8) & 0xff, tail & 0xff];
    let mut a: Lanes = core::array::from_fn(|l| cv[l]);
    let mut b: Lanes = core::array::from_fn(|l| cv[4 + (l + 1) % 4]);
    let mut c: Lanes = core::array::from_fn(|l| IV[(l + 2) % 4]);
    let mut d: Lanes = core::array::from_fn(|l| start[(l + 3) % 4]);
    let mut carry = [0u32; 8];
    for step in 0..=28 {
        see(2 + step, &m, &a, &b, &c, &d, &carry);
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
            carry[2 * l] = low >> 16;
            carry[2 * l + 1] = high >> 16;
            a[l] = old.0[l].wrapping_add(bi).wrapping_add(x);
            d[l] = (old.3[(l + shift[2]) % 4] ^ a[l]).rotate_right(r1 as u32);
            c[l] = old.2[(l + shift[1]) % 4].wrapping_add(d[l]);
            b[l] = (bi ^ c[l]).rotate_right(r2 as u32);
        }
        if h == 3 {
            m = core::array::from_fn(|i| m[PERM[i]]);
        }
    }
    core::array::from_fn(|j| {
        if j < 4 {
            a[j] ^ c[(j + 2) % 4]
        } else {
            b[(j - 4 + 3) % 4] ^ d[(j - 4 + 1) % 4]
        }
    })
}

/// Fill the 32 rows of one slot.
pub fn fill(rows: &mut [F], cv: &[u32; 8], block: &[u32; 16], tail: u32, dir: Option<bool>) {
    fn put(rows: &mut [F], row: usize, column: usize, v: u32) {
        rows[row * WIDTH + column] = F::from_u32(v);
    }
    fn bits(rows: &mut [F], row: usize, column: usize, word: u32) {
        for i in 0..32 {
            put(rows, row, column + i, (word >> i) & 1);
        }
    }
    fn limbs(rows: &mut [F], row: usize, column: usize, word: u32) {
        put(rows, row, column, word & 0xffff);
        put(rows, row, column + 1, word >> 16);
    }
    let mut last = ([0; 16], [0; 4]);
    let digest = run(cv, block, tail, |row, m, a, b, c, d, carry| {
        for (w, word) in m.iter().enumerate() {
            limbs(rows, row, M + 2 * w, *word);
        }
        for l in 0..4 {
            limbs(rows, row, A + 2 * l, a[l]);
            limbs(rows, row, C + 2 * l, c[l]);
            bits(rows, row, B + 32 * l, b[l]);
            bits(rows, row, D + 32 * l, d[l]);
        }
        for (i, k) in carry.iter().enumerate() {
            put(rows, row, CARRY + i, *k);
        }
        last = (*m, *a);
    });
    for (w, word) in block.iter().enumerate() {
        bits(rows, w / 8, 32 * (w % 8), *word);
        limbs(rows, 0, M + 2 * w, *word);
        limbs(rows, 1, M + 2 * w, *word);
        limbs(rows, 31, M + 2 * w, last.0[w]);
    }
    for j in 0..4 {
        bits(rows, 31, B + 32 * j, last.1[j]);
        bits(rows, 31, D + 32 * j, digest[j]);
        limbs(rows, 31, A + 2 * j, digest[j]);
        limbs(rows, 31, C + 2 * j, digest[4 + j]);
    }
    for row in 0..ROWS {
        let k = if row < 8 { cv } else { &digest };
        for (w, word) in k.iter().enumerate() {
            limbs(rows, row, K + 2 * w, *word);
        }
        if let Some(dir) = dir {
            put(rows, row, DIR, dir.into());
        }
        let word = match (row, dir) {
            (0, Some(dir)) => dir.into(),
            (0..=7, _) => cv[row],
            (8..=23, _) => block[row - 8],
            _ => digest[row - 24],
        };
        limbs(rows, row, BUS, word);
    }
}
