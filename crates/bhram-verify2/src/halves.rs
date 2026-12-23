//! Section 12: payments of notes with one-time keys, proved in two halves.
//! The spend half (A) says the spent notes exist and what their taps are;
//! the tap half (B) says the taps pay for the made notes. A payment needs
//! both, with the same taps.

use crate::air::{compression, key_words, short_at, Lagrange, Ring, Short};
use crate::field::{g, E, F};
use crate::hashes::{key, key2};
use crate::proof::Dims;
use crate::trace::Log;
use crate::{check, limbs, Reason, Statement, MAX_PROOF_BYTES, STATEMENT_BYTES, VALUE_LIMIT};

pub const SPEND_CONSTRAINTS: usize = 787;
pub const TAP_CONSTRAINTS: usize = 653;
const SPEND_WIDTH: usize = 334;
const TAP_WIDTH: usize = 314;
const SPEND_ROWS: usize = 2048;
const TAP_ROWS: usize = 128;

const SPEND: Dims = Dims {
    start: "pool-spend-half-v2",
    max_bytes: MAX_PROOF_BYTES,
    n: 11,
    cols: SPEND_WIDTH,
    log_blowup: 5,
    folds: &[3, 3, 3],
    final_len: 8,
    queries: 36,
    query_work: 20,
    batch_work: 14,
    fold_work: 8,
    seeds: [SPEND_STARK, SPEND_PCS, SPEND_FRI],
};

const TAP: Dims = Dims {
    start: "pool-tap-half-v2",
    max_bytes: 153_600,
    n: 7,
    cols: TAP_WIDTH,
    log_blowup: 5,
    folds: &[3, 3],
    final_len: 4,
    queries: 40,
    query_work: 12,
    batch_work: 14,
    fold_work: 8,
    seeds: [TAP_STARK, TAP_PCS, TAP_FRI],
};

/// The statement of section 12.1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HalvesStatement {
    pub root: [u8; 32],
    /// Only bound through the context; no check of a half reads it.
    pub tree: u32,
    pub numbers: [[u8; 32]; 2],
    pub taps: [[u8; 32]; 2],
    pub commitments: [[u8; 32]; 2],
    pub value_in: u64,
    pub value_out: u64,
    pub context: [u8; 32],
}
/// The 212 bytes of section 1a, kind 2, then the two taps.
pub const HALVES_STATEMENT_BYTES: usize = STATEMENT_BYTES + 64;
impl HalvesStatement {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Statement {
            root: self.root,
            tree: self.tree,
            nullifiers: self.numbers,
            commitments: self.commitments,
            value_in: self.value_in,
            value_out: self.value_out,
            context: self.context,
        }
        .to_bytes();
        for d in &self.taps {
            o.extend_from_slice(d);
        }
        o
    }
    /// `None` unless it is exactly 276 bytes.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let (s, taps) = b.split_at_checked(STATEMENT_BYTES)?;
        let s = Statement::from_bytes(s)?;
        let (a, b) = taps.split_first_chunk::<32>()?;
        Some(HalvesStatement {
            root: s.root,
            tree: s.tree,
            numbers: s.nullifiers,
            taps: [*a, b.try_into().ok()?],
            commitments: s.commitments,
            value_in: s.value_in,
            value_out: s.value_out,
            context: s.context,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    Spend,
    Tap,
}

/// Both halves of one payment. They are tied together by the taps, which
/// are taken from the one statement for both. The spend half is checked
/// first; the answer names the half that failed.
pub fn verify_halves(st: &HalvesStatement, spend: &[u8], tap: &[u8]) -> Result<(), (Half, Reason)> {
    verify_spend(&st.root, &st.numbers, &st.taps, spend).map_err(|r| (Half::Spend, r))?;
    verify_tap(st, tap).map_err(|r| (Half::Tap, r))
}

/// The spend half alone. It says nothing about any payment.
pub fn verify_spend(
    root: &[u8; 32],
    numbers: &[[u8; 32]; 2],
    taps: &[[u8; 32]; 2],
    proof: &[u8],
) -> Result<(), Reason> {
    spend_logged(root, numbers, taps, proof, &mut Log::off())
}
pub(crate) fn spend_logged(
    root: &[u8; 32],
    numbers: &[[u8; 32]; 2],
    taps: &[[u8; 32]; 2],
    proof: &[u8],
    log: &mut Log,
) -> Result<(), Reason> {
    if proof.len() > SPEND.max_bytes {
        return Err(Reason::Size);
    }
    let mut pubv = Vec::with_capacity(80);
    for d in [root].into_iter().chain(numbers).chain(taps) {
        limbs(d, &mut pubv);
    }
    let pubv: [F; 80] = pubv.try_into().map_err(|_| Reason::Shape)?;
    check(&SPEND, &pubv, proof, log, &|p, zeta| {
        let cur = p.trace_zeta.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let next = p.trace_next.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let (short, sel) = spend_sel(zeta).ok_or(Reason::BadChallenge)?;
        Ok(spend_constraints(cur, next, &pubv, &short, &sel))
    })
}

/// The tap half alone. It says nothing about where the taps come from.
pub fn verify_tap(st: &HalvesStatement, proof: &[u8]) -> Result<(), Reason> {
    tap_logged(st, proof, &mut Log::off())
}
pub(crate) fn tap_logged(st: &HalvesStatement, proof: &[u8], log: &mut Log) -> Result<(), Reason> {
    let HalvesStatement { taps, commitments, value_in, value_out, context, .. } = st;
    let (value_in, value_out) = (*value_in, *value_out);
    // Section 12.2: the values come first, before the size.
    if value_in >= VALUE_LIMIT || value_out >= VALUE_LIMIT {
        return Err(Reason::ValueRange);
    }
    if proof.len() > TAP.max_bytes {
        return Err(Reason::Size);
    }
    let mut pubv = Vec::with_capacity(84);
    for d in taps.iter().chain(commitments) {
        limbs(d, &mut pubv);
    }
    for v in [value_in, value_out] {
        pubv.push(F::new(v % (1 << 25)));
        pubv.push(F::new(v >> 25));
    }
    limbs(context, &mut pubv);
    let pubv: [F; 84] = pubv.try_into().map_err(|_| Reason::Shape)?;
    check(&TAP, &pubv, proof, log, &|p, zeta| {
        let cur = p.trace_zeta.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let next = p.trace_next.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let (short, sel) = tap_sel(zeta).ok_or(Reason::BadChallenge)?;
        Ok(tap_constraints(cur, next, &pubv, &short, &sel))
    })
}

// ---- Selectors (12.2) ----

const fn row(s: usize, r: usize) -> usize {
    32 * s + r
}

/// First slots of the two inputs of A.
const INPUTS: [usize; 2] = [0, 31];

fn short_sel(zeta: E, rows: usize) -> Option<Short<E>> {
    let [r0, r1, r2, h0, h1, h2, h3, keep_m, fin, _in_slot] = short_at(zeta, rows)?;
    Some(Short { r0, r1, r2, h: [h0, h1, h2, h3], keep_m, fin })
}

/// Sum of the Lagrange polynomials of these rows: the selector that is 1
/// there and 0 elsewhere.
fn ones(basis: &Lagrange, rows: impl IntoIterator<Item = usize>) -> Option<E> {
    let mut acc = E::ZERO;
    for r in rows {
        acc = acc.add(basis.at(r)?);
    }
    Some(acc)
}

struct SpendSel<T> {
    k_tap: T,
    k_tag: T,
    k_note: T,
    k_node: T,
    tap_r1: T,
    tag_r1: T,
    note_r1: T,
    t0: T,
    t1: T,
    c0: T,
    c1: T,
    tag_end: T,
    climb: T,
    tree_end: T,
    keep_b: T,
    keep_in: T,
}

fn spend_sel(zeta: E) -> Option<(Short<E>, SpendSel<E>)> {
    let basis = Lagrange::new(zeta, SPEND_ROWS, g(11));
    // The same place in both inputs: slot I + s, row r.
    let both = |s: usize, r: usize| ones(&basis, INPUTS.map(|i| row(i + s, r)));
    let note_r1 = both(2, 1)?;
    let sel = SpendSel {
        k_tap: both(0, 2)?,
        k_tag: both(1, 2)?,
        k_note: both(2, 2)?,
        k_node: ones(&basis, INPUTS.into_iter().flat_map(|i| (0..28).map(move |l| row(i + 3 + l, 2))))?,
        tap_r1: both(0, 1)?,
        tag_r1: both(1, 1)?,
        note_r1,
        t0: basis.at(row(1, 1))?,
        t1: basis.at(row(32, 1))?,
        c0: basis.at(row(0, 31))?,
        c1: basis.at(row(31, 31))?,
        tag_end: both(1, 31)?,
        // (I + 2, 31), then (I + 3 + l, 31) for l = 0..26.
        climb: ones(&basis, INPUTS.into_iter().flat_map(|i| (2..30).map(move |s| row(i + s, 31))))?,
        tree_end: both(30, 31)?,
        keep_b: E::ONE.sub(basis.at(2047)?),
        keep_in: E::ONE.sub(ones(&basis, [991, 2047])?),
    };
    Some((short_sel(zeta, SPEND_ROWS)?, sel))
}

struct TapSel<T> {
    k_tap: T,
    k_note: T,
    end: [T; 4],
    sign: T,
    first: T,
    last: T,
}

fn tap_sel(zeta: E) -> Option<(Short<E>, TapSel<E>)> {
    let basis = Lagrange::new(zeta, TAP_ROWS, g(7));
    let sel = TapSel {
        k_tap: ones(&basis, [row(0, 2), row(1, 2)])?,
        k_note: ones(&basis, [row(2, 2), row(3, 2)])?,
        end: [
            basis.at(row(0, 31))?,
            basis.at(row(1, 31))?,
            basis.at(row(2, 31))?,
            basis.at(row(3, 31))?,
        ],
        sign: ones(&basis, [row(0, 1), row(1, 1)])?.sub(ones(&basis, [row(2, 1), row(3, 1)])?),
        first: basis.at(0)?,
        last: basis.at(TAP_ROWS - 1)?,
    };
    Some((short_sel(zeta, TAP_ROWS)?, sel))
}

// ---- Constraints (12.2) ----

/// Columns of section 4.1 used by name here.
const DIG: usize = 256;
const CARRY: usize = 272;
const MSG: usize = 280;

fn spend_constraints<T: Ring>(
    cur: &[T; SPEND_WIDTH],
    next: &[T; SPEND_WIDTH],
    pubv: &[F; 80],
    short: &Short<T>,
    s: &SpendSel<T>,
) -> Vec<T> {
    const B: usize = 312;
    const DIR: usize = 328;
    const REAL: usize = 329;
    const VAL: usize = 330;
    let one = T::c(F::ONE);
    let p = |i: usize| T::c(pubv[i]);
    let mut out = Vec::with_capacity(SPEND_CONSTRAINTS);

    // 1. Section 4.4 A to E.
    let keys = [
        (s.k_tap, key_words(&key2("tap"))),
        (s.k_tag, key_words(&key2("tag"))),
        (s.k_note, key_words(&key("note"))),
        (s.k_node, key_words(&key("node"))),
    ];
    compression(cur, next, short, &[DIR, REAL], &keys, None, &mut out);

    // 2. b, the numbers, the taps, the tag and the path.
    let dir = next[DIR];
    for x in 0..16 {
        let dig = cur[DIG + x];
        let left = next[MSG + x].sub(dig);
        let right = next[MSG + 16 + x].sub(dig);
        out.push(s.keep_b.mul(next[B + x].sub(cur[B + x])));
        out.push(s.tap_r1.mul(cur[MSG + x].sub(cur[B + x])));
        out.push(s.tag_r1.mul(cur[MSG + 16 + x].sub(cur[B + x])));
        out.push(s.t0.mul(cur[MSG + x].sub(p(16 + x))));
        out.push(s.t1.mul(cur[MSG + x].sub(p(32 + x))));
        out.push(s.c0.mul(dig.sub(p(48 + x))));
        out.push(s.c1.mul(dig.sub(p(64 + x))));
        out.push(s.tag_end.mul(left));
        out.push(s.climb.mul(one.sub(dir).mul(left).add(dir.mul(right))));
        out.push(s.tree_end.mul(cur[REAL].mul(p(x).sub(dig))));
    }

    // 3. The value of the tap is the value of the note.
    let value_rows = s.tap_r1.add(s.note_r1);
    for j in 0..4 {
        out.push(value_rows.mul(cur[MSG + 16 + j].sub(cur[VAL + j])));
        out.push(s.keep_in.mul(next[VAL + j].sub(cur[VAL + j])));
    }

    // 4. Below 2^49.
    for bit in &cur[49..64] {
        out.push(s.note_r1.mul(*bit));
    }

    // 5. A dummy is worth nothing. 6. One flag per input.
    let sum = cur[MSG + 16].add(cur[MSG + 17]).add(cur[MSG + 18]).add(cur[MSG + 19]);
    out.push(s.note_r1.mul(one.sub(cur[REAL]).mul(sum)));
    out.push(s.keep_in.mul(next[REAL].sub(cur[REAL])));
    out
}

fn tap_constraints<T: Ring>(
    cur: &[T; TAP_WIDTH],
    next: &[T; TAP_WIDTH],
    pubv: &[F; 84],
    short: &Short<T>,
    s: &TapSel<T>,
) -> Vec<T> {
    const LO: usize = 312;
    const HI: usize = 313;
    let c = |v: u64| T::c(F::new(v));
    let p = |i: usize| T::c(pubv[i]);
    let mut out = Vec::with_capacity(TAP_CONSTRAINTS);

    // 1. Section 4.4 A to E, without A.2 and C.7.
    let keys = [(s.k_tap, key_words(&key2("tap"))), (s.k_note, key_words(&key("note")))];
    compression(cur, next, short, &[], &keys, None, &mut out);

    // 2. The four digests are the public ones.
    for x in 0..16 {
        for (j, end) in s.end.iter().enumerate() {
            out.push(end.mul(cur[DIG + x].sub(p(16 * j + x))));
        }
    }

    // 3. Values below 2^49.
    for bit in &cur[49..64] {
        out.push(short.r1.mul(*bit));
    }

    // 4. Running sums of the low 25 and the high 24 bits.
    let number = |bits: &[T]| {
        bits.iter()
            .enumerate()
            .fold(c(0), |acc, (i, b)| acc.add(c(1 << i).mul(*b)))
    };
    for (col, v) in [(LO, number(&cur[..25])), (HI, number(&cur[25..49]))] {
        out.push(s.first.mul(cur[col]));
        out.push(c(1).sub(s.last).mul(next[col].sub(cur[col])).sub(s.sign.mul(v)));
    }

    // 5. In = out over the integers, y the carry between the two parts.
    let y = cur[CARRY].add(cur[CARRY + 1]).sub(c(2));
    out.push(s.last.mul(p(64).sub(p(66)).add(cur[LO]).sub(c(1 << 25).mul(y))));
    out.push(s.last.mul(p(65).sub(p(67)).add(cur[HI]).add(y)));
    out
}

// ---- Transcript seeds, as printed in section 12.3 ----

const SPEND_STARK: &str = concat!(
    "0170332d756e692d737461726b0000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000c4a323a755f26b09cdc4f200d70c1888bec8392b92b770d43e7e8a36396648c94",
    "0000006000000008000000000000000c00000008000000000000000b00000008000000000000014e0000000800000000",
    "0000000000000008000000000000001a0000000800000000000000080000000800000000000000010000000800000000",
    "0000000080"
);
const SPEND_PCS: &str = concat!(
    "0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000ae89007c9f862a33c27d97509ab550316f85919b3583974361c49be157efb69cf",
    "000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000",
    "000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000",
    "000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000",
    "0000000100000008000000000000000100000008000000000000000180"
);
const SPEND_FRI: &str = concat!(
    "0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000060571ce9ff06a1ab2d6f98140bc7423a015d43dc4d99b4daf3df769f02b3bb62b",
    "0000003c0000000800000000000000050000000800000000000000030000000800000000000000030000000800000000",
    "0000000300000008000000000000000380"
);
const TAP_STARK: &str = concat!(
    "0170332d756e692d737461726b0000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000c07d7e5b4268ac1ed23ea153a726b1e3567405ba710b70c730c230ce3af51b9dd",
    "0000006000000008000000000000000800000008000000000000000700000008000000000000013a0000000800000000",
    "000000000000000800000000000000130000000800000000000000080000000800000000000000010000000800000000",
    "0000000080"
);
const TAP_PCS: &str = concat!(
    "0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000adc4c0b46e4fcad4b5452cc87e05c261aedc703de6b2d653219f0942352e8f280",
    "000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000",
    "000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000",
    "000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000",
    "0000000100000008000000000000000100000008000000000000000180"
);
const TAP_FRI: &str = concat!(
    "0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "00000000000000000000000000000006f9b84b5deb88b2afd1af777d1ed933e5ac20e60302f2267c74599154226a0893",
    "000000300000000800000000000000050000000800000000000000030000000800000000000000030000000800000000",
    "0000000380"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_constraints_as_the_text_says() {
        let zeta = E([3, 1, 4, 1, 5].map(F::new));
        let (short, sel) = spend_sel(zeta).expect("not in the subgroup");
        let z = [E::ZERO; SPEND_WIDTH];
        assert_eq!(spend_constraints(&z, &z, &[F::ZERO; 80], &short, &sel).len(), SPEND_CONSTRAINTS);
        let (short, sel) = tap_sel(zeta).expect("not in the subgroup");
        let z = [E::ZERO; TAP_WIDTH];
        assert_eq!(tap_constraints(&z, &z, &[F::ZERO; 84], &short, &sel).len(), TAP_CONSTRAINTS);
    }
}
