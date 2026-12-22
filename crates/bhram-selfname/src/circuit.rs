//! The arming statement as an algebraic trace.
//!
//! The BLAKE3 compression layout (32 rows per compression, half a round
//! per row, bits of `b` and `d`, 16-bit limbs of `a`, `c` and the
//! message) is copied from bhram-private's `circuit.rs` (branch
//! `private`), which documents and tests it cell by cell. What is new
//! here is the wiring between compressions.
//!
//! Slots, for `k` pairs and a bond tree of depth `d`:
//!
//! ```text
//! for i < k:  LEAF(i,0)  L = H_leaf(x0 || i || 0)
//!             LEAF(i,1)  L = H_leaf(x1 || i || 1),  x1 = x0 + s limb-wise mod 2^16
//!             CHAIN(i)   h_{i+1} = H_{key = h_i}(L(i,0) || L(i,1)),  h_k = R
//! BOND        B = H_bond(s || 0)
//! NODE x d    path from B to the public bond root
//! TAG         T = H_tag(s || epoch || j || 0),  j < 2^JBITS
//! padding     unconstrained compressions
//! ```
//!
//! `s` sits in 16 columns that never change; it is range-checked as the
//! message of BOND. No outside review of this circuit has taken place.

use crate::hash::{role_keys, Digest};
use p3_air::{Air, AirBuilder, BaseAir, WindowAccess};
use p3_baby_bear::BabyBear;
use p3_field::PrimeCharacteristicRing;
use std::borrow::Cow;

pub type F = BabyBear;

pub const ROWS_PER_SLOT: usize = 32;

pub const IV: [u32; 4] = [0x6A09_E667, 0xBB67_AE85, 0x3C6E_F372, 0xA54F_F53A];
/// Counter low, counter high, block length, flags
/// (CHUNK_START | CHUNK_END | ROOT | KEYED_HASH).
pub const TAIL: [u32; 4] = [0, 0, 64, 1 | 2 | 8 | 16];
pub const PERM: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
pub const TAKES: [[usize; 4]; 4] = [[0, 2, 4, 6], [1, 3, 5, 7], [8, 10, 12, 14], [9, 11, 13, 15]];
pub const ROT: [(usize, usize); 2] = [(16, 12), (8, 7)];

pub mod col {
    pub const B: usize = 0; // [4 lanes][32 bits]
    pub const D: usize = 128; // [4][32]
    pub const A: usize = 256; // [4][2 limbs]
    pub const C: usize = 264; // [4][2]
    pub const CARRY: usize = 272; // [4][2], 0..=2
    pub const M: usize = 280; // [16 words][2 limbs]
    pub const NK: usize = 312; // chain value, the key of CHAIN, [16 limbs]
    pub const DIR: usize = 328; // path bit, on row 0 of a NODE slot
    pub const S: usize = 329; // the bond secret, [16 limbs]
    pub const HOLD: usize = 345; // L(i,0) kept across LEAF(i,1)
    pub const XC: usize = 361; // carries of x0 + s, on row 0 of LEAF(i,1)
    pub const WIDTH: usize = 377;
}
use col::*;

pub mod public {
    pub const R: usize = 0;
    pub const BOND_ROOT: usize = 16;
    pub const TAG: usize = 32;
    pub const EPOCH: usize = 48;
    /// Absorbed into the challenges only.
    pub const CONTEXT: usize = 50;
    pub const LEN: usize = 66;
}

/// Size of a statement. Production is [`Shape::V1`]; the others are for
/// measurement only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub pairs: usize,
    pub depth: usize,
    pub slot_bits: usize,
    /// FRI rate is `2^-log_blowup`; memory doubles with each step.
    pub log_blowup: usize,
    pub queries: usize,
}
impl Shape {
    pub const V1: Self = Self {
        pairs: 77,
        depth: 20,
        slot_bits: 1,
        log_blowup: 4,
        queries: 41,
    };
    pub const fn used_slots(&self) -> usize {
        3 * self.pairs + self.depth + 2
    }
    pub const fn slots(&self) -> usize {
        self.used_slots().next_power_of_two()
    }
    pub const fn rows(&self) -> usize {
        self.slots() * ROWS_PER_SLOT
    }
    pub const fn log_rows(&self) -> usize {
        self.rows().trailing_zeros() as usize
    }
    pub const fn leaf_slot(i: usize, b: usize) -> usize {
        3 * i + b
    }
    pub const fn chain_slot(i: usize) -> usize {
        3 * i + 2
    }
    pub const fn bond_slot(&self) -> usize {
        3 * self.pairs
    }
    pub const fn tag_slot(&self) -> usize {
        3 * self.pairs + 1 + self.depth
    }
}

/// Public side of an arming proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub r: Digest,
    pub bond_root: Digest,
    pub tag: Digest,
    pub epoch: u32,
    pub context: Digest,
}
fn limbs(d: &Digest) -> impl Iterator<Item = u32> + '_ {
    d.chunks(2)
        .map(|c| c.iter().rev().fold(0u32, |acc, b| acc << 8 | u32::from(*b)))
}
impl Statement {
    pub fn to_field(&self) -> Vec<F> {
        let mut out: Vec<u32> = limbs(&self.r).collect();
        out.extend(limbs(&self.bond_root));
        out.extend(limbs(&self.tag));
        out.extend([self.epoch & 0xffff, self.epoch >> 16]);
        out.extend(limbs(&self.context));
        out.into_iter().map(F::from_u32).collect()
    }
}

#[derive(Clone, Copy)]
#[repr(usize)]
enum Sel {
    Row0,
    Row1,
    Row2,
    Half0,
    Half1,
    Half2,
    Half3,
    KeepMessage,
    Finish,
    InSlot,
    // whole trace from here
    KeyLeaf,
    KeyChain,
    KeyBond,
    KeyNode,
    KeyTag,
    LeafRow1,
    LeafI,
    LeafB,
    Leaf0End,
    Leaf1End,
    KeepHold,
    ChainEnd,
    LastChain,
    KeepNk,
    KeepS,
    First,
    BondRow1,
    BondEnd,
    NodeEnd,
    TreeEnd,
    TagRow1,
    TagEnd,
    Count,
}
const SLOT_SELECTORS: usize = Sel::KeyLeaf as usize;

pub const fn row_of(s: usize) -> usize {
    s * ROWS_PER_SLOT
}

fn selectors(shape: Shape) -> Vec<Vec<F>> {
    let rows = shape.rows();
    let mut s: Vec<Vec<F>> = (0..Sel::Count as usize)
        .map(|i| {
            F::zero_vec(if i < SLOT_SELECTORS {
                ROWS_PER_SLOT
            } else {
                rows
            })
        })
        .collect();
    let mut set = |sel: Sel, row: usize, v: F| {
        if let Some(c) = s.get_mut(sel as usize).and_then(|c| c.get_mut(row)) {
            *c = v;
        }
    };
    let one = F::ONE;
    set(Sel::Row0, 0, one);
    set(Sel::Row1, 1, one);
    set(Sel::Row2, 2, one);
    set(Sel::Finish, 30, one);
    for r in 0..31 {
        set(Sel::InSlot, r, one);
        let half = (2..30).contains(&r).then(|| (r - 2) % 4);
        match half {
            Some(0) => set(Sel::Half0, r, one),
            Some(1) => set(Sel::Half1, r, one),
            Some(2) => set(Sel::Half2, r, one),
            Some(_) => set(Sel::Half3, r, one),
            None => {}
        }
        if half != Some(3) {
            set(Sel::KeepMessage, r, one);
        }
    }
    for r in 0..rows - 1 {
        set(Sel::KeepNk, r, one);
        set(Sel::KeepS, r, one);
    }
    set(Sel::First, 0, one);
    for i in 0..shape.pairs {
        for b in 0..2 {
            let slot = Shape::leaf_slot(i, b);
            set(Sel::KeyLeaf, row_of(slot) + 2, one);
            set(Sel::LeafRow1, row_of(slot) + 1, one);
            set(Sel::LeafI, row_of(slot) + 1, F::from_u32(i as u32));
            set(Sel::LeafB, row_of(slot) + 1, F::from_u32(b as u32));
        }
        set(Sel::Leaf0End, row_of(Shape::leaf_slot(i, 0)) + 31, one);
        let l1 = row_of(Shape::leaf_slot(i, 1));
        for r in 0..31 {
            set(Sel::KeepHold, l1 + r, one);
        }
        set(Sel::Leaf1End, l1 + 31, one);
        let ch = row_of(Shape::chain_slot(i));
        set(Sel::KeyChain, ch + 2, one);
        set(Sel::ChainEnd, ch + 31, one);
        set(Sel::KeepNk, ch + 31, F::ZERO);
        if i + 1 == shape.pairs {
            set(Sel::LastChain, ch + 31, one);
        }
    }
    let bond = row_of(shape.bond_slot());
    set(Sel::KeyBond, bond + 2, one);
    set(Sel::BondRow1, bond + 1, one);
    set(Sel::BondEnd, bond + 31, one);
    for level in 0..shape.depth {
        let r = row_of(shape.bond_slot() + 1 + level);
        set(Sel::KeyNode, r + 2, one);
        if level + 1 < shape.depth {
            set(Sel::NodeEnd, r + 31, one);
        } else {
            set(Sel::TreeEnd, r + 31, one);
        }
    }
    let tag = row_of(shape.tag_slot());
    set(Sel::KeyTag, tag + 2, one);
    set(Sel::TagRow1, tag + 1, one);
    set(Sel::TagEnd, tag + 31, one);
    for slot in shape.used_slots()..shape.slots() {
        set(Sel::KeyLeaf, row_of(slot) + 2, one);
    }
    s
}

/// `AFTER[w]`: where message word `w` sits after the seven permutations.
pub const AFTER: [usize; 16] = {
    let mut at = [0usize; 16];
    let mut i = 0;
    while i < 16 {
        at[i] = i;
        i += 1;
    }
    let mut round = 0;
    while round < 7 {
        let mut next = [0usize; 16];
        i = 0;
        while i < 16 {
            next[i] = at[PERM[i]];
            i += 1;
        }
        at = next;
        round += 1;
    }
    let mut out = [0usize; 16];
    i = 0;
    while i < 16 {
        out[at[i]] = i;
        i += 1;
    }
    out
};

pub fn words(bytes: &Digest) -> [u32; 8] {
    let mut out = [0u32; 8];
    for (w, c) in out.iter_mut().zip(bytes.chunks(4)) {
        *w = c.iter().rev().fold(0, |acc, b| acc << 8 | u32::from(*b));
    }
    out
}
fn limb(word: u32, half: usize) -> u32 {
    (word >> (16 * half)) & 0xffff
}

pub struct ArmAir {
    pub shape: Shape,
    selectors: Vec<Vec<F>>,
    leaf_key: [u32; 8],
    chain_key: [u32; 8],
    bond_key: [u32; 8],
    node_key: [u32; 8],
    tag_key: [u32; 8],
}
impl ArmAir {
    pub fn new(shape: Shape) -> Self {
        let k = role_keys();
        Self {
            shape,
            selectors: selectors(shape),
            leaf_key: words(&k.leaf),
            chain_key: words(&k.chain),
            bond_key: words(&k.bond),
            node_key: words(&k.node),
            tag_key: words(&k.tag),
        }
    }
}

impl BaseAir<F> for ArmAir {
    fn width(&self) -> usize {
        WIDTH
    }
    fn num_public_values(&self) -> usize {
        public::LEN
    }
    fn num_periodic_columns(&self) -> usize {
        self.selectors.len()
    }
    fn periodic_columns(&self) -> Cow<'_, [Vec<F>]> {
        Cow::Borrowed(&self.selectors)
    }
}

impl<AB: AirBuilder<F = F>> Air<AB> for ArmAir {
    // Indices are compile-time layout constants.
    fn eval(&self, builder: &mut AB) {
        let main = builder.main();
        let (cur, next) = (main.current_slice(), main.next_slice());
        let sel: Vec<AB::Expr> = builder
            .periodic_values()
            .iter()
            .map(|v| (*v).into())
            .collect();
        let sel = |s: Sel| sel[s as usize].clone();
        let pubs: Vec<AB::Expr> = builder
            .public_values()
            .iter()
            .map(|v| (*v).into())
            .collect();
        let c32 = |v: u32| AB::Expr::from(F::from_u32(v));
        let two16 = c32(1 << 16);
        let two32 = AB::Expr::from(F::from_u64(1 << 32));

        fn pack<E: PrimeCharacteristicRing>(half: usize, bit: impl Fn(usize) -> E) -> E {
            (0..16)
                .rev()
                .fold(E::ZERO, |acc, i| acc.double() + bit(16 * half + i))
        }
        let xor = |x: AB::Var, y: AB::Var| -> AB::Expr { x + y - (x * y).double() };
        let b = |row: &[AB::Var], lane: usize, bit: usize| row[B + 32 * lane + bit];
        let d = |row: &[AB::Var], lane: usize, bit: usize| row[D + 32 * lane + bit];
        let at = |row: &[AB::Var], base: usize, i: usize, half: usize| row[base + 2 * i + half];

        for bit in &cur[B..A] {
            builder.assert_bool(*bit);
        }
        builder.assert_bool(cur[DIR]);
        for i in 0..16 {
            builder.assert_bool(cur[XC + i]);
        }
        for i in 0..8 {
            let k: AB::Expr = cur[CARRY + i].into();
            builder.assert_zero(k.clone() * (k.clone() - AB::Expr::ONE) * (k - AB::Expr::TWO));
        }

        // ---- one BLAKE3 compression per slot (copied layout) ----
        for w in 0..16 {
            let row = if w < 8 { Sel::Row0 } else { Sel::Row1 };
            for half in 0..2 {
                let packed = pack(half, |i| cur[32 * (w % 8) + i].into());
                builder
                    .when(sel(row))
                    .assert_eq(cur[M + 2 * w + half], packed);
            }
        }
        for w in 0..16 {
            for half in 0..2 {
                let n = next[M + 2 * w + half];
                builder
                    .when(sel(Sel::KeepMessage))
                    .assert_eq(n, cur[M + 2 * w + half]);
                builder
                    .when(sel(Sel::Half3))
                    .assert_eq(n, cur[M + 2 * PERM[w] + half]);
            }
        }
        for lane in 0..4 {
            for half in 0..2 {
                let b_limb = pack(half, |i| b(cur, lane, i).into());
                let d_limb = pack(half, |i| d(cur, lane, i).into());
                let key_b = 4 + (lane + 1) % 4;
                for (s, key) in [
                    (Sel::KeyLeaf, &self.leaf_key),
                    (Sel::KeyBond, &self.bond_key),
                    (Sel::KeyNode, &self.node_key),
                    (Sel::KeyTag, &self.tag_key),
                ] {
                    let mut on = builder.when(sel(s));
                    on.assert_eq(at(cur, A, lane, half), c32(limb(key[lane], half)));
                    on.assert_eq(b_limb.clone(), c32(limb(key[key_b], half)));
                }
                let mut on = builder.when(sel(Sel::KeyChain));
                on.assert_eq(at(cur, A, lane, half), cur[NK + 2 * lane + half]);
                on.assert_eq(b_limb, cur[NK + 2 * key_b + half]);

                let mut on = builder.when(sel(Sel::Row2));
                on.assert_eq(at(cur, C, lane, half), c32(limb(IV[(lane + 2) % 4], half)));
                on.assert_eq(d_limb, c32(limb(TAIL[(lane + 3) % 4], half)));
            }
        }
        for (h, s) in [Sel::Half0, Sel::Half1, Sel::Half2, Sel::Half3]
            .into_iter()
            .enumerate()
        {
            let (r1, r2) = ROT[h % 2];
            for lane in 0..4 {
                let (lb, lc, ld) = match h {
                    0 => ((lane + 3) % 4, (lane + 2) % 4, (lane + 1) % 4),
                    2 => ((lane + 1) % 4, (lane + 2) % 4, (lane + 3) % 4),
                    _ => (lane, lane, lane),
                };
                let word = TAKES[h][lane];
                let a_new = |i: usize| xor(d(cur, ld, i), d(next, lane, (i + 32 - r1) % 32));
                let c_new = |i: usize| xor(b(cur, lb, i), b(next, lane, (i + 32 - r2) % 32));
                let mut on = builder.when(sel(s));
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
        for j in 0..4 {
            let (lane_c, lane_b, lane_d) = ((j + 2) % 4, (j + 3) % 4, (j + 1) % 4);
            for half in 0..2 {
                let mut on = builder.when(sel(Sel::Finish));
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

        // ---- wiring (new) ----
        // On row 31: digest limb l, and limb l of the slot's own message.
        let digest = |l: usize| cur[A + l];
        let was = |l: usize| cur[M + 2 * AFTER[l / 2] + l % 2];
        let then = |l: usize| next[M + l];

        for l in 0..16 {
            // s never changes.
            builder
                .when(sel(Sel::KeepS))
                .assert_eq(next[S + l], cur[S + l]);
            // The chain value starts at the chain key and changes only at
            // the end of a CHAIN slot, to that slot's digest.
            builder
                .when(sel(Sel::First))
                .assert_eq(cur[NK + l], c32(limb(self.chain_key[l / 2], l % 2)));
            builder
                .when(sel(Sel::KeepNk))
                .assert_eq(next[NK + l], cur[NK + l]);
            builder
                .when(sel(Sel::ChainEnd))
                .assert_eq(next[NK + l], digest(l));
            builder
                .when(sel(Sel::LastChain))
                .assert_eq(digest(l), pubs[public::R + l].clone());

            // x1 = x0 + s, limb by limb, over the integers with a carry.
            builder
                .when(sel(Sel::Leaf0End))
                .assert_eq(then(l) + two16.clone() * next[XC + l], was(l) + cur[S + l]);
            // L(i,0) is held through LEAF(i,1) ...
            builder
                .when(sel(Sel::Leaf0End))
                .assert_eq(next[HOLD + l], digest(l));
            builder
                .when(sel(Sel::KeepHold))
                .assert_eq(next[HOLD + l], cur[HOLD + l]);
            // ... and both leaves are the message of CHAIN(i).
            builder
                .when(sel(Sel::Leaf1End))
                .assert_eq(then(l), cur[HOLD + l]);
            builder
                .when(sel(Sel::Leaf1End))
                .assert_eq(then(16 + l), digest(l));

            // BOND hashes s; TAG hashes s.
            builder
                .when(sel(Sel::BondRow1))
                .assert_eq(cur[M + l], cur[S + l]);
            builder
                .when(sel(Sel::BondRow1))
                .assert_zero(cur[M + 16 + l]);
            builder
                .when(sel(Sel::TagRow1))
                .assert_eq(cur[M + l], cur[S + l]);

            // The bond tree path.
            let dir: AB::Expr = next[DIR].into();
            let side = |from: AB::Var| -> AB::Expr {
                (AB::Expr::ONE - dir.clone()) * (then(l) - from)
                    + dir.clone() * (then(16 + l) - from)
            };
            builder.when(sel(Sel::BondEnd)).assert_zero(side(digest(l)));
            builder.when(sel(Sel::NodeEnd)).assert_zero(side(digest(l)));
            builder
                .when(sel(Sel::TreeEnd))
                .assert_eq(digest(l), pubs[public::BOND_ROOT + l].clone());
            builder
                .when(sel(Sel::TagEnd))
                .assert_eq(digest(l), pubs[public::TAG + l].clone());
        }
        // Leaf message words 8..16: i, b, zeros.
        builder
            .when(sel(Sel::LeafRow1))
            .assert_eq(cur[M + 16], sel(Sel::LeafI));
        builder
            .when(sel(Sel::LeafRow1))
            .assert_eq(cur[M + 18], sel(Sel::LeafB));
        builder.when(sel(Sel::LeafRow1)).assert_zero(cur[M + 17]);
        for l in 19..32 {
            builder.when(sel(Sel::LeafRow1)).assert_zero(cur[M + l]);
        }
        // Tag message words 8..16: epoch, slot below 2^slot_bits, zeros.
        for half in 0..2 {
            builder
                .when(sel(Sel::TagRow1))
                .assert_eq(cur[M + 16 + half], pubs[public::EPOCH + half].clone());
        }
        for bit in self.shape.slot_bits..32 {
            builder.when(sel(Sel::TagRow1)).assert_zero(b(cur, 1, bit));
        }
        for l in 20..32 {
            builder.when(sel(Sel::TagRow1)).assert_zero(cur[M + l]);
        }
    }
}
