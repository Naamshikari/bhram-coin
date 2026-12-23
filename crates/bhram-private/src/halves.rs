//! The proof for notes with one-time keys (docs/SLIPS.md, and
//! docs/PRIVATE-SPEC.md, part 2), in two halves:
//!
//! * [`SpendHalf`], made ahead while the wallet is idle: the two spent
//!   notes exist, and `C_i` hides the owner's secret and the value of
//!   note `i`. It knows nothing of a payment.
//! * [`TapHalf`], made at the moment of paying: the values behind the two
//!   `C_i` are what the new notes and the fee are worth.
//!
//! ```text
//! TAP    C  = H(b, value, s)
//! TAG    T  = H(t, b)
//! NOTE   cm = H(T, value, r)
//! NODE   28 tree levels, up to the root
//! ```
//!
//! `b` is one secret for all notes of an account, and it stands in one
//! set of columns for the whole table: both notes have the same owner.
//!
//! Neither half says who may spend. Whoever has seen a note number can
//! prove a worthless note of that number. A payment is taken only
//! together with a valid count of votes for its signed slip.
//!
//! The second verifier is `bhram_verify2::halves`, written by somebody else
//! from the text alone. No outside review of this circuit has taken place.

use crate::circuit::col::{A, B, CARRY, M};
use crate::circuit::*;
use crate::error::PoolError;
use crate::hash::{self, Digest, Role};
use crate::proof::{self, Circuit, Params, Proof, Reason};
use crate::trace::{OutputWitness, Trace};
use bhram_slip::note::{self, NoteNumber};
use p3_air::{Air, AirBuilder, BaseAir, WindowAccess};
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrix;
use std::borrow::Cow;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Largest halves in bytes.
pub const MAX_SPEND: usize = SpendHalf::PARAMS.max_bytes;
pub const MAX_TAP: usize = TapHalf::PARAMS.max_bytes;

/// What both halves together prove, kind 2 of the common statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement2 {
    pub root: Digest,
    /// In neither half; bound through the context.
    pub tree: u32,
    /// `t` of the two spent notes.
    pub numbers: [Digest; 2],
    pub taps: [Digest; 2],
    pub commitments: [Digest; 2],
    pub value_in: u64,
    /// Fee included.
    pub value_out: u64,
    /// `tagged("pool-context", payment id)`. The payment id covers all
    /// the fields above.
    pub context: Digest,
}

impl From<&bhram_slip::Payment> for Statement2 {
    fn from(p: &bhram_slip::Payment) -> Self {
        Self {
            root: p.root,
            tree: p.tree,
            numbers: p.spent.map(|t| t.0),
            taps: p.taps,
            commitments: p.made,
            value_in: 0,
            value_out: p.fee,
            context: p.context(),
        }
    }
}

impl Statement2 {
    pub fn spend_half(&self) -> SpendPublic {
        SpendPublic {
            root: self.root,
            numbers: self.numbers,
            taps: self.taps,
        }
    }
    /// `None` if a public value is out of range.
    fn tap_half(&self) -> Option<Vec<F>> {
        if self.value_in >> VALUE_BITS != 0 || self.value_out >> VALUE_BITS != 0 {
            return None;
        }
        let mut out: Vec<u32> = self
            .taps
            .iter()
            .chain(&self.commitments)
            .flat_map(limbs)
            .collect();
        out.extend(split_value(self.value_in));
        out.extend(split_value(self.value_out));
        out.extend(limbs(&self.context));
        Some(out.into_iter().map(F::from_u32).collect())
    }
}

/// The public side of the first half.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendPublic {
    pub root: Digest,
    pub numbers: [Digest; 2],
    pub taps: [Digest; 2],
}
impl SpendPublic {
    fn to_field(&self) -> Vec<F> {
        core::iter::once(&self.root)
            .chain(&self.numbers)
            .chain(&self.taps)
            .flat_map(limbs)
            .map(F::from_u32)
            .collect()
    }
}

/// A note being spent.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SpentNote {
    pub number: Digest,
    pub value: u64,
    /// `r` of the note.
    pub blinding: [u8; 24],
    /// `s` of the tap commitment: fresh random bytes for every first half.
    pub tap: [u8; 24],
    pub position: u32,
    /// Sibling at each level, leaves first.
    pub path: [Digest; DEPTH],
    /// A dummy has value zero and is in no tree.
    pub dummy: bool,
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SpendWitness {
    /// `b`, see [`bhram_slip::note::blind`].
    pub blind: Digest,
    pub notes: [SpentNote; 2],
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct TapWitness {
    pub blind: Digest,
    /// Value and `s` of each spent note.
    pub spent: [(u64, [u8; 24]); 2],
    pub outputs: [OutputWitness; 2],
}

impl SpendWitness {
    pub fn commitment(&self, i: usize) -> Digest {
        let n = &self.notes[i];
        let tag = note::tag(&NoteNumber(n.number), &self.blind);
        note::commitment(&tag, n.value, &n.blinding)
    }
    pub fn tap(&self, i: usize) -> Digest {
        note::tap(&self.blind, self.notes[i].value, &self.notes[i].tap)
    }
}

fn select(b: &mut [Vec<F>], sel: usize, row: usize, v: F) {
    b[sel][row] = v;
}
/// The selectors common to all circuits, then `own` empty ones.
fn start(own: usize, rows: usize) -> Vec<Vec<F>> {
    let mut s = selectors();
    s.truncate(SLOT_SELECTORS);
    s.resize(SLOT_SELECTORS + own, F::zero_vec(rows));
    s
}

/// `value` as four 16-bit limbs.
fn value_limbs(v: u64) -> [u32; 4] {
    core::array::from_fn(|i| (v >> (16 * i)) as u32 & 0xffff)
}

/// Constraints on every NOTE and TAP slot, row 1: the value is below
/// 2^VALUE_BITS. Words 8 and 9 stand in lanes 0 and 1 of `B` there.
fn value_in_range<AB: AirBuilder<F = F>>(builder: &mut AB, on: &AB::Expr, cur: &[AB::Var]) {
    for i in VALUE_BITS..64 {
        builder.when(on.clone()).assert_zero(cur[B + i]);
    }
}

pub mod spend {
    //! Layout of the first half.
    pub const BLIND: usize = 312; // [16 limbs], the same on every row
    pub const DIR: usize = 328;
    pub const REAL: usize = 329;
    pub const VALUE: usize = 330; // [4 limbs]
    pub const WIDTH: usize = 334;

    /// TAP, TAG, NOTE, then the levels. The last two slots are idle.
    pub const INPUT_SLOTS: usize = 3 + super::DEPTH;

    pub const ROOT: usize = 0;
    pub const NUMBERS: usize = 16;
    pub const TAPS: usize = 48;
    pub const PUBLIC: usize = 80;
}

#[derive(Clone, Copy)]
#[repr(usize)]
enum S {
    KeyTap = SLOT_SELECTORS,
    KeyTag,
    KeyNote,
    KeyNode,
    TapRow1,
    TagRow1,
    NoteRow1,
    /// Row 1 of TAG, for each input.
    Number0,
    Number1,
    /// Last row of TAP, for each input.
    Tap0,
    Tap1,
    TagEnd,
    /// Last row of NOTE and of every NODE but the top one.
    Climb,
    TreeEnd,
    /// Every row but the last.
    KeepBlind,
    /// Every row but the last of the first input and of the table.
    KeepInput,
    End,
}

pub struct SpendHalf {
    selectors: Vec<Vec<F>>,
    keys: [[u32; 8]; 4],
}

impl Default for SpendHalf {
    fn default() -> Self {
        let mut s = start(S::End as usize - SLOT_SELECTORS, ROWS);
        let mut set = |sel: S, row: usize, v: F| select(&mut s, sel as usize, row, v);
        for r in 0..ROWS - 1 {
            set(S::KeepBlind, r, F::ONE);
            set(S::KeepInput, r, F::ONE);
        }
        set(S::KeepInput, row_of(spend::INPUT_SLOTS) - 1, F::ZERO);
        for (i, (number, tap)) in [(S::Number0, S::Tap0), (S::Number1, S::Tap1)]
            .into_iter()
            .enumerate()
        {
            let first = i * spend::INPUT_SLOTS;
            let row = |slot: usize, r: usize| row_of(first + slot) + r;
            set(S::KeyTap, row(0, 2), F::ONE);
            set(S::TapRow1, row(0, 1), F::ONE);
            set(tap, row(0, 31), F::ONE);
            set(S::KeyTag, row(1, 2), F::ONE);
            set(S::TagRow1, row(1, 1), F::ONE);
            set(number, row(1, 1), F::ONE);
            set(S::TagEnd, row(1, 31), F::ONE);
            set(S::KeyNote, row(2, 2), F::ONE);
            set(S::NoteRow1, row(2, 1), F::ONE);
            set(S::Climb, row(2, 31), F::ONE);
            for level in 0..DEPTH {
                set(S::KeyNode, row(3 + level, 2), F::ONE);
                let end = if level + 1 < DEPTH {
                    S::Climb
                } else {
                    S::TreeEnd
                };
                set(end, row(3 + level, 31), F::ONE);
            }
        }
        let (tag, tap) = note::circuit_keys();
        Self {
            selectors: s,
            keys: [tap, tag, Role::Note.key(), Role::Node.key()].map(words),
        }
    }
}
impl BaseAir<F> for SpendHalf {
    fn width(&self) -> usize {
        spend::WIDTH
    }
    fn num_public_values(&self) -> usize {
        spend::PUBLIC
    }
    fn num_periodic_columns(&self) -> usize {
        self.selectors.len()
    }
    fn periodic_columns(&self) -> Cow<'_, [Vec<F>]> {
        Cow::Borrowed(&self.selectors)
    }
}
impl Circuit for SpendHalf {
    const PARAMS: Params = Params {
        tag: "pool-spend-half-v2",
        width: spend::WIDTH,
        ..proof::WHOLE
    };
}

impl<AB: AirBuilder<F = F>> Air<AB> for SpendHalf {
    // Indices below are all compile-time layout constants.
    fn eval(&self, builder: &mut AB) {
        use spend::*;
        let main = builder.main();
        let (cur, next) = (main.current_slice(), main.next_slice());
        let all: Vec<AB::Expr> = builder
            .periodic_values()
            .iter()
            .map(|v| (*v).into())
            .collect();
        let pubs: Vec<AB::Expr> = builder
            .public_values()
            .iter()
            .map(|v| (*v).into())
            .collect();
        let sel = |s: S| all[s as usize].clone();
        let [tap, tag, note, node] = &self.keys;
        compression(
            builder,
            &|s: Sel| all[s as usize].clone(),
            &[DIR, REAL],
            &[
                (sel(S::KeyTap), tap),
                (sel(S::KeyTag), tag),
                (sel(S::KeyNote), note),
                (sel(S::KeyNode), node),
            ],
            None,
        );

        let digest = |l: usize| cur[A + l];
        // On row 1 the message stands in its own order.
        let word = |l: usize| cur[M + l];
        let then = |l: usize| next[M + l];
        for l in 0..16 {
            // One secret for both notes, in tag and tap commitment.
            builder
                .when(sel(S::KeepBlind))
                .assert_eq(next[BLIND + l], cur[BLIND + l]);
            builder
                .when(sel(S::TapRow1))
                .assert_eq(word(l), cur[BLIND + l]);
            builder
                .when(sel(S::TagRow1))
                .assert_eq(word(16 + l), cur[BLIND + l]);
            // The numbers are the public ones, and so are the taps.
            for (s, base) in [(S::Number0, NUMBERS), (S::Number1, NUMBERS + 16)] {
                builder
                    .when(sel(s))
                    .assert_eq(word(l), pubs[base + l].clone());
            }
            for (s, base) in [(S::Tap0, TAPS), (S::Tap1, TAPS + 16)] {
                builder
                    .when(sel(s))
                    .assert_eq(digest(l), pubs[base + l].clone());
            }
            // The note is made out to the tag, and is where the path
            // begins; each level feeds the next.
            builder.when(sel(S::TagEnd)).assert_eq(then(l), digest(l));
            let dir: AB::Expr = next[DIR].into();
            builder.when(sel(S::Climb)).assert_zero(
                (AB::Expr::ONE - dir.clone()) * (then(l) - digest(l))
                    + dir * (then(16 + l) - digest(l)),
            );
            // It ends at the public root, unless this is a dummy.
            builder
                .when(sel(S::TreeEnd))
                .assert_zero(cur[REAL] * (pubs[ROOT + l].clone() - digest(l)));
        }
        // The note and the tap commitment have the same value.
        for l in 0..4 {
            builder
                .when(sel(S::TapRow1) + sel(S::NoteRow1))
                .assert_eq(word(16 + l), cur[VALUE + l]);
            builder
                .when(sel(S::KeepInput))
                .assert_eq(next[VALUE + l], cur[VALUE + l]);
        }
        value_in_range(builder, &sel(S::NoteRow1), cur);
        // A dummy, which skips the root check, is worth nothing. The
        // limbs are below 2^16, so their sum is 0 only if all are.
        let limbs = (0..4).fold(AB::Expr::ZERO, |acc, l| acc + word(16 + l));
        builder
            .when(sel(S::NoteRow1))
            .assert_zero((AB::Expr::ONE - cur[REAL]) * limbs);
        builder
            .when(sel(S::KeepInput))
            .assert_eq(next[REAL], cur[REAL]);
    }
}

pub fn spend_trace(w: &SpendWitness) -> RowMajorMatrix<F> {
    use spend::*;
    let mut t = Trace {
        width: WIDTH,
        values: F::zero_vec(ROWS * WIDTH),
        slot: 0,
    };
    let (tag_key, tap_key) = note::circuit_keys();
    for (i, n) in w.notes.iter().enumerate() {
        t.compress(tap_key, &hash::note_block(&w.blind, n.value, &n.tap));
        let tag = t.compress(tag_key, &hash::join(&n.number, &w.blind));
        let mut node = t.compress(
            Role::Note.key(),
            &hash::note_block(&tag, n.value, &n.blinding),
        );
        for (level, sibling) in n.path.iter().enumerate() {
            let bit = (n.position >> level) & 1;
            let block = if bit == 0 {
                hash::join(&node, sibling)
            } else {
                hash::join(sibling, &node)
            };
            t.put(0, DIR, bit);
            node = t.compress(Role::Node.key(), &block);
        }
        let end = t.slot;
        // The idle slots follow the second note.
        let last = if i == 1 { SLOTS } else { end };
        for slot in i * INPUT_SLOTS..last {
            t.slot = slot;
            t.put_all(REAL, u32::from(!n.dummy));
            for (l, v) in value_limbs(n.value).into_iter().enumerate() {
                t.put_all(VALUE + l, v);
            }
        }
        t.slot = end;
    }
    while t.slot < SLOTS {
        t.compress(Role::Node.key(), &[0; 64]);
    }
    for slot in 0..SLOTS {
        t.slot = slot;
        for (l, v) in limbs(&w.blind).enumerate() {
            t.put_all(BLIND + l, v);
        }
    }
    RowMajorMatrix::new(t.values, WIDTH)
}

pub mod tap {
    //! Layout of the second half: TAP, TAP, NOTE, NOTE.
    pub const SUM_LO: usize = 312;
    pub const SUM_HI: usize = 313;
    pub const WIDTH: usize = 314;
    pub const LOG_ROWS: usize = 7;
    pub const ROWS: usize = 1 << LOG_ROWS;

    pub const DIGESTS: usize = 0; // taps, then new commitments
    pub const VALUE_IN: usize = 64;
    pub const VALUE_OUT: usize = 66;
    /// In no constraint: absorbed into the challenges.
    pub const CONTEXT: usize = 68;
    pub const PUBLIC: usize = 84;
}

#[derive(Clone, Copy)]
#[repr(usize)]
enum T {
    KeyTap = SLOT_SELECTORS,
    KeyNote,
    /// Last row of each of the four slots.
    End0,
    End1,
    End2,
    End3,
    /// Row 1: +1 for a spent note, -1 for a new one.
    Sign,
    First,
    Last,
    End,
}

pub struct TapHalf {
    selectors: Vec<Vec<F>>,
    keys: [[u32; 8]; 2],
}
impl Default for TapHalf {
    fn default() -> Self {
        let mut s = start(T::End as usize - SLOT_SELECTORS, tap::ROWS);
        let mut set = |sel: T, row: usize, v: F| select(&mut s, sel as usize, row, v);
        for (slot, end) in [T::End0, T::End1, T::End2, T::End3].into_iter().enumerate() {
            let (key, sign) = if slot < 2 {
                (T::KeyTap, F::ONE)
            } else {
                (T::KeyNote, F::NEG_ONE)
            };
            set(key, row_of(slot) + 2, F::ONE);
            set(T::Sign, row_of(slot) + 1, sign);
            set(end, row_of(slot) + 31, F::ONE);
        }
        set(T::First, 0, F::ONE);
        set(T::Last, tap::ROWS - 1, F::ONE);
        Self {
            selectors: s,
            keys: [note::circuit_keys().1, Role::Note.key()].map(words),
        }
    }
}
impl BaseAir<F> for TapHalf {
    fn width(&self) -> usize {
        tap::WIDTH
    }
    fn num_public_values(&self) -> usize {
        tap::PUBLIC
    }
    fn num_periodic_columns(&self) -> usize {
        self.selectors.len()
    }
    fn periodic_columns(&self) -> Cow<'_, [Vec<F>]> {
        Cow::Borrowed(&self.selectors)
    }
}
impl Circuit for TapHalf {
    /// A short table: less work before the queries and four queries more
    /// make it twice as fast. By the bound of 2020 it is no weaker than the
    /// first half; by unique decoding alone it is (PRIVATE-SPEC.md, 12.4).
    const PARAMS: Params = Params {
        tag: "pool-tap-half-v2",
        log_rows: tap::LOG_ROWS,
        width: tap::WIDTH,
        queries: 40,
        query_grinding: 12,
        folds: 2,
        log_final: 2,
        max_bytes: 150 * 1024,
    };
}

impl<AB: AirBuilder<F = F>> Air<AB> for TapHalf {
    // Indices below are all compile-time layout constants.
    fn eval(&self, builder: &mut AB) {
        use tap::*;
        let main = builder.main();
        let (cur, next) = (main.current_slice(), main.next_slice());
        let all: Vec<AB::Expr> = builder
            .periodic_values()
            .iter()
            .map(|v| (*v).into())
            .collect();
        let pubs: Vec<AB::Expr> = builder
            .public_values()
            .iter()
            .map(|v| (*v).into())
            .collect();
        let sel = |s: T| all[s as usize].clone();
        compression(
            builder,
            &|s: Sel| all[s as usize].clone(),
            &[],
            &[
                (sel(T::KeyTap), &self.keys[0]),
                (sel(T::KeyNote), &self.keys[1]),
            ],
            None,
        );
        for l in 0..16 {
            for (i, end) in [T::End0, T::End1, T::End2, T::End3].into_iter().enumerate() {
                builder
                    .when(sel(end))
                    .assert_eq(cur[A + l], pubs[DIGESTS + 16 * i + l].clone());
            }
        }

        value_in_range(builder, &all[Sel::Row1 as usize], cur);
        let sum_bits = |range: core::ops::Range<usize>| {
            range
                .rev()
                .fold(AB::Expr::ZERO, |acc, i| acc.double() + cur[B + i])
        };
        let parts = [sum_bits(0..LOW_BITS), sum_bits(LOW_BITS..VALUE_BITS)];
        let not_last = AB::Expr::ONE - sel(T::Last);
        for (col, value) in [SUM_LO, SUM_HI].into_iter().zip(parts) {
            builder.when(sel(T::First)).assert_zero(cur[col]);
            builder.assert_zero(not_last.clone() * (next[col] - cur[col]) - sel(T::Sign) * value);
        }
        // Balance, as in the first circuit: each limb total is under
        // 3 * 2^25 in size, so with a carry of -2..=2 both equations hold
        // over the integers.
        let carry: AB::Expr = cur[CARRY] + cur[CARRY + 1] - AB::Expr::TWO;
        let total = |col: usize, i: usize| -> AB::Expr {
            pubs[VALUE_IN + i].clone() - pubs[VALUE_OUT + i].clone() + cur[col]
        };
        let mut on = builder.when(sel(T::Last));
        on.assert_eq(
            total(SUM_LO, 0),
            carry.clone() * AB::Expr::from(F::from_u32(1 << LOW_BITS)),
        );
        on.assert_zero(total(SUM_HI, 1) + carry);
    }
}

pub fn tap_trace(w: &TapWitness, value_in: u64, value_out: u64) -> RowMajorMatrix<F> {
    use tap::*;
    let mut t = Trace {
        width: WIDTH,
        values: F::zero_vec(ROWS * WIDTH),
        slot: 0,
    };
    let tap_key = note::circuit_keys().1;
    let blocks = [
        (tap_key, &w.blind, w.spent[0].0, &w.spent[0].1, 1i64),
        (tap_key, &w.blind, w.spent[1].0, &w.spent[1].1, 1),
        output(&w.outputs[0]),
        output(&w.outputs[1]),
    ];
    fn output(o: &OutputWitness) -> (&'static Digest, &Digest, u64, &[u8; 24], i64) {
        (Role::Note.key(), &o.owner, o.value, &o.blinding, -1)
    }
    let mut sums = [0i64; 2];
    let mut rows = Vec::with_capacity(ROWS);
    for (key, left, value, r, sign) in blocks {
        t.compress(key, &hash::note_block(left, value, r));
        for row in 0..ROWS_PER_SLOT {
            rows.push(sums);
            if row == 1 {
                for (s, part) in sums.iter_mut().zip(split_value(value)) {
                    *s += sign * i64::from(part);
                }
            }
        }
    }
    for (row, s) in t.values.chunks_mut(WIDTH).zip(&rows) {
        row[SUM_LO] = F::from_i64(s[0]);
        row[SUM_HI] = F::from_i64(s[1]);
    }
    let low = sums[0] + i64::from(split_value(value_in)[0]) - i64::from(split_value(value_out)[0]);
    let carry = ((low >> LOW_BITS).clamp(-2, 2) + 2) as u32;
    t.slot = ROWS / ROWS_PER_SLOT - 1;
    t.put(31, CARRY, carry.min(2));
    t.put(31, CARRY + 1, carry - carry.min(2));
    RowMajorMatrix::new(t.values, WIDTH)
}

/// The first half, ahead of any payment. `entropy`: 32 fresh bytes from
/// the operating system.
pub fn prove_spend(
    public: &SpendPublic,
    w: &SpendWitness,
    entropy: &[u8; 32],
) -> Result<Proof, PoolError> {
    let trace = spend_trace(w);
    let seed = proof::mask_seed(entropy, &trace.values, b"spend half");
    let p = proof::prove_circuit::<SpendHalf>(&public.to_field(), trace, *seed)?;
    // A wrong witness is reported here, not as a refused payment.
    crate::second::verify_spend(public, &p)?;
    Ok(p)
}

/// The second half, at the tap.
pub fn prove_tap(s: &Statement2, w: &TapWitness, entropy: &[u8; 32]) -> Result<Proof, PoolError> {
    let public = s.tap_half().ok_or(PoolError::ValueRange)?;
    let trace = tap_trace(w, s.value_in, s.value_out);
    let seed = proof::mask_seed(entropy, &trace.values, &s.context);
    let p = proof::prove_circuit::<TapHalf>(&public, trace, *seed)?;
    crate::second::verify_tap(s, &p)?;
    Ok(p)
}

pub fn explain_spend(public: &SpendPublic, p: &Proof) -> Result<(), Reason> {
    proof::explain_circuit::<SpendHalf>(&public.to_field(), p)
}
pub fn explain_tap(s: &Statement2, p: &Proof) -> Result<(), Reason> {
    let public = s.tap_half().ok_or(Reason::ValueRange)?;
    proof::explain_circuit::<TapHalf>(&public, p)
}

/// Both halves for one statement: the taps are in it once, so the halves
/// cannot be about different ones. The spend half first (section 12.1).
/// This verifier's answer alone; a payment needs
/// [`crate::second::verify_halves`].
pub fn explain(s: &Statement2, spend: &Proof, tap: &Proof) -> Result<(), Reason> {
    explain_spend(&s.spend_half(), spend)?;
    explain_tap(s, tap)
}

/// For the tests, which check constraints without a proof.
#[doc(hidden)]
pub fn public_values(s: &Statement2) -> Option<(Vec<F>, Vec<F>)> {
    Some((s.spend_half().to_field(), s.tap_half()?))
}
