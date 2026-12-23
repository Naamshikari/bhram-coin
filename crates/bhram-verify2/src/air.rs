//! The statement as polynomials (section 4): selectors and the 823
//! constraints, written once for any ring so that the same text is used
//! at zeta (in E) and, in tests, on single rows of a trace (in F).

use crate::field::{g, E, F};
use crate::hashes::key;

pub const WIDTH: usize = 333;
pub const ROWS: usize = 2048;
pub const PUBLICS: usize = 102;
pub const CONSTRAINTS: usize = 823;

pub trait Ring: Copy {
    fn c(x: F) -> Self;
    fn add(self, o: Self) -> Self;
    fn sub(self, o: Self) -> Self;
    fn mul(self, o: Self) -> Self;
}

impl Ring for F {
    fn c(x: F) -> F {
        x
    }
    fn add(self, o: F) -> F {
        F::add(self, o)
    }
    fn sub(self, o: F) -> F {
        F::sub(self, o)
    }
    fn mul(self, o: F) -> F {
        F::mul(self, o)
    }
}

impl Ring for E {
    fn c(x: F) -> E {
        E::from_f(x)
    }
    fn add(self, o: E) -> E {
        E::add(self, o)
    }
    fn sub(self, o: E) -> E {
        E::sub(self, o)
    }
    fn mul(self, o: E) -> E {
        E::mul(self, o)
    }
}

// ---- 4.2 constants ----

pub const PERM: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
pub const TAKES: [[usize; 4]; 4] = [[0, 2, 4, 6], [1, 3, 5, 7], [8, 10, 12, 14], [9, 11, 13, 15]];
pub const IV: [u32; 4] = [0x6A09_E667, 0xBB67_AE85, 0x3C6E_F372, 0xA54F_F53A];
pub const TAIL: [u32; 4] = [0, 0, 64, 27];

/// AFTER[w]: the place of original word w after seven permutations,
/// where one permutation makes new word i = old word PERM[i].
pub fn after() -> [usize; 16] {
    // place[w] = where original word w is now.
    let mut place: [usize; 16] = core::array::from_fn(|w| w);
    for _ in 0..7 {
        // new[i] = old[PERM[i]]: the word at old place PERM[i] moves to i.
        let mut moved = [0usize; 16];
        for (w, p) in place.iter().enumerate() {
            for (i, src) in PERM.iter().enumerate() {
                if src == p {
                    moved[w] = i;
                }
            }
        }
        place = moved;
    }
    place
}

/// The 8 words of a key, read LE.
pub(crate) fn key_words(k: &[u8; 32]) -> [u32; 8] {
    core::array::from_fn(|i| {
        let mut b = [0u8; 4];
        b.copy_from_slice(&k[4 * i..4 * i + 4]);
        u32::from_le_bytes(b)
    })
}

fn limb(w: u32, h: usize) -> F {
    F::new(((w >> (16 * h)) & 0xFFFF) as u64)
}

// ---- 4.3 selectors ----

/// Values of all selectors at one point (or one row).
#[derive(Clone, Copy)]
pub struct Sel<T> {
    pub r0: T,
    pub r1: T,
    pub r2: T,
    pub h: [T; 4],
    pub keep_m: T,
    pub fin: T,
    pub in_slot: T,
    pub k_owner: T,
    pub k_null: T,
    pub k_note: T,
    pub k_node: T,
    pub owner_end: T,
    pub note_end: T,
    pub null_end: T,
    pub node_end: T,
    pub path: T,
    pub tree_end: T,
    pub null_r1: T,
    pub input_r1: T,
    pub note_r1: T,
    pub sign: T,
    pub first: T,
    pub last: T,
    pub null0: T,
    pub null1: T,
    pub out0: T,
    pub out1: T,
    pub keep_nk: T,
    pub keep_real: T,
}

const INPUTS: [usize; 2] = [0, 31];

fn row(s: usize, r: usize) -> usize {
    32 * s + r
}

/// The selectors of period 2048 as (row, value) lists; the complement
/// selectors (KEEP_NK, KEEP_REAL) as the rows where they are 0.
pub struct Table {
    pub k_owner: Vec<(usize, F)>,
    pub k_null: Vec<(usize, F)>,
    pub k_note: Vec<(usize, F)>,
    pub k_node: Vec<(usize, F)>,
    pub owner_end: Vec<(usize, F)>,
    pub note_end: Vec<(usize, F)>,
    pub null_end: Vec<(usize, F)>,
    pub node_end: Vec<(usize, F)>,
    pub path: Vec<(usize, F)>,
    pub tree_end: Vec<(usize, F)>,
    pub null_r1: Vec<(usize, F)>,
    pub input_r1: Vec<(usize, F)>,
    pub note_r1: Vec<(usize, F)>,
    pub sign: Vec<(usize, F)>,
    pub first: Vec<(usize, F)>,
    pub last: Vec<(usize, F)>,
    pub null0: Vec<(usize, F)>,
    pub null1: Vec<(usize, F)>,
    pub out0: Vec<(usize, F)>,
    pub out1: Vec<(usize, F)>,
    pub not_keep_nk: Vec<usize>,
    pub not_keep_real: Vec<usize>,
}

pub fn table() -> Table {
    let one = F::ONE;
    let per_input = |f: &dyn Fn(usize) -> Vec<(usize, F)>| -> Vec<(usize, F)> {
        INPUTS.iter().flat_map(|i| f(*i)).collect()
    };
    let mut k_note = per_input(&|i| vec![(row(i + 1, 2), one)]);
    k_note.push((row(62, 2), one));
    k_note.push((row(63, 2), one));
    let mut note_r1 = per_input(&|i| vec![(row(i + 1, 1), one)]);
    note_r1.push((row(62, 1), one));
    note_r1.push((row(63, 1), one));
    let mut sign = per_input(&|i| vec![(row(i + 1, 1), one)]);
    sign.push((row(62, 1), one.neg()));
    sign.push((row(63, 1), one.neg()));
    Table {
        k_owner: per_input(&|i| vec![(row(i, 2), one)]),
        k_null: per_input(&|i| vec![(row(i + 2, 2), one)]),
        k_note,
        k_node: per_input(&|i| (0..28).map(|l| (row(i + 3 + l, 2), one)).collect()),
        owner_end: per_input(&|i| vec![(row(i, 31), one)]),
        note_end: per_input(&|i| vec![(row(i + 1, 31), one)]),
        null_end: per_input(&|i| vec![(row(i + 2, 31), one)]),
        node_end: per_input(&|i| (0..27).map(|l| (row(i + 3 + l, 31), one)).collect()),
        path: per_input(&|i| {
            let mut v = vec![(row(i + 2, 31), one)];
            for l in 0..27 {
                v.push((row(i + 3 + l, 31), F::new(1u64 << (l + 1))));
            }
            v
        }),
        tree_end: per_input(&|i| vec![(row(i + 30, 31), one)]),
        null_r1: per_input(&|i| vec![(row(i + 2, 1), one)]),
        input_r1: per_input(&|i| vec![(row(i + 1, 1), one)]),
        note_r1,
        sign,
        first: vec![(0, one)],
        last: vec![(ROWS - 1, one)],
        null0: vec![(row(2, 31), one)],
        null1: vec![(row(33, 31), one)],
        out0: vec![(row(62, 31), one)],
        out1: vec![(row(63, 31), one)],
        not_keep_nk: vec![row(0, 31), row(31, 31), ROWS - 1],
        not_keep_real: vec![row(30, 31), row(61, 31), ROWS - 1],
    }
}

/// Values in one slot (period 32) of the ten short selectors, by row r.
pub fn short_rows(r: usize) -> [F; 10] {
    let b = |x: bool| if x { F::ONE } else { F::ZERO };
    let hj = |j: usize| (2..=29).contains(&r) && (r - 2) % 4 == j;
    [
        b(r == 0),
        b(r == 1),
        b(r == 2),
        b(hj(0)),
        b(hj(1)),
        b(hj(2)),
        b(hj(3)),
        b(r <= 30 && !hj(3)),
        b(r == 30),
        b(r <= 30),
    ]
}

/// Selectors at one row of the trace (for tests on a trace).
pub fn sel_at_row(t: &Table, rw: usize) -> Sel<F> {
    let s = short_rows(rw % 32);
    let v = |list: &Vec<(usize, F)>| {
        list.iter()
            .filter(|(r, _)| *r == rw)
            .fold(F::ZERO, |a, (_, x)| a.add(*x))
    };
    let not = |list: &Vec<usize>| if list.contains(&rw) { F::ZERO } else { F::ONE };
    Sel {
        r0: s[0],
        r1: s[1],
        r2: s[2],
        h: [s[3], s[4], s[5], s[6]],
        keep_m: s[7],
        fin: s[8],
        in_slot: s[9],
        k_owner: v(&t.k_owner),
        k_null: v(&t.k_null),
        k_note: v(&t.k_note),
        k_node: v(&t.k_node),
        owner_end: v(&t.owner_end),
        note_end: v(&t.note_end),
        null_end: v(&t.null_end),
        node_end: v(&t.node_end),
        path: v(&t.path),
        tree_end: v(&t.tree_end),
        null_r1: v(&t.null_r1),
        input_r1: v(&t.input_r1),
        note_r1: v(&t.note_r1),
        sign: v(&t.sign),
        first: v(&t.first),
        last: v(&t.last),
        null0: v(&t.null0),
        null1: v(&t.null1),
        out0: v(&t.out0),
        out1: v(&t.out1),
        keep_nk: not(&t.not_keep_nk),
        keep_real: not(&t.not_keep_real),
    }
}

/// Lagrange basis of the subgroup <w> of order n at y (y^n != 1):
/// L_r(y) = (y^n - 1)/n * w^r / (y - w^r). None if y is in the subgroup.
pub(crate) struct Lagrange {
    y: E,
    w: F,
    /// (y^n - 1)/n, the same for every r.
    head: E,
}
impl Lagrange {
    pub(crate) fn new(y: E, n: usize, w: F) -> Self {
        let head = y.pow(n as u64).sub(E::ONE).mul_f(F::new(n as u64).inv());
        Self { y, w, head }
    }
    pub(crate) fn at(&self, r: usize) -> Option<E> {
        let wr = self.w.pow(r as u64);
        let den = self.y.sub_f(wr).inv()?;
        Some(self.head.mul_f(wr).mul(den))
    }
}

/// The ten selectors of period 32 at zeta, in a table of `rows` rows:
/// S(zeta^(rows/32)) with w = g(5).
pub(crate) fn short_at(zeta: E, rows: usize) -> Option<[E; 10]> {
    let basis = Lagrange::new(zeta.pow((rows / 32) as u64), 32, g(5));
    let mut short = [E::ZERO; 10];
    for r in 0..32 {
        let lr = basis.at(r)?;
        for (sk, v) in short.iter_mut().zip(short_rows(r)) {
            *sk = sk.add(lr.mul_f(v));
        }
    }
    Some(short)
}

/// Selectors at zeta (section 4.3). None if zeta^2048 = 1.
pub fn sel_at(zeta: E) -> Option<Sel<E>> {
    let t = table();
    let short = short_at(zeta, ROWS)?;
    // Period 2048: S(zeta) with w = g(11).
    let basis = Lagrange::new(zeta, ROWS, g(11));
    let big = |list: &Vec<(usize, F)>| -> Option<E> {
        let mut acc = E::ZERO;
        for (r, v) in list {
            acc = acc.add(basis.at(*r)?.mul_f(*v));
        }
        Some(acc)
    };
    // All-ones is the constant 1, so "all except" is 1 minus the others.
    let not = |list: &Vec<usize>| -> Option<E> {
        let mut acc = E::ONE;
        for r in list {
            acc = acc.sub(basis.at(*r)?);
        }
        Some(acc)
    };
    Some(Sel {
        r0: short[0],
        r1: short[1],
        r2: short[2],
        h: [short[3], short[4], short[5], short[6]],
        keep_m: short[7],
        fin: short[8],
        in_slot: short[9],
        k_owner: big(&t.k_owner)?,
        k_null: big(&t.k_null)?,
        k_note: big(&t.k_note)?,
        k_node: big(&t.k_node)?,
        owner_end: big(&t.owner_end)?,
        note_end: big(&t.note_end)?,
        null_end: big(&t.null_end)?,
        node_end: big(&t.node_end)?,
        path: big(&t.path)?,
        tree_end: big(&t.tree_end)?,
        null_r1: big(&t.null_r1)?,
        input_r1: big(&t.input_r1)?,
        note_r1: big(&t.note_r1)?,
        sign: big(&t.sign)?,
        first: big(&t.first)?,
        last: big(&t.last)?,
        null0: big(&t.null0)?,
        null1: big(&t.null1)?,
        out0: big(&t.out0)?,
        out1: big(&t.out1)?,
        keep_nk: not(&t.not_keep_nk)?,
        keep_real: not(&t.not_keep_real)?,
    })
}

// ---- 4.1 columns ----

const fn b(l: usize, i: usize) -> usize {
    32 * l + i
}
const fn d(l: usize, i: usize) -> usize {
    128 + 32 * l + i
}
const fn a(l: usize, h: usize) -> usize {
    256 + 2 * l + h
}
const fn c(l: usize, h: usize) -> usize {
    264 + 2 * l + h
}
const fn k(l: usize, h: usize) -> usize {
    272 + 2 * l + h
}
const fn m(w: usize, h: usize) -> usize {
    280 + 2 * w + h
}
const fn nk(j: usize) -> usize {
    312 + j
}
const DIR: usize = 328;
const POS: usize = 329;
const LO: usize = 330;
const HI: usize = 331;
const REAL: usize = 332;

// ---- 4.4 constraints ----

/// The selectors of period 32 that A to E of section 4.4 use.
pub struct Short<T> {
    pub r0: T,
    pub r1: T,
    pub r2: T,
    pub h: [T; 4],
    pub keep_m: T,
    pub fin: T,
}

/// Section 4.4 A to E, the same in all three tables. `flags`: the columns
/// of A.2; `keys`: the pairs of C.6; `k_null`: C.7, only in kind 1.
/// `cur` and `next` must have at least 312 columns, and 328 with `k_null`.
pub(crate) fn compression<T: Ring>(
    cur: &[T],
    next: &[T],
    s: &Short<T>,
    flags: &[usize],
    keys: &[(T, [u32; 8])],
    k_null: Option<T>,
    out: &mut Vec<T>,
) {
    let k_ = |x: u64| T::c(F::new(x));
    let one = k_(1);
    let xor = |x: T, y: T| x.add(y).sub(k_(2).mul(x).mul(y));
    // pack_h of a 32-entry bit array given by a function of the index.
    let pack = |h: usize, bit: &dyn Fn(usize) -> T| -> T {
        let mut acc = k_(0);
        for i in 0..16 {
            acc = acc.add(k_(1u64 << i).mul(bit(16 * h + i)));
        }
        acc
    };

    // A. Ranges.
    for i in 0..256 {
        out.push(cur[i].mul(cur[i].sub(one)));
    }
    for i in flags {
        out.push(cur[*i].mul(cur[*i].sub(one)));
    }
    for i in 0..8 {
        let kk = cur[272 + i];
        out.push(kk.mul(kk.sub(one)).mul(kk.sub(k_(2))));
    }

    // B. Message.
    for w in 0..16 {
        for h in 0..2 {
            let (sel, base) = if w < 8 { (s.r0, 32 * w) } else { (s.r1, 32 * (w - 8)) };
            out.push(sel.mul(cur[m(w, h)].sub(pack(h, &|i| cur[base + i]))));
        }
    }
    for w in 0..16 {
        for h in 0..2 {
            out.push(s.keep_m.mul(next[m(w, h)].sub(cur[m(w, h)])));
            out.push(s.h[3].mul(next[m(w, h)].sub(cur[m(PERM[w], h)])));
        }
    }

    // C. Starting state.
    for l in 0..4 {
        for h in 0..2 {
            let q = 4 + (l + 1) % 4;
            for (sel, wk) in keys.iter() {
                out.push(sel.mul(cur[a(l, h)].sub(T::c(limb(wk[l], h)))));
                out.push(sel.mul(pack(h, &|i| cur[b(l, i)]).sub(T::c(limb(wk[q], h)))));
            }
            if let Some(k_null) = k_null {
                out.push(k_null.mul(cur[a(l, h)].sub(cur[nk(2 * l + h)])));
                out.push(k_null.mul(pack(h, &|i| cur[b(l, i)]).sub(cur[nk(2 * q + h)])));
            }
            out.push(s.r2.mul(cur[c(l, h)].sub(T::c(limb(IV[(l + 2) % 4], h)))));
            out.push(s.r2.mul(pack(h, &|i| cur[d(l, i)]).sub(T::c(limb(TAIL[(l + 3) % 4], h)))));
        }
    }

    // D. Half-rounds.
    for j in 0..4 {
        for l in 0..4 {
            let hs = s.h[j];
            let (lb, lc, ld) = match j {
                0 => ((l + 3) % 4, (l + 2) % 4, (l + 1) % 4),
                2 => ((l + 1) % 4, (l + 2) % 4, (l + 3) % 4),
                _ => (l, l, l),
            };
            let (r1, r2) = if j % 2 == 0 { (16, 12) } else { (8, 7) };
            let w = TAKES[j][l];
            for h in 0..2 {
                let av = pack(h, &|i| xor(cur[d(ld, i)], next[d(l, (i + 32 - r1) % 32)]));
                out.push(hs.mul(next[a(l, h)].sub(av)));
                let cv = pack(h, &|i| xor(cur[b(lb, i)], next[b(l, (i + 32 - r2) % 32)]));
                out.push(hs.mul(next[c(l, h)].sub(cv)));
                let carry_in = if h == 1 { next[k(l, 0)] } else { k_(0) };
                let sum = cur[a(l, h)]
                    .add(pack(h, &|i| cur[b(lb, i)]))
                    .add(cur[m(w, h)])
                    .add(carry_in)
                    .sub(next[a(l, h)])
                    .sub(k_(1 << 16).mul(next[k(l, h)]));
                out.push(hs.mul(sum));
            }
            let u = |h: usize| {
                cur[c(lc, h)]
                    .add(pack(h, &|i| next[d(l, i)]))
                    .sub(next[c(l, h)])
            };
            let u0 = u(0);
            let t = k_(1 << 16).mul(u(1)).add(u0);
            out.push(hs.mul(u0.mul(u0.sub(k_(1 << 16)))));
            out.push(hs.mul(t.mul(t.sub(k_(1u64 << 32)))));
        }
    }

    // E. Digest.
    for j in 0..4 {
        for h in 0..2 {
            out.push(s.fin.mul(cur[a(j, h)].sub(pack(h, &|i| next[b(j, i)]))));
            out.push(s.fin.mul(
                cur[c((j + 2) % 4, h)].sub(pack(h, &|i| xor(next[b(j, i)], next[d(j, i)]))),
            ));
            out.push(s.fin.mul(next[a(j, h)].sub(pack(h, &|i| next[d(j, i)]))));
            out.push(s.fin.mul(next[c(j, h)].sub(pack(h, &|i| {
                xor(cur[b((j + 3) % 4, i)], cur[d((j + 1) % 4, i)])
            }))));
        }
    }
}

/// The 823 constraints in order, at one point.
pub fn constraints<T: Ring>(
    cur: &[T; WIDTH],
    next: &[T; WIDTH],
    pubv: &[F; PUBLICS],
    s: &Sel<T>,
) -> Vec<T> {
    let k_ = |x: u64| T::c(F::new(x));
    let one = k_(1);
    let p = |i: usize| T::c(pubv[i]);
    let mut out: Vec<T> = Vec::with_capacity(CONSTRAINTS);

    // A to E.
    let short = Short { r0: s.r0, r1: s.r1, r2: s.r2, h: s.h, keep_m: s.keep_m, fin: s.fin };
    let keys = [
        (s.k_owner, key_words(&key("owner"))),
        (s.k_note, key_words(&key("note"))),
        (s.k_node, key_words(&key("node"))),
    ];
    compression(cur, next, &short, &[DIR, REAL], &keys, Some(s.k_null), &mut out);

    // F. Links.
    let aft = after();
    let was = |y: usize| cur[m(aft[y / 2], y % 2)];
    let mn = |y: usize| next[280 + y];
    let dirn = next[DIR];
    for x in 0..16 {
        let dig = cur[256 + x];
        let side = |v: T| one.sub(dirn).mul(mn(x).sub(v)).add(dirn.mul(mn(16 + x).sub(v)));
        out.push(s.owner_end.mul(mn(x).sub(dig)));
        out.push(s.owner_end.mul(next[nk(x)].sub(was(16 + x))));
        out.push(s.keep_nk.mul(next[nk(x)].sub(cur[nk(x)])));
        out.push(s.note_end.mul(mn(x).sub(dig)));
        out.push(s.null_end.mul(side(was(x))));
        out.push(s.node_end.mul(side(dig)));
        out.push(s.tree_end.mul(cur[REAL].mul(p(x).sub(dig))));
        out.push(s.null0.mul(dig.sub(p(16 + x))));
        out.push(s.null1.mul(dig.sub(p(32 + x))));
        out.push(s.out0.mul(dig.sub(p(48 + x))));
        out.push(s.out1.mul(dig.sub(p(64 + x))));
    }

    // G. Position.
    for i in 28..32 {
        out.push(s.null_r1.mul(cur[b(0, i)]));
    }
    out.push(s.in_slot.mul(next[POS].sub(cur[POS])));
    out.push(
        s.null_end
            .mul(next[POS].sub(was(16).add(k_(1 << 16).mul(was(17)))))
            .add(s.node_end.mul(next[POS].sub(cur[POS])))
            .add(s.path.mul(dirn)),
    );
    out.push(s.tree_end.mul(cur[POS]));
    for h in 0..2 {
        out.push(s.null_r1.mul(cur[m(9, h)].sub(p(80 + h))));
    }
    for y in 20..32 {
        out.push(s.null_r1.mul(cur[280 + y]));
    }

    // H. Values.
    for i in 49..64 {
        out.push(s.note_r1.mul(cur[i]));
    }
    let v_lo = (0..25).fold(k_(0), |acc, i| acc.add(k_(1 << i).mul(cur[i])));
    let v_hi = (25..49).fold(k_(0), |acc, i| acc.add(k_(1 << (i - 25)).mul(cur[i])));
    for (sc, v) in [(LO, v_lo), (HI, v_hi)] {
        out.push(s.input_r1.mul(one.sub(cur[REAL]).mul(v)));
        out.push(s.first.mul(cur[sc]));
        out.push(one.sub(s.last).mul(next[sc].sub(cur[sc])).sub(s.sign.mul(v)));
    }
    out.push(s.keep_real.mul(next[REAL].sub(cur[REAL])));
    let y = cur[k(0, 0)].add(cur[k(0, 1)]).sub(k_(2));
    out.push(s.last.mul(p(82).sub(p(84)).add(cur[LO]).sub(k_(1 << 25).mul(y))));
    out.push(s.last.mul(p(83).sub(p(85)).add(cur[HI]).add(y)));

    out
}

/// C = C_1 alpha^822 + ... + C_823.
pub fn combine(cs: &[E], alpha: E) -> E {
    cs.iter().fold(E::ZERO, |acc, x| acc.mul(alpha).add(*x))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_is_823() {
        let z = [F::ZERO; WIDTH];
        let s = sel_at_row(&table(), 5);
        assert_eq!(constraints(&z, &z, &[F::ZERO; PUBLICS], &s).len(), CONSTRAINTS);
    }

    #[test]
    fn after_undoes_seven_permutations() {
        // Apply the permutation seven times to words 0..15 and look up.
        let mut msg: [usize; 16] = core::array::from_fn(|w| w);
        for _ in 0..7 {
            msg = core::array::from_fn(|i| msg[PERM[i]]);
        }
        let aft = after();
        for w in 0..16 {
            assert_eq!(msg[aft[w]], w);
        }
    }
}
