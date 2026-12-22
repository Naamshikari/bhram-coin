//! The tables a program is laid out in, their constraints, and how the
//! fixed columns and the values are filled in.

use crate::blake::{self, BlakeAir};
use crate::wires::{Bus, Pin, Program, Values, E, F};
use p3_air::{Air, AirBuilder, BaseAir, WindowAccess};
use p3_field::{BasedVectorSpace, Field, PrimeCharacteristicRing};
use p3_lookup::InteractionBuilder;
use p3_matrix::dense::RowMajorMatrix;
use std::borrow::Cow;

pub type Matrix = RowMajorMatrix<F>;
/// Halves of the eight public words.
pub const PUBLIC_VALUES: usize = 16;
/// Above the 2^5 values of the final polynomial, or the prover refuses.
const MIN_LOG_ROWS: usize = 6;

#[derive(Clone)]
pub enum FoldAir {
    Blake(BlakeAir),
    Gates(Fixed),
    Packs(Fixed),
    Runs(Fixed),
    Splits(Fixed, Vec<Vec<F>>),
    Words(Fixed, Vec<Vec<F>>),
}
/// Fixed columns; absent on the verifier's side, which has their commitment.
pub type Fixed = Option<Matrix>;

mod gate {
    pub const FIXED: usize = 13;
    pub const WIDTH: usize = 20;
}
mod pack {
    pub const FIXED: usize = 10;
    pub const WIDTH: usize = 10;
}
mod run {
    pub const FIXED: usize = 6;
    pub const WIDTH: usize = 12;
}
mod split {
    pub const FIXED: usize = 6;
    pub const WIDTH: usize = 4;
    pub const START: usize = 0;
    pub const STEP: usize = 1;
    pub const HIGH: usize = 2;
    pub const LOW: usize = 3;
    pub const KEEP: usize = 4;
    pub const SELECTORS: usize = 5;
}
mod words {
    pub const FIXED: usize = 4;
    pub const WIDTH: usize = 2;
}

fn split_selectors() -> Vec<Vec<F>> {
    let mut s = vec![F::zero_vec(32); split::SELECTORS];
    for r in 0..32 {
        let which = if r % 16 == 15 { split::HIGH + r / 16 } else { split::STEP };
        s[which][r] = F::ONE;
        if r % 16 == 0 {
            s[split::START][r] = F::ONE;
        }
        if r < 31 {
            s[split::KEEP][r] = F::ONE;
        }
    }
    s
}
fn word_selectors(rows: usize) -> Vec<Vec<F>> {
    (0..PUBLIC_VALUES / 2)
        .map(|i| {
            let mut c = F::zero_vec(rows);
            c[i] = F::ONE;
            c
        })
        .collect()
}

impl FoldAir {
    fn fixed(&self) -> &Fixed {
        match self {
            Self::Blake(a) => &a.fixed,
            Self::Gates(f) | Self::Packs(f) | Self::Runs(f) => f,
            Self::Splits(f, _) | Self::Words(f, _) => f,
        }
    }
    /// All tables, in proof order, without fixed columns.
    pub fn verifier_side(log_rows: &[usize; 6]) -> Vec<Self> {
        vec![
            Self::Blake(BlakeAir::new(None)),
            Self::Gates(None),
            Self::Packs(None),
            Self::Runs(None),
            Self::Splits(None, split_selectors()),
            Self::Words(None, word_selectors(1 << log_rows[5])),
        ]
    }
    pub fn name(&self) -> &'static str {
        match self {
            Self::Blake(_) => "blake3",
            Self::Gates(_) => "gates",
            Self::Packs(_) => "packs",
            Self::Runs(_) => "runs",
            Self::Splits(..) => "splits",
            Self::Words(..) => "words",
        }
    }
}

impl BaseAir<F> for FoldAir {
    fn width(&self) -> usize {
        match self {
            Self::Blake(_) => blake::WIDTH,
            Self::Gates(_) => gate::WIDTH,
            Self::Packs(_) => pack::WIDTH,
            Self::Runs(_) => run::WIDTH,
            Self::Splits(..) => split::WIDTH,
            Self::Words(..) => words::WIDTH,
        }
    }
    fn preprocessed_width(&self) -> usize {
        match self {
            Self::Blake(_) => blake::pre::WIDTH,
            Self::Gates(_) => gate::FIXED,
            Self::Packs(_) => pack::FIXED,
            Self::Runs(_) => run::FIXED,
            Self::Splits(..) => split::FIXED,
            Self::Words(..) => words::FIXED,
        }
    }
    fn preprocessed_trace(&self) -> Option<Matrix> {
        self.fixed().clone()
    }
    fn preprocessed_next_row_columns(&self) -> Vec<usize> {
        vec![]
    }
    fn main_next_row_columns(&self) -> Vec<usize> {
        match self {
            Self::Blake(_) | Self::Runs(_) | Self::Splits(..) => (0..BaseAir::<F>::width(self)).collect(),
            _ => vec![],
        }
    }
    fn num_public_values(&self) -> usize {
        match self {
            Self::Words(..) => PUBLIC_VALUES,
            _ => 0,
        }
    }
    fn num_periodic_columns(&self) -> usize {
        self.periodic_columns().len()
    }
    fn periodic_columns(&self) -> Cow<'_, [Vec<F>]> {
        match self {
            Self::Blake(a) => a.periodic_columns(),
            Self::Splits(_, s) | Self::Words(_, s) => Cow::Borrowed(s),
            _ => Cow::Borrowed(&[]),
        }
    }
}

/// Degree-5 extension arithmetic on five expressions, X^5 = 2.
fn product<T: PrimeCharacteristicRing>(a: &[T; 5], b: &[T; 5]) -> [T; 5] {
    let mut low: [T; 5] = core::array::from_fn(|_| T::ZERO);
    let mut high: [T; 5] = core::array::from_fn(|_| T::ZERO);
    for i in 0..5 {
        for j in 0..5 {
            let t = a[i].clone() * b[j].clone();
            if i + j < 5 {
                low[i + j] += t;
            } else {
                high[i + j - 5] += t;
            }
        }
    }
    core::array::from_fn(|i| low[i].clone() + high[i].double())
}

impl<AB: AirBuilder<F = F> + InteractionBuilder> Air<AB> for FoldAir {
    fn eval(&self, builder: &mut AB) {
        if let Self::Blake(a) = self {
            return a.eval(builder);
        }
        let main = builder.main();
        let to = |s: &[AB::Var]| -> Vec<AB::Expr> { s.iter().map(|v| (*v).into()).collect() };
        let (cur, next) = (to(main.current_slice()), to(main.next_slice()));
        let fixed = to(builder.preprocessed().clone().current_slice());
        let sel: Vec<AB::Expr> = builder.periodic_values().iter().map(|v| (*v).into()).collect();
        let f = |i: usize| fixed[i].clone();
        let five = |row: &[AB::Expr], at: usize| -> [AB::Expr; 5] {
            core::array::from_fn(|i| row[at + i].clone())
        };
        let two16 = AB::Expr::from(F::from_u32(1 << 16));
        // What a hashed word stands for, before the fixed factor.
        let joined = |lo: &AB::Expr, hi: &AB::Expr| lo.clone() + hi.clone() * two16.clone();
        let zeros = || core::array::from_fn::<AB::Expr, 5, _>(|_| AB::Expr::ZERO);

        match self {
            Self::Blake(_) => {}
            Self::Gates(_) => {
                let [a, b, c, d] = [0, 5, 10, 15].map(|at| five(&cur, at));
                let ab = product(&a, &b);
                for i in 0..5 {
                    let mut v = f(8) * ab[i].clone() + f(9) * a[i].clone() + f(10) * c[i].clone();
                    if i < 2 {
                        v += f(11 + i);
                    }
                    builder.assert_eq(d[i].clone(), v);
                }
                for (i, v) in [a, b, c, d].into_iter().enumerate() {
                    Bus::Number.push(builder, f(i), v, f(4 + i));
                }
            }
            Self::Packs(_) => {
                let word = |i: usize| [cur[2 * i].clone(), cur[2 * i + 1].clone()];
                for i in 0..5 {
                    let wire = f(0) + AB::Expr::from(F::from_usize(i));
                    Bus::Word.push(builder, wire, word(i), f(1 + i.min(2)));
                }
                let mut v = zeros();
                for (i, v) in v.iter_mut().enumerate() {
                    let [lo, hi] = word(i);
                    *v = f(6 + i.min(2)) * joined(&lo, &hi);
                    if i < 4 {
                        *v += f(9) * cur[i].clone();
                    }
                }
                Bus::Number.push(builder, f(4), v, f(5));
            }
            Self::Runs(_) => {
                let (acc, alpha) = (five(&cur, 2), five(&cur, 7));
                let (start, more) = (f(2), f(3));
                let value = |row: &[AB::Expr]| joined(&row[0], &row[1]) * unmonty();
                let up = product(&acc, &alpha);
                for i in 0..5 {
                    let first = if i == 0 { value(&cur) } else { AB::Expr::ZERO };
                    builder
                        .when(start.clone())
                        .assert_eq(acc[i].clone(), first);
                    let add = if i == 0 { value(&next) } else { AB::Expr::ZERO };
                    builder
                        .when(more.clone())
                        .assert_eq(next[2 + i].clone(), up[i].clone() + add);
                    builder
                        .when(more.clone())
                        .assert_eq(next[7 + i].clone(), alpha[i].clone());
                }
                Bus::Word.push(builder, f(0), [cur[0].clone(), cur[1].clone()], f(1));
                // The first row reads alpha, the last one gives the sum.
                let v: [AB::Expr; 5] = core::array::from_fn(|i| {
                    acc[i].clone() + start.clone() * (alpha[i].clone() - acc[i].clone())
                });
                Bus::Number.push(builder, f(4), v, f(5));
            }
            Self::Splits(..) => {
                let s = |i: usize| sel[i].clone();
                let (bit, acc) = (cur[0].clone(), cur[1].clone());
                builder.assert_bool(bit.clone());
                builder.when(s(split::START)).assert_eq(acc.clone(), bit.clone());
                builder
                    .when(s(split::STEP))
                    .assert_eq(next[1].clone(), acc.double() + next[0].clone());
                builder.when(s(split::HIGH)).assert_eq(acc.clone(), cur[3].clone());
                builder.when(s(split::LOW)).assert_eq(acc, cur[2].clone());
                for i in [2, 3] {
                    builder
                        .when(s(split::KEEP))
                        .assert_eq(next[i].clone(), cur[i].clone());
                }
                Bus::Word.push(builder, f(0), [cur[2].clone(), cur[3].clone()], f(1));
                Bus::Word.push(builder, f(2), [bit.clone(), AB::Expr::ZERO], f(3));
                let mut v = zeros();
                v[0] = bit;
                Bus::Number.push(builder, f(4), v, f(5));
            }
            Self::Words(..) => {
                let public: Vec<AB::Expr> =
                    builder.public_values().iter().map(|v| (*v).into()).collect();
                for half in 0..2 {
                    let v = (0..PUBLIC_VALUES / 2).fold(f(2 + half), |acc, i| {
                        acc + sel[i].clone() * public[2 * i + half].clone()
                    });
                    builder.assert_eq(cur[half].clone(), v);
                }
                let v = [cur[0].clone(), cur[1].clone()];
                Bus::Word.push(builder, f(0), v, f(1));
            }
        }
    }
}

fn unmonty() -> F {
    F::from_u64(1 << 32).inverse()
}

fn log_height(rows: usize) -> usize {
    rows.next_power_of_two().ilog2().max(MIN_LOG_ROWS as u32) as usize
}

/// log2 of each table's height.
pub fn log_heights(p: &Program) -> [usize; 6] {
    [
        p.slots.len() * blake::ROWS,
        p.gates.len(),
        p.packs.len(),
        p.runs.iter().map(|r| r.words.len()).sum(),
        p.splits.len() * 32,
        PUBLIC_VALUES / 2 + p.constants.len(),
    ]
    .map(log_height)
}
/// Rows really used, for reports.
pub fn used_rows(p: &Program) -> [usize; 6] {
    [
        p.slots.len() * blake::ROWS,
        p.gates.len(),
        p.packs.len(),
        p.runs.iter().map(|r| r.words.len()).sum(),
        p.splits.len() * 32,
        PUBLIC_VALUES / 2 + p.constants.len(),
    ]
}

/// Every table with its fixed columns.
pub fn prover_side(p: &Program) -> Vec<FoldAir> {
    let logs = log_heights(p);
    let mut airs = FoldAir::verifier_side(&logs);
    let widths: Vec<usize> = airs.iter().map(BaseAir::<F>::preprocessed_width).collect();
    let mut t: Vec<Matrix> = widths
        .iter()
        .zip(logs)
        .map(|(w, log)| Matrix::new(F::zero_vec(w << log), *w))
        .collect();

    let word = |pin: Pin| match pin {
        Pin::None => (F::ZERO, F::ZERO),
        Pin::Make(w) => (F::from_u32(w), F::from_u32(p.word_reads[w as usize])),
        Pin::Read(w) => (F::from_u32(w), F::NEG_ONE),
    };
    let num = |pin: Pin| match pin {
        Pin::None => (F::ZERO, F::ZERO),
        Pin::Make(n) => (F::from_u32(n), F::from_u32(p.num_reads[n as usize])),
        Pin::Read(n) => (F::from_u32(n), F::NEG_ONE),
    };
    let put = |t: &mut Matrix, row: usize, at: usize, (a, b): (F, F)| {
        let row = t.row_mut(row);
        row[at] = a;
        row[at + 1] = b;
    };

    for (i, s) in p.slots.iter().enumerate() {
        let base = i * blake::ROWS;
        let t = &mut t[0];
        for (r, pin) in s.cv.iter().chain(&s.message).chain(&s.digest).enumerate() {
            put(t, base + r, blake::pre::ADDR, word(*pin));
        }
        if let Some(dir) = s.dir {
            put(t, base, blake::pre::ADDR, word(dir));
            for r in 0..blake::ROWS {
                t.row_mut(base + r)[blake::pre::NODE] = F::ONE;
            }
            t.row_mut(base - 1)[blake::pre::LINK] = F::ONE;
        }
        t.row_mut(base + 2)[blake::pre::TAIL] = F::from_u32(s.tail);
    }
    for (row, g) in p.gates.iter().enumerate() {
        let row = t[1].row_mut(row);
        for (i, pin) in g.pins.iter().enumerate() {
            (row[i], row[4 + i]) = num(*pin);
        }
        row[8..13].copy_from_slice(&[g.m, g.p, g.q, g.k, g.x]);
    }
    for (row, k) in p.packs.iter().enumerate() {
        let row = t[2].row_mut(row);
        row[0] = word(k.words[0]).0;
        for i in 0..3 {
            row[1 + i] = word(k.words[i]).1;
        }
        (row[4], row[5]) = num(k.num);
        row[6..9].copy_from_slice(&k.scale);
        row[9] = F::from_bool(k.halves);
    }
    let mut at = 0;
    for r in &p.runs {
        for (i, w) in r.words.iter().enumerate() {
            put(&mut t[3], at + i, 0, word(*w));
            let row = t[3].row_mut(at + i);
            row[2] = F::from_bool(i == 0);
            row[3] = F::from_bool(i + 1 < r.words.len());
        }
        put(&mut t[3], at, 4, num(r.alpha));
        at += r.words.len();
        put(&mut t[3], at - 1, 4, num(r.out));
    }
    for (i, s) in p.splits.iter().enumerate() {
        put(&mut t[4], 32 * i, 0, word(s.word));
        for r in 0..32 {
            put(&mut t[4], 32 * i + r, 2, word(s.bit_words[31 - r]));
            put(&mut t[4], 32 * i + r, 4, num(s.bit_nums[31 - r]));
        }
    }
    for (i, pin) in p.public.iter().enumerate() {
        put(&mut t[5], i, 0, word(*pin));
    }
    for (i, (pin, v)) in p.constants.iter().enumerate() {
        let row = PUBLIC_VALUES / 2 + i;
        put(&mut t[5], row, 0, word(*pin));
        put(&mut t[5], row, 2, halves(*v));
    }

    for (air, t) in airs.iter_mut().zip(t) {
        match air {
            FoldAir::Blake(a) => a.fixed = Some(t),
            FoldAir::Gates(f) | FoldAir::Packs(f) | FoldAir::Runs(f) => *f = Some(t),
            FoldAir::Splits(f, _) | FoldAir::Words(f, _) => *f = Some(t),
        }
    }
    airs
}

fn halves(v: u32) -> (F, F) {
    (F::from_u32(v & 0xffff), F::from_u32(v >> 16))
}

/// The values of every table.
pub fn traces(p: &Program, v: &Values) -> Vec<Matrix> {
    let logs = log_heights(p);
    let new = |i: usize, w: usize| Matrix::new(F::zero_vec(w << logs[i]), w);
    let mut t = [
        new(0, blake::WIDTH),
        new(1, gate::WIDTH),
        new(2, pack::WIDTH),
        new(3, run::WIDTH),
        new(4, split::WIDTH),
        new(5, words::WIDTH),
    ];
    let word = |pin: Pin| match pin {
        Pin::None => 0,
        Pin::Make(w) | Pin::Read(w) => v.words[w as usize],
    };
    let num = |pin: Pin| match pin {
        Pin::None => E::ZERO,
        Pin::Make(n) | Pin::Read(n) => v.nums[n as usize],
    };
    let five = |row: &mut [F], at: usize, e: E| {
        row[at..at + 5].copy_from_slice(e.as_basis_coefficients_slice());
    };

    let slot = blake::WIDTH * blake::ROWS;
    let mut slots = t[0].values.chunks_exact_mut(slot);
    for ((rows, s), v) in slots.by_ref().zip(&p.slots).zip(&v.slots) {
        blake::fill(rows, &v.cv, &v.message, s.tail, v.dir);
    }
    let mut idle = F::zero_vec(slot);
    blake::fill(&mut idle, &[0; 8], &[0; 16], 0, None);
    for rows in t[0].values.chunks_exact_mut(slot).skip(p.slots.len()) {
        rows.copy_from_slice(&idle);
    }

    for (row, g) in p.gates.iter().enumerate() {
        let row = t[1].row_mut(row);
        for (i, pin) in g.pins.iter().enumerate() {
            five(row, 5 * i, num(*pin));
        }
    }
    for (row, k) in p.packs.iter().enumerate() {
        let row = t[2].row_mut(row);
        for (i, pin) in k.words.iter().enumerate() {
            (row[2 * i], row[2 * i + 1]) = halves(word(*pin));
        }
    }
    let mut at = 0;
    for r in &p.runs {
        let alpha = num(r.alpha);
        let mut acc = E::ZERO;
        for w in &r.words {
            let row = t[3].row_mut(at);
            (row[0], row[1]) = halves(word(*w));
            acc = acc * alpha + F::from_u32(word(*w)) * unmonty();
            five(row, 2, acc);
            five(row, 7, alpha);
            at += 1;
        }
    }
    for (i, s) in p.splits.iter().enumerate() {
        let w = word(s.word);
        let mut acc = 0;
        for r in 0..32 {
            let bit = w >> (31 - r) & 1;
            acc = if r % 16 == 0 { bit } else { 2 * acc + bit };
            let (lo, hi) = halves(w);
            let row = [F::from_u32(bit), F::from_u32(acc), lo, hi];
            t[4].row_mut(32 * i + r).copy_from_slice(&row);
        }
    }
    let public = p.public.iter().map(|pin| word(*pin));
    let public = public.chain(std::iter::repeat(0)).take(PUBLIC_VALUES / 2);
    for (row, w) in public.chain(p.constants.iter().map(|c| c.1)).enumerate() {
        let row = t[5].row_mut(row);
        (row[0], row[1]) = halves(w);
    }
    t.into()
}
