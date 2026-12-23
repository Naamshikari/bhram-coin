//! The statement, as an algebraic trace of 2048 rows.
//!
//! The trace is 64 slots of 32 rows. A slot computes one BLAKE3 keyed
//! compression of 64 bytes (see [`crate::hash`]):
//!
//! ```text
//! row 0        bits of message words 0..8
//! row 1        bits of message words 8..16
//! row 2        starting state: key, IV, counter 0, length 64, flags
//! rows 3..=30  after each of the 28 half-rounds (4 half-G each)
//! row 31       digest, and the bits needed to form it
//! ```
//!
//! Slots of each of the two inputs (31 each), then the two outputs:
//!
//! ```text
//! OWNER  owner = H(spend key, nullifier key)
//! NOTE   cm    = H(owner, value, blinding)
//! NULL   nf    = H_nk(cm, position, tree number)
//! NODE   28 tree levels, up to the root
//! ```
//!
//! What is proven, for public (root, tree, nf[2], cm[2], value in,
//! value out): both nullifiers belong to notes whose spend key the
//! prover knows; each spent note is in the tree or has value zero; every
//! value is below 2^49; and notes spent + value in = notes made + value
//! out, over the integers.
//!
//! No outside review of this circuit has taken place.

use crate::hash::{role_keys, Digest};
use p3_air::{Air, AirBuilder, BaseAir, WindowAccess};
use p3_baby_bear::BabyBear;
use p3_field::PrimeCharacteristicRing;
use std::borrow::Cow;

pub type F = BabyBear;

pub const DEPTH: usize = 28;
pub const ROWS_PER_SLOT: usize = 32;
pub const LOG_ROWS: usize = 11;
pub const ROWS: usize = 1 << LOG_ROWS;
pub const SLOTS: usize = ROWS / ROWS_PER_SLOT;
/// OWNER, NOTE, NULL, then one per level.
pub const INPUT_SLOTS: usize = 3 + DEPTH;
const _: () = assert!(2 * INPUT_SLOTS + 2 == SLOTS);
/// Note values are below 2^VALUE_BITS; the supply cap is.
pub const VALUE_BITS: usize = 49;
const _: () = assert!(bhram_core::params::SUPPLY_CAP_MICRO < 1 << VALUE_BITS);
/// Values are added up in two limbs of 25 and 24 bits.
pub const LOW_BITS: usize = 25;

pub const IV: [u32; 4] = [0x6A09_E667, 0xBB67_AE85, 0x3C6E_F372, 0xA54F_F53A];
/// Counter low, counter high, block length, flags
/// (CHUNK_START | CHUNK_END | ROOT | KEYED_HASH).
pub const TAIL: [u32; 4] = [0, 0, 64, 1 | 2 | 8 | 16];
/// BLAKE3 message permutation: new word i is old word PERM[i].
pub const PERM: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
/// Message word taken by lane l in half-round h of a round.
pub const TAKES: [[usize; 4]; 4] = [[0, 2, 4, 6], [1, 3, 5, 7], [8, 10, 12, 14], [9, 11, 13, 15]];
/// Rotations of the two halves of G: (d, b).
pub const ROT: [(usize, usize); 2] = [(16, 12), (8, 7)];

/// Column layout.
pub mod col {
    pub const B: usize = 0; // [4 lanes][32 bits]
    pub const D: usize = 128; // [4][32]
    pub const A: usize = 256; // [4][2 limbs]
    pub const C: usize = 264; // [4][2]
    pub const CARRY: usize = 272; // [4][2], 0..=2
    pub const M: usize = 280; // [16 words][2 limbs]
    pub const NK: usize = 312; // [16 limbs]
    pub const DIR: usize = 328; // path bit, on row 0 of a NODE slot
    pub const POS: usize = 329; // position bits not yet used up
    pub const SUM_LO: usize = 330;
    pub const SUM_HI: usize = 331;
    pub const REAL: usize = 332; // 1 unless the input is a dummy
    pub const WIDTH: usize = 333;
}
use col::*;

/// Public value layout, in 16-bit limbs except the four value limbs.
pub mod public {
    pub const ROOT: usize = 0;
    pub const NULLIFIERS: usize = 16;
    pub const COMMITMENTS: usize = 48;
    pub const TREE: usize = 80;
    pub const VALUE_IN: usize = 82;
    pub const VALUE_OUT: usize = 84;
    /// Not used by any constraint: absorbed into the proof's challenges,
    /// so a proof is valid only next to these exact bytes.
    pub const CONTEXT: usize = 86;
    pub const LEN: usize = 102;
}

/// Public side of a proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub root: Digest,
    pub tree: u32,
    pub nullifiers: [Digest; 2],
    pub commitments: [Digest; 2],
    /// Public value entering the pool.
    pub value_in: u64,
    /// Public value leaving it, fee included.
    pub value_out: u64,
    /// Hash of the chain and of everything else in the transaction.
    pub context: Digest,
}

pub fn split_value(v: u64) -> [u32; 2] {
    // Both parts fit: callers keep v below 2^VALUE_BITS.
    [
        (v & ((1 << LOW_BITS) - 1)) as u32,
        ((v >> LOW_BITS) & 0xffff_ffff) as u32,
    ]
}

/// The 16-bit limbs of a digest.
pub(crate) fn limbs(d: &Digest) -> impl Iterator<Item = u32> + '_ {
    d.chunks(2)
        .map(|c| c.iter().rev().fold(0, |acc, b| acc << 8 | u32::from(*b)))
}

impl Statement {
    /// `None` if a value is outside the range the circuit reasons about.
    pub fn to_field(&self) -> Option<Vec<F>> {
        if self.value_in >> VALUE_BITS != 0 || self.value_out >> VALUE_BITS != 0 {
            return None;
        }
        let mut out: Vec<u32> = limbs(&self.root).collect();
        for d in self.nullifiers.iter().chain(&self.commitments) {
            out.extend(limbs(d));
        }
        out.extend([self.tree & 0xffff, self.tree >> 16]);
        out.extend(split_value(self.value_in));
        out.extend(split_value(self.value_out));
        out.extend(limbs(&self.context));
        Some(out.into_iter().map(F::from_u32).collect())
    }
}

/// Fixed selector columns. The first ones repeat every slot, the others
/// cover the whole trace. Both sides compute them; none is committed.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Sel {
    Row0,
    Row1,
    Row2,
    Half0,
    Half1,
    Half2,
    Half3,
    /// Message stays the same into the next row.
    KeepMessage,
    /// Row 30.
    Finish,
    /// Every row but the last of a slot.
    InSlot,
    KeyOwner,
    KeyNote,
    KeyNull,
    KeyNode,
    /// Last row of OWNER.
    OwnerEnd,
    /// Last row of an input's NOTE.
    NoteEnd,
    /// Last row of NULL.
    NullEnd,
    /// Last row of every NODE slot but the top one.
    NodeEnd,
    /// Weight of the path bit chosen in the next row.
    PathWeight,
    /// Last row of the top NODE slot.
    TreeEnd,
    /// Row 1 of NULL.
    NullRow1,
    /// Row 1 of an input's NOTE.
    InputRow1,
    /// Row 1 of any NOTE.
    NoteRow1,
    /// +1 on row 1 of an input's NOTE, -1 on that of an output.
    Sign,
    First,
    Last,
    Null0,
    Null1,
    Out0,
    Out1,
    KeepNk,
    KeepReal,
    Count,
}
/// The first ones are the same in every circuit.
pub(crate) const SLOT_SELECTORS: usize = Sel::KeyOwner as usize;

/// First row of the slot `s`.
pub const fn row_of(s: usize) -> usize {
    s * ROWS_PER_SLOT
}
/// Slots of input `i`: OWNER, NOTE, NULL, NODE 0.
pub const fn input_slot(i: usize) -> usize {
    i * INPUT_SLOTS
}
pub const OUTPUT_SLOT: usize = 2 * INPUT_SLOTS;

pub(crate) fn selectors() -> Vec<Vec<F>> {
    let mut s: Vec<Vec<F>> = (0..Sel::Count as usize)
        .map(|i| {
            let rows = if i < SLOT_SELECTORS {
                ROWS_PER_SLOT
            } else {
                ROWS
            };
            F::zero_vec(rows)
        })
        .collect();
    let mut set = |sel: Sel, row: usize, v: F| s[sel as usize][row] = v;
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

    for r in 0..ROWS {
        set(Sel::KeepNk, r, one);
        set(Sel::KeepReal, r, one);
    }
    for i in 0..2 {
        let owner = input_slot(i);
        let (note, null, tree) = (owner + 1, owner + 2, owner + 3);
        set(Sel::KeyOwner, row_of(owner) + 2, one);
        set(Sel::OwnerEnd, row_of(owner) + 31, one);
        set(Sel::KeepNk, row_of(owner) + 31, F::ZERO);

        set(Sel::KeyNote, row_of(note) + 2, one);
        set(Sel::NoteEnd, row_of(note) + 31, one);
        set(Sel::InputRow1, row_of(note) + 1, one);
        set(Sel::NoteRow1, row_of(note) + 1, one);
        set(Sel::Sign, row_of(note) + 1, one);

        set(Sel::KeyNull, row_of(null) + 2, one);
        set(Sel::NullRow1, row_of(null) + 1, one);
        set(Sel::NullEnd, row_of(null) + 31, one);
        set(Sel::PathWeight, row_of(null) + 31, one);
        let which = if i == 0 { Sel::Null0 } else { Sel::Null1 };
        set(which, row_of(null) + 31, one);

        for level in 0..DEPTH {
            set(Sel::KeyNode, row_of(tree + level) + 2, one);
            let end = row_of(tree + level) + 31;
            if level + 1 < DEPTH {
                set(Sel::NodeEnd, end, one);
                set(Sel::PathWeight, end, F::from_u32(1 << (level + 1)));
            } else {
                set(Sel::TreeEnd, end, one);
                set(Sel::KeepReal, end, F::ZERO);
            }
        }

        let out = OUTPUT_SLOT + i;
        set(Sel::KeyNote, row_of(out) + 2, one);
        set(Sel::NoteRow1, row_of(out) + 1, one);
        set(Sel::Sign, row_of(out) + 1, F::NEG_ONE);
        let which = if i == 0 { Sel::Out0 } else { Sel::Out1 };
        set(which, row_of(out) + 31, one);
    }
    set(Sel::First, 0, one);
    set(Sel::Last, ROWS - 1, one);
    set(Sel::KeepNk, ROWS - 1, F::ZERO);
    set(Sel::KeepReal, ROWS - 1, F::ZERO);
    s
}

/// `AFTER[w]`: where message word `w` sits after the seven permutations
/// of a whole compression (rows 30 and 31).
pub const AFTER: [usize; 16] = {
    let mut at = [0usize; 16]; // original word held at index i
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

pub struct PoolAir {
    selectors: Vec<Vec<F>>,
    owner_key: [u32; 8],
    note_key: [u32; 8],
    node_key: [u32; 8],
}

pub fn words(bytes: &Digest) -> [u32; 8] {
    let mut out = [0u32; 8];
    for (w, c) in out.iter_mut().zip(bytes.chunks(4)) {
        *w = c.iter().rev().fold(0, |acc, b| acc << 8 | u32::from(*b));
    }
    out
}

impl Default for PoolAir {
    fn default() -> Self {
        let k = role_keys();
        Self {
            selectors: selectors(),
            owner_key: words(&k.owner),
            note_key: words(&k.note),
            node_key: words(&k.node),
        }
    }
}

impl BaseAir<F> for PoolAir {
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

fn limb(word: u32, half: usize) -> u32 {
    (word >> (16 * half)) & 0xffff
}

impl<AB: AirBuilder<F = F>> Air<AB> for PoolAir {
    // Indices below are all compile-time layout constants.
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

        let two16 = AB::Expr::from(F::from_u32(1 << 16));
        let b = |row: &[AB::Var], lane: usize, bit: usize| row[B + 32 * lane + bit];

        compression(
            builder,
            &sel,
            &[DIR, REAL],
            &[
                (Sel::KeyOwner, &self.owner_key),
                (Sel::KeyNote, &self.note_key),
                (Sel::KeyNode, &self.node_key),
            ]
            .map(|(s, key)| (sel(s), key)),
            Some(sel(Sel::KeyNull)),
        );

        // Links between slots. On row 31, `digest(l)` is limb l of this
        // slot's digest and `was(l)` limb l of its message.
        let digest = |l: usize| cur[A + l];
        let was = |l: usize| cur[M + 2 * AFTER[l / 2] + l % 2];
        let then = |l: usize| next[M + l];
        for l in 0..16 {
            // The note is owned by the keys just shown.
            builder
                .when(sel(Sel::OwnerEnd))
                .assert_eq(then(l), digest(l));
            // The nullifier key is remembered from OWNER to NULL.
            builder
                .when(sel(Sel::OwnerEnd))
                .assert_eq(next[NK + l], was(16 + l));
            builder
                .when(sel(Sel::KeepNk))
                .assert_eq(next[NK + l], cur[NK + l]);
            // The nullifier is of this note.
            builder
                .when(sel(Sel::NoteEnd))
                .assert_eq(then(l), digest(l));
            // The path starts at this note, and each level feeds the
            // next, on the side the path bit says.
            let dir: AB::Expr = next[DIR].into();
            let side = |from: AB::Var| -> AB::Expr {
                (AB::Expr::ONE - dir.clone()) * (then(l) - from)
                    + dir.clone() * (then(16 + l) - from)
            };
            builder.when(sel(Sel::NullEnd)).assert_zero(side(was(l)));
            builder.when(sel(Sel::NodeEnd)).assert_zero(side(digest(l)));
            // It ends at the public root, unless this is a dummy.
            builder
                .when(sel(Sel::TreeEnd))
                .assert_zero(cur[REAL] * (pubs[public::ROOT + l].clone() - digest(l)));
            // Public nullifiers and new commitments.
            for (s, base) in [
                (Sel::Null0, public::NULLIFIERS),
                (Sel::Null1, public::NULLIFIERS + 16),
                (Sel::Out0, public::COMMITMENTS),
                (Sel::Out1, public::COMMITMENTS + 16),
            ] {
                builder
                    .when(sel(s))
                    .assert_eq(digest(l), pubs[base + l].clone());
            }
        }

        // The hashed position is the one the path bits spell. It is
        // below 2^28 (top four bits zero), so the sum of 28 weighted
        // bits has exactly one solution in the field.
        for bit in 28..32 {
            builder.when(sel(Sel::NullRow1)).assert_zero(b(cur, 0, bit));
        }
        builder
            .when(sel(Sel::InSlot))
            .assert_eq(next[POS], cur[POS]);
        let weighted: AB::Expr = sel(Sel::PathWeight) * next[DIR];
        let place = was(16) + two16.clone() * was(17);
        builder.assert_zero(
            sel(Sel::NullEnd) * (-place + next[POS])
                + sel(Sel::NodeEnd) * (next[POS] - cur[POS])
                + weighted,
        );
        builder.when(sel(Sel::TreeEnd)).assert_zero(cur[POS]);
        // The rest of that block is the tree number and zeros.
        for half in 0..2 {
            builder
                .when(sel(Sel::NullRow1))
                .assert_eq(cur[M + 18 + half], pubs[public::TREE + half].clone());
        }
        for l in 20..32 {
            builder.when(sel(Sel::NullRow1)).assert_zero(cur[M + l]);
        }

        // Values: words 8 and 9 of a NOTE, in lanes 0 and 1 of B on row 1.
        let value_bit = |i: usize| -> AB::Expr { b(cur, i / 32, i % 32).into() };
        for i in VALUE_BITS..64 {
            builder.when(sel(Sel::NoteRow1)).assert_zero(value_bit(i));
        }
        let sum_bits = |range: std::ops::Range<usize>| {
            range
                .rev()
                .fold(AB::Expr::ZERO, |acc, i| acc.double() + value_bit(i))
        };
        let parts = [sum_bits(0..LOW_BITS), sum_bits(LOW_BITS..VALUE_BITS)];
        let not_last = AB::Expr::ONE - sel(Sel::Last);
        for (col, value) in [SUM_LO, SUM_HI].into_iter().zip(parts) {
            // A dummy, which skips the root check, is worth nothing.
            builder
                .when(sel(Sel::InputRow1))
                .assert_zero((AB::Expr::ONE - cur[REAL]) * value.clone());
            builder.when(sel(Sel::First)).assert_zero(cur[col]);
            builder.assert_zero(not_last.clone() * (next[col] - cur[col]) - sel(Sel::Sign) * value);
        }
        builder
            .when(sel(Sel::KeepReal))
            .assert_eq(next[REAL], cur[REAL]);

        // Balance. Each limb total is under 3 * 2^25 in size, so with a
        // carry of -2..=2 both equations hold over the integers.
        let carry: AB::Expr = cur[CARRY] + cur[CARRY + 1] - AB::Expr::TWO;
        let total = |col: usize, i: usize| -> AB::Expr {
            pubs[public::VALUE_IN + i].clone() - pubs[public::VALUE_OUT + i].clone() + cur[col]
        };
        let mut on = builder.when(sel(Sel::Last));
        on.assert_eq(
            total(SUM_LO, 0),
            carry.clone() * AB::Expr::from(F::from_u32(1 << LOW_BITS)),
        );
        on.assert_zero(total(SUM_HI, 1) + carry);
    }
}

/// Low or high 16 bits of a 32-bit word given bit by bit.
fn pack<E: PrimeCharacteristicRing>(half: usize, bit: impl Fn(usize) -> E) -> E {
    (0..16)
        .rev()
        .fold(E::ZERO, |acc, i| acc.double() + bit(16 * half + i))
}

/// One compression in every slot, in columns `B..NK`: the part that all
/// circuits of the pool share. `sel` gives the selectors that repeat in
/// every slot, `keys` the slots hashed under a fixed key, `own_key` those
/// keyed with the columns `NK`. `flags` are further columns of bits.
pub(crate) fn compression<AB: AirBuilder<F = F>>(
    builder: &mut AB,
    sel: &impl Fn(Sel) -> AB::Expr,
    flags: &[usize],
    keys: &[(AB::Expr, &[u32; 8])],
    own_key: Option<AB::Expr>,
) {
    let main = builder.main();
    let (cur, next) = (main.current_slice(), main.next_slice());
    let c32 = |v: u32| AB::Expr::from(F::from_u32(v));
    let two16 = c32(1 << 16);
    // 2^32 as a field element.
    let two32 = AB::Expr::from(F::from_u64(1 << 32));
    let xor = |x: AB::Var, y: AB::Var| -> AB::Expr { x + y - (x * y).double() };
    let b = |row: &[AB::Var], lane: usize, bit: usize| row[B + 32 * lane + bit];
    let d = |row: &[AB::Var], lane: usize, bit: usize| row[D + 32 * lane + bit];
    let at = |row: &[AB::Var], base: usize, i: usize, half: usize| row[base + 2 * i + half];

    // Bits are bits on every row, used or not.
    for bit in &cur[B..A] {
        builder.assert_bool(*bit);
    }
    for flag in flags {
        builder.assert_bool(cur[*flag]);
    }
    for i in 0..8 {
        let k: AB::Expr = cur[CARRY + i].into();
        builder.assert_zero(k.clone() * (k.clone() - AB::Expr::ONE) * (k - AB::Expr::TWO));
    }

    // Rows 0 and 1: message words are 32-bit numbers.
    for w in 0..16 {
        let row = if w < 8 { Sel::Row0 } else { Sel::Row1 };
        for half in 0..2 {
            let packed = pack(half, |i| cur[32 * (w % 8) + i].into());
            builder
                .when(sel(row))
                .assert_eq(cur[M + 2 * w + half], packed);
        }
    }
    // The message, permuted after each round.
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

    // Row 2: starting state, stored the way a diagonal half-round
    // leaves it, so the first half-round needs no special case.
    for lane in 0..4 {
        for half in 0..2 {
            let b_limb = pack(half, |i| b(cur, lane, i).into());
            let d_limb = pack(half, |i| d(cur, lane, i).into());
            let key_b = 4 + (lane + 1) % 4;
            for (on_row, key) in keys {
                let mut on = builder.when(on_row.clone());
                on.assert_eq(at(cur, A, lane, half), c32(limb(key[lane], half)));
                on.assert_eq(b_limb.clone(), c32(limb(key[key_b], half)));
            }
            if let Some(on_row) = &own_key {
                let mut on = builder.when(on_row.clone());
                on.assert_eq(at(cur, A, lane, half), cur[NK + 2 * lane + half]);
                on.assert_eq(b_limb, cur[NK + 2 * key_b + half]);
            }

            let mut on = builder.when(sel(Sel::Row2));
            on.assert_eq(at(cur, C, lane, half), c32(limb(IV[(lane + 2) % 4], half)));
            on.assert_eq(d_limb, c32(limb(TAIL[(lane + 3) % 4], half)));
        }
    }

    // The 28 half-rounds. Each computes, for every lane,
    //   a' = a + b + m;  d' = (d ^ a') >>> r1
    //   c' = c + d';     b' = (b ^ c') >>> r2
    for (h, s) in [Sel::Half0, Sel::Half1, Sel::Half2, Sel::Half3]
        .into_iter()
        .enumerate()
    {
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

            let mut on = builder.when(sel(s));
            for half in 0..2 {
                on.assert_eq(at(next, A, lane, half), pack(half, a_new));
                on.assert_eq(at(next, C, lane, half), pack(half, c_new));
                let b_limb: AB::Expr = pack(half, |i| b(cur, lb, i).into());
                let mut sum: AB::Expr = at(cur, A, lane, half) + b_limb + at(cur, M, word, half);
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
}
