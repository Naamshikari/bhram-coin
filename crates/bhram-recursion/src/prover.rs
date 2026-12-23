//! The prover: one proof of a circuit as a stream of words, and the fold of claims about matrices. The
//! verifier is [`crate::verify`]; section numbers are those of docs/RECURSION-SPEC.md.
use crate::basis::{omega, sigma};
use crate::bits::Triple;
use crate::fast::{par, pieces, threads, with, Arith, Kernel, Wide};
use crate::field::{F, K};
use crate::pcs::{f_rows, Committed};
use crate::table::{factors, halves, Entry, Table};
use crate::transcript::{hash_words, Transcript};
use crate::verify::{Claim, Native, System, DOM_FOLD, DOM_PROOF, ID_BITS, M_BITS, PUBLIC};
use std::ops::Range;

/// Pieces of a vector that are worth a thread.
fn cut(n: usize) -> Vec<Range<usize>> {
    pieces(n, (n / (4 * threads())).next_power_of_two().max(1 << 10))
}

/// The proof so far and its transcript.
struct Out {
    t: Transcript,
    words: Vec<u64>,
}
impl Out {
    fn put(&mut self, v: &[F]) {
        self.words.extend(v.iter().flat_map(|x| x.0).map(|k| k.0));
    }
    fn send(&mut self, label: u8, v: &[F]) {
        self.put(v);
        self.t.absorb_words(label, &v.iter().flat_map(|x| x.0).collect::<Vec<_>>());
    }
    fn root(&mut self, r: [u64; 4]) {
        self.words.extend(r);
        self.t.absorb_u64(b'R', &r);
    }
    fn challenges(&mut self, n: usize) -> Vec<F> {
        (0..n).map(|_| self.t.challenge_f()).collect()
    }
}

struct Scale<'a>(&'a [F], F, &'a mut [F]);
impl Kernel for Scale<'_> {
    type Out = ();
    #[inline(always)]
    fn run<A: Arith>(self, a: A) {
        for (x, o) in self.0.iter().zip(self.2) {
            *o = a.f(*x, self.1);
        }
    }
}
/// eq(p, i) for all i, bit b of i at p[b].
fn eq_vector(p: &[F]) -> Vec<F> {
    let (lo, hi) = p.split_at(p.len().min(12));
    let small = |p: &[F]| {
        let mut v = vec![F::ONE];
        for &x in p {
            let mut up = vec![F::ZERO; v.len()];
            with(Scale(&v, x, &mut up));
            v.iter_mut().zip(&up).for_each(|(a, b)| *a += *b);
            v.extend(up);
        }
        v
    };
    let (lo, hi) = (small(lo), small(hi));
    if hi.len() == 1 {
        return lo;
    }
    let mut out = vec![F::ZERO; lo.len() * hi.len()];
    par(out.chunks_mut(lo.len()).zip(&hi).collect(), |(o, h)| with(Scale(&lo, *h, o)));
    out
}

struct Fold<'a>(&'a mut [F], &'a [F], F);
impl Kernel for Fold<'_> {
    type Out = ();
    #[inline(always)]
    fn run<A: Arith>(self, a: A) {
        for (x, y) in self.0.iter_mut().zip(self.1) {
            *x += a.f(*x + *y, self.2);
        }
    }
}
/// Fixes the top variable to th.
fn fold(v: &mut Vec<F>, th: F) {
    let n = v.len();
    fold_prefix(v, n, th);
}
/// The same for a vector that is 0 from entry n on.
fn fold_prefix(v: &mut Vec<F>, n: usize, th: F) {
    let h = v.len() / 2;
    let n = n.min(h);
    if n > 0 {
        let step = cut(n)[0].len();
        let (lo, hi) = v.split_at_mut(h);
        par(lo[..n].chunks_mut(step).zip(hi.chunks(step)).collect(), |(l, h)| with(Fold(l, h, th)));
    }
    v.truncate(h);
}

struct Dot<'a>(&'a [F], &'a [F]);
impl Kernel for Dot<'_> {
    type Out = F;
    #[inline(always)]
    fn run<A: Arith>(self, a: A) -> F {
        let mut s = Wide::default();
        for (x, y) in self.0.iter().zip(self.1) {
            s.add(a.wide(*x, *y));
        }
        s.get()
    }
}
fn dot(x: &[F], y: &[F]) -> F {
    sum(par(cut(x.len()), |r| with(Dot(&x[r.clone()], &y[r]))))
}
fn sum(v: Vec<F>) -> F {
    v.into_iter().fold(F::ZERO, |s, x| s + x)
}
/// The multilinear extension of v at p.
fn mle(v: &[F], p: &[F]) -> F {
    let (lo, hi) = p.split_at(p.len().min(12));
    let e = eq_vector(lo);
    let inner = par(v.chunks(e.len()).collect(), |c| with(Dot(c, &e)));
    dot(&inner, &eq_vector(hi))
}

struct Quad<'a>([&'a [F]; 4]);
impl Kernel for Quad<'_> {
    type Out = [F; 2];
    #[inline(always)]
    fn run<A: Arith>(self, a: A) -> [F; 2] {
        let [w0, w1, f0, f1] = self.0;
        let (mut e0, mut e2) = (Wide::default(), Wide::default());
        for i in 0..w0.len() {
            e0.add(a.wide(w0[i], f0[i]));
            e2.add(a.wide(w0[i] + w1[i], f0[i] + f1[i]));
        }
        [e0.get(), e2.get()]
    }
}
/// (e0, e2) of the sum of products w f over the top variable.
fn quad(w: &[F], f: &[F]) -> [F; 2] {
    let h = w.len() / 2;
    let (w, f) = (w.split_at(h), f.split_at(h));
    let v = par(cut(h), |r| with(Quad([&w.0[r.clone()], &w.1[r.clone()], &f.0[r.clone()], &f.1[r]])));
    v.into_iter().fold([F::ZERO; 2], |s, x| [s[0] + x[0], s[1] + x[1]])
}
/// n sum rounds on <w, f>; the challenges in the order drawn.
fn quad_rounds(o: &mut Out, n: usize, label: u8, w: &mut Vec<F>, f: &mut Vec<F>) -> Vec<F> {
    (0..n)
        .map(|_| {
            let e = quad(w, f);
            o.send(label, &e);
            let th = o.t.challenge_f();
            fold(w, th);
            fold(f, th);
            th
        })
        .collect()
}

/// (e0, e2, e3) of sum_x e(x) (sum_i a_i(x) b_i(x) + c(x)) over the top variable.
struct Cubic<'a>(&'a [F], &'a [(Vec<F>, usize)], &'a [F], Range<usize>);
impl Kernel for Cubic<'_> {
    type Out = [F; 3];
    #[inline(always)]
    fn run<A: Arith>(self, k: A) -> [F; 3] {
        let Cubic(e, ab, c, range) = self;
        let h = e.len() / 2;
        // vectors that are 0 in this range take no part
        let live = ab.chunks_exact(2).filter(|p| p[0].1.max(p[1].1) > range.start).count();
        let ab = &ab[..2 * live];
        let mut out = [Wide::default(); 3];
        for x in range {
            let (mut p0, mut p2, mut ps) = (Wide::default(), Wide::default(), Wide::default());
            for ab in ab.chunks_exact(2) {
                let (a, b) = (&ab[0].0, &ab[1].0);
                let (a0, b0) = (a[x], b[x]);
                let (a1, b1) = (a0 + a[x + h], b0 + b[x + h]);
                p0.add(k.wide(a0, b0));
                p2.add(k.wide(a1, b1));
                ps.add(k.wide(a0 + a1, b0 + b1));
            }
            let (p0, p2) = (p0.get(), p2.get());
            let p1 = ps.get() + p0 + p2 + c[x] + c[x + h];
            let p0 = p0 + c[x];
            let (q0, q1) = (e[x], e[x] + e[x + h]);
            out[0].add(k.wide(q0, p0));
            out[1].add(k.wide(q0, p2));
            out[1].add(k.wide(q1, p1));
            out[2].add(k.wide(q1, p2));
        }
        out.map(Wide::get)
    }
}
/// Cubic rounds to the end: the point in bit order and the values a_0, b_0, ..., c there.
fn cubic_rounds(o: &mut Out, mut e: Vec<F>, ab: Vec<Vec<F>>, mut c: Vec<F>) -> (Vec<F>, Vec<F>) {
    // each vector with the end of its last entry that is not 0; later pairs are not longer than earlier ones
    let mut ab: Vec<(Vec<F>, usize)> = ab.into_iter().map(|v| { let n = v.iter().rposition(|x| *x != F::ZERO).map_or(0, |i| i + 1); (v, n) }).collect();
    for i in (2..ab.len()).rev() {
        ab[i - 2].1 = ab[i - 2].1.max(ab[i].1);
    }
    let mut pt = vec![];
    while e.len() > 1 {
        let v = par(cut(e.len() / 2), |r| with(Cubic(&e, &ab, &c, r)));
        let v = v.into_iter().fold([F::ZERO; 3], |s, x| [s[0] + x[0], s[1] + x[1], s[2] + x[2]]);
        o.send(b'z', &v);
        let th = o.t.challenge_f();
        for (v, n) in &mut ab {
            fold_prefix(v, *n, th);
            *n = (*n).min(v.len());
        }
        fold(&mut e, th);
        fold(&mut c, th);
        pt.push(th);
    }
    pt.reverse();
    (pt, ab.iter().map(|v| v.0[0]).chain([c[0]]).collect())
}

/// F_2-linear maps from words by bytes.
struct Bytes<T>(Vec<[T; 256]>);
impl Bytes<F> {
    fn new(v: &[F]) -> Self {
        Bytes(
            v.chunks(8)
                .map(|v| {
                    let mut t = [F::ZERO; 256];
                    for b in 1..256usize {
                        t[b] = t[b & (b - 1)] + v[b.trailing_zeros() as usize];
                    }
                    t
                })
                .collect(),
        )
    }
    #[inline(always)]
    fn of(&self, w: u64) -> F {
        (0..8).fold(F::ZERO, |s, k| s + self.0[k][(w >> (8 * k)) as usize & 255])
    }
}

/// The univariate skip on the points omega(64 ..128): a side's bits extend to those points as elements of
/// the subfield GF(2^8) (the span of beta_0 to beta_7), held in 8 bit planes over the 64 points, in the basis
/// of powers of a root g of x^8 + x^4 + x^3 + x + 1.
struct Skip {
    ext: Vec<[[u64; 8]; 256]>,
    /// g^b
    power: [K; 8],
}
impl Skip {
    fn new() -> Skip {
        let sub: Vec<K> = (0..256).map(omega).collect();
        let g = *sub.iter().find(|g| g.pow(8) + g.pow(4) + g.pow(3) + **g + K::ONE == K::ZERO).expect("GF(2^8) has a root");
        let power: [K; 8] = std::array::from_fn(|b| g.pow(b as u128));
        let coords: std::collections::HashMap<K, usize> =
            (0..256usize).map(|v| ((0..8).filter(|b| v >> b & 1 == 1).fold(K::ZERO, |s, b| s + power[b]), v)).collect();
        // L_i(omega(64 + t)) = sigma_6(omega(64 + t)) / omega((64 + t) ^ i), and sigma_6 is 1 there
        let col: Vec<[u64; 8]> = (0..64usize)
            .map(|i| {
                let mut p = [0u64; 8];
                for t in 0..64usize {
                    let v = coords[&sub[(64 + t) ^ i].inv().expect("not zero")];
                    for (b, p) in p.iter_mut().enumerate() {
                        *p |= (v as u64 >> b & 1) << t;
                    }
                }
                p
            })
            .collect();
        let ext = col
            .chunks(8)
            .map(|v| {
                let mut t = [[0u64; 8]; 256];
                for b in 1..256usize {
                    t[b] = std::array::from_fn(|p| t[b & (b - 1)][p] ^ v[b.trailing_zeros() as usize][p]);
                }
                t
            })
            .collect();
        Skip { ext, power }
    }
    #[inline(always)]
    fn extend(&self, w: u64) -> [u64; 8] {
        let mut o = [0u64; 8];
        for (k, t) in self.ext.iter().enumerate() {
            let r = &t[(w >> (8 * k)) as usize & 255];
            for p in 0..8 {
                o[p] ^= r[p];
            }
        }
        o
    }
    /// a b + c, plane by plane.
    #[inline(always)]
    fn mul_add(a: &[u64; 8], b: &[u64; 8], c: &[u64; 8]) -> [u64; 8] {
        let mut t = [0u64; 15];
        for i in 0..8 {
            for j in 0..8 {
                t[i + j] ^= a[i] & b[j];
            }
        }
        for i in (8..15).rev() {
            let x = t[i];
            for s in [8, 7, 5, 4] {
                t[i - s] ^= x;
            }
        }
        std::array::from_fn(|p| t[p] ^ c[p])
    }
}

/// Transposes the 8 x 8 bits of x (bit c of byte r goes to bit r of byte c).
#[inline(always)]
fn transpose(mut x: u64) -> u64 {
    let t = (x ^ (x >> 7)) & 0x00aa_00aa_00aa_00aa;
    x ^= t ^ (t << 7);
    let t = (x ^ (x >> 14)) & 0x0000_cccc_0000_cccc;
    x ^= t ^ (t << 14);
    let t = (x ^ (x >> 28)) & 0x0000_0000_f0f0_f0f0;
    x ^ t ^ (t << 28)
}

struct SkipBlocks<'a> {
    skip: &'a Skip,
    /// Sums over the subsets of eq(r_low, 8 g + 0..8), for each g < 32.
    low: &'a [[F; 256]],
    high: &'a [F],
    sides: &'a [[u64; 3]],
}
impl Kernel for SkipBlocks<'_> {
    type Out = Vec<F>;
    #[inline(always)]
    fn run<A: Arith>(self, a: A) -> Vec<F> {
        let mut total = vec![Wide::default(); 512];
        for (sides, h) in self.sides.chunks_exact(256).zip(self.high).filter(|x| *x.1 != F::ZERO) {
            let mut acc = [F::ZERO; 512];
            for (g, s) in sides.chunks_exact(8).enumerate() {
                if s.iter().all(|s| *s == [0; 3]) {
                    continue;
                }
                let p: [[u64; 8]; 8] = std::array::from_fn(|y| {
                    let [a, b, c] = s[y].map(|w| self.skip.extend(w));
                    Skip::mul_add(&a, &b, &c)
                });
                let tab = &self.low[g];
                for b in 0..8 {
                    for q in 0..8 {
                        let x = (0..8).fold(0u64, |x, y| x | (p[y][b] >> (8 * q) & 255) << (8 * y));
                        let x = transpose(x);
                        for t in 0..8 {
                            acc[64 * b + 8 * q + t] += tab[(x >> (8 * t)) as usize & 255];
                        }
                    }
                }
            }
            for (t, x) in total.iter_mut().zip(&acc) {
                t.add(a.wide(*x, *h));
            }
        }
        total.into_iter().map(Wide::get).collect()
    }
}

/// Monomial coefficients of the polynomial of degree < n with the values v at the points x.
fn interpolate(x: &[K], v: &[F]) -> Vec<F> {
    let n = x.len();
    // prod (X + x_m), then divided by each factor in turn
    let mut all = vec![K::ONE];
    for m in x {
        let mut np = vec![K::ZERO; all.len() + 1];
        for (d, c) in all.iter().enumerate() {
            np[d + 1] += *c;
            np[d] += *c * *m;
        }
        all = np;
    }
    let mut out = vec![F::ZERO; n];
    for k in 0..n {
        let den = (0..n).filter(|m| *m != k).fold(K::ONE, |s, m| s * (x[k] + x[m]));
        let f = v[k].scale(den.inv().expect("distinct points"));
        let mut c = K::ZERO;
        for d in (0..n).rev() {
            c = all[d + 1] + c * x[k];
            out[d] += f.scale(c);
        }
    }
    out
}

/// What the bits' part leaves: the points l and y (bit order), the challenges v.
struct Bits {
    l: Vec<F>,
    y: Vec<F>,
    v: [F; 2],
}

/// Section 6. `z` is the table; the hash region ends at `base`.
fn bits(o: &mut Out, clock: &Clock, tr: &Triple, z: &[K], base: usize) -> Bits {
    let nv = z.len().trailing_zeros() as usize;
    let r = o.challenges(nv);
    let blocks: Vec<&[K]> = z.chunks(256).collect();
    let sides: Vec<Vec<[u64; 3]>> = par(blocks.chunks(64).collect(), |bs: &[&[K]]| {
        let mut out = Vec::with_capacity(bs.len() * 256);
        for b in bs {
            out.extend(crate::block::sides(&std::array::from_fn(|j| b[j].0)));
        }
        out
    });
    clock.at("  sides");
    let skip = Skip::new();
    let (rlo, rhi) = r.split_at(8);
    let (elo, mut ehi) = (eq_vector(rlo), eq_vector(rhi));
    ehi[base / 256..].fill(F::ZERO);
    let low = Bytes::new(&elo).0;
    let parts = par(sides.iter().zip(ehi.chunks(64)).collect(), |(s, h)| with(SkipBlocks { skip: &skip, low: &low, high: h, sides: s }));
    let mut at = vec![F::ZERO; 64];
    for (i, x) in parts.iter().flat_map(|p| p.iter().enumerate()) {
        at[i % 64] += x.scale(skip.power[i / 64]);
    }
    let pts: Vec<K> = (64..127).map(omega).collect();
    let quotient = interpolate(&pts, &at[..63]);
    clock.at("  skip");
    o.send(b'q', &quotient);
    let zz = o.t.challenge_f();
    let s6 = (0..6).fold(zz, |s, _| s.square() + s);
    debug_assert_eq!(sigma(6, omega(64)), K::ONE);
    let lz: Vec<F> = (0..64).map(|i| s6 * (zz + F::from_k(omega(i))).inv().expect("z is not a point, but for a chance of 2^-186")).collect();
    let tb = Bytes::new(&lz);
    let mut abc = [0, 1, 2].map(|_| vec![F::ZERO; z.len()]);
    {
        let [a, b, c] = &mut abc;
        let n = 64 * 256;
        let work = a.chunks_mut(n).zip(b.chunks_mut(n)).zip(c.chunks_mut(n)).zip(&sides).collect();
        par(work, |(((a, b), c), s): (((&mut [F], &mut [F]), &mut [F]), &Vec<[u64; 3]>)| {
            for (i, s) in s.iter().enumerate() {
                a[i] = tb.of(s[0]);
                b[i] = tb.of(s[1]);
                c[i] = tb.of(s[2]);
            }
        });
    }
    drop(sides);
    clock.at("  three vectors");
    let mut e = eq_vector(&r);
    e[base..].fill(F::ZERO);
    let [a, b, c] = abc;
    let (y, opened) = cubic_rounds(o, e, vec![a, b], c);
    clock.at("  rounds");
    o.send(b'o', &opened);
    let alpha = o.t.challenge_f();
    let (ylo, yhi) = y.split_at(8);
    // N(i', j) and S_i'(j), one after the other for each i'
    let elo = eq_vector(ylo);
    let coef = [alpha, alpha.square(), F::ONE];
    let mut n = vec![F::ZERO; 64 * 256];
    for (jp, row) in tr.rows.iter().enumerate() {
        for (s, ops) in row.iter().enumerate() {
            let w = coef[s] * elo[jp];
            let part: Vec<F> = if ops.is_empty() { vec![] } else { lz.iter().map(|l| *l * w).collect() };
            for op in ops {
                for i in (0..64i32).filter(|i| op.mask >> i & 1 == 1) {
                    let src = i - op.shift as i32;
                    if (0..64).contains(&src) {
                        n[src as usize + 64 * op.word as usize] += part[i as usize];
                    }
                }
            }
        }
    }
    let eu = eq_vector(yhi);
    let mut s = vec![F::ZERO; 64 * 256];
    par(s.chunks_mut(64).enumerate().collect(), |(j, s): (usize, &mut [F])| {
        let mut tabs = vec![[F::ZERO; 256]; 8];
        for (u, b) in z.chunks(256).enumerate() {
            let w = b[j].0;
            if w != 0 {
                for (k, t) in tabs.iter_mut().enumerate() {
                    t[(w >> (8 * k)) as usize & 255] += eu[u];
                }
            }
        }
        for (i, s) in s.iter_mut().enumerate() {
            *s = (0..256).filter(|b| b >> (i % 8) & 1 == 1).fold(F::ZERO, |x, b| x + tabs[i / 8][b]);
        }
    });
    let mut l = quad_rounds(o, 8, b'j', &mut n, &mut s);
    l.reverse();
    o.send(b's', &s);
    let v = [o.t.challenge_f(), o.t.challenge_f()];
    Bits { l, y, v }
}

/// w[x] += Phi(eq(p, x)), Phi the F_2-linear map X -> lambda sum_n v_n^(2^n) X^(2^n).
fn add_bit_weights(w: &mut [F], p: &[F], v: [F; 2], lambda: F) {
    let on_basis: Vec<F> = (0..192)
        .map(|i| {
            let mut x = F::ZERO;
            x.0[i / 64] = K(1 << (i % 64));
            let mut vn = v;
            let mut s = F::ZERO;
            for n in 0..64 {
                s += vn[n / 32] * x;
                x = x.square();
                vn = vn.map(F::square);
            }
            s * lambda
        })
        .collect();
    let maps: Vec<Bytes<F>> = on_basis.chunks(64).map(Bytes::new).collect();
    let e = eq_vector(p);
    let step = cut(w.len())[0].len();
    par(w.chunks_mut(step).zip(e.chunks(step)).collect(), |(w, e): (&mut [F], &[F])| {
        for (w, e) in w.iter_mut().zip(e) {
            *w += maps[0].of(e.0[0].0) + maps[1].of(e.0[1].0) + maps[2].of(e.0[2].0);
        }
    });
}

/// X_p(omega(x)) for all p < 2^m.
struct BasisRow(u64, u32);
impl Kernel for BasisRow {
    type Out = Vec<K>;
    #[inline(always)]
    fn run<A: Arith>(self, a: A) -> Vec<K> {
        let mut v = Vec::with_capacity(1 << self.1);
        v.push(K::ONE);
        for b in 0..self.1 {
            let t = omega(self.0 >> b);
            for i in 0..v.len() {
                v.push(a.k(v[i], t));
            }
        }
        v
    }
}
struct AddScaled<'a>(&'a mut [F], &'a [K], F);
impl Kernel for AddScaled<'_> {
    type Out = ();
    #[inline(always)]
    fn run<A: Arith>(self, a: A) {
        for (w, k) in self.0.iter_mut().zip(self.1) {
            *w += a.fk(self.2, *k);
        }
    }
}

/// Section 4 from step 2, for the claim <w, z>: the point in bit order.
fn open(o: &mut Out, clock: &Clock, sys: &System, mut com: Committed, z: &[K], mut w: Vec<F>, seed: &[u64; 4]) -> Vec<F> {
    let mut f: Vec<F> = z.iter().map(|k| F::from_k(*k)).collect();
    let mut pt = vec![];
    let shape = &sys.shape;
    let last = shape.levels.len() - 1;
    for (l, v) in shape.levels.iter().enumerate() {
        pt.extend(quad_rounds(o, v.kappa as usize, b'r', &mut w, &mut f));
        let mut next = None;
        if l < last {
            let c = Committed::new(&f_rows(&f, shape.levels[l + 1].kappa), shape.width(l + 1), &shape.levels[l + 1], seed, l + 1);
            o.root(c.root());
            next = Some(c);
        } else {
            o.send(b'f', &f);
        }
        clock.at("  level folded, next committed");
        let nonce = o.t.grind(v.grind);
        clock.at("  ground");
        o.words.push(nonce);
        o.t.take_nonce(nonce);
        let at: Vec<usize> = (0..v.queries).map(|j| (j << v.strata) + o.t.index(v.strata) as usize).collect();
        com.open(v, &at, &mut o.words);
        let gamma = o.t.challenge_f();
        let mut g = F::ONE;
        let coefs: Vec<(u64, F)> = at
            .iter()
            .map(|&x| {
                g = g * gamma;
                (x as u64, g)
            })
            .collect();
        let per = coefs.len().div_ceil(threads());
        let left = shape.left(l);
        for part in par(coefs.chunks(per).collect(), |c| {
            let mut s = vec![F::ZERO; 1 << left];
            for (x, g) in c {
                with(AddScaled(&mut s, &with(BasisRow(*x, left)), *g));
            }
            s
        }) {
            w.iter_mut().zip(&part).for_each(|(a, b)| *a += *b);
        }
        if let Some(c) = next {
            com = c;
        }
    }
    pt.extend(quad_rounds(o, shape.left(last) as usize, b'r', &mut w, &mut f));
    pt.reverse();
    pt
}

/// Proves that `z` satisfies circuit `id` of the table; its public words are z[base + 1 ..= base + PUBLIC].
/// `seed` must be secret and used once. The witness must be right, or the proof will be refused.
pub fn prove(sys: &System, tr: &Triple, glue: &[Entry], id: u64, z: &[K], seed: &[u64; 4]) -> Vec<u64> {
    assert!(sys.valid() && z.len() == 1 << sys.log_len());
    let base = sys.base();
    let mut start = vec![DOM_PROOF, id];
    start.extend(z[base + 1..=base + PUBLIC].iter().map(|k| k.0));
    let mut o = Out { t: Transcript::from_state(hash_words(&start)), words: vec![] };
    let clock = Clock::new();
    let com = Committed::new(z, sys.shape.width(0), &sys.shape.levels[0], seed, 0);
    o.root(com.root());
    clock.at("table committed");

    let tau = o.challenges(sys.log_c as usize);
    let mut sides = vec![vec![K::ZERO; 1 << sys.log_c]; 2 * sys.pairs + 1];
    for e in glue {
        sides[e.m as usize][e.row as usize] += if e.k == K::ONE { z[e.col as usize] } else { e.k * z[e.col as usize] };
    }
    let mut sides: Vec<Vec<F>> = sides.into_iter().map(|v| v.into_iter().map(F::from_k).collect()).collect();
    let c = sides.remove(0);
    let (rho, opened) = cubic_rounds(&mut o, eq_vector(&tau), sides, c);
    o.send(b'o', &opened);
    let alpha = o.t.challenge_f();
    clock.at("glue");

    let b = bits(&mut o, &clock, tr, z, base);
    let mu = o.t.challenge_f();
    let lambda = o.t.challenge_f();
    clock.at("bits");

    let mut w = {
        let er = eq_vector(&rho);
        let mut ap = vec![F::ONE];
        for i in 0..2 * sys.pairs {
            ap.push(ap[i] * alpha);
        }
        column_sums(glue, z.len(), |e| (ap[e.m as usize], er[e.row as usize]))
    };
    let gamma = w.clone();
    let mut m = mu;
    for i in 0..=PUBLIC {
        w[base + i] += m;
        m = m * mu;
    }
    let p: Vec<F> = b.l.iter().chain(&b.y[8..]).copied().collect();
    add_bit_weights(&mut w, &p, b.v, lambda);
    clock.at("weights");
    let x = open(&mut o, &clock, sys, com, z, w, seed);
    clock.at("opened");
    o.put(&[mle(&gamma, &x)]);
    debug_assert_eq!(o.words.len(), sys.proof_words());
    o.words
}

/// Prints the time of each part if BHRAM_PROVER_CLOCK is set.
pub(crate) struct Clock(std::time::Instant);
impl Clock {
    pub fn new() -> Self {
        Clock(std::time::Instant::now())
    }
    pub fn at(&self, what: &str) {
        if std::env::var_os("BHRAM_PROVER_CLOCK").is_some() {
            println!("  {:7.3} s  {what}", self.0.elapsed().as_secs_f64());
        }
    }
}

/// sum over the entries of one row group of `coef(m) * eq(row) * k`, by columns.
struct Columns<'a, C: Fn(&Entry) -> (F, F)>(&'a [Entry], &'a mut [F], C);
impl<C: Fn(&Entry) -> (F, F)> Kernel for Columns<'_, C> {
    type Out = ();
    #[inline(always)]
    fn run<A: Arith>(self, a: A) {
        for r in self.0.chunk_by(|a, b| (a.m, a.row) == (b.m, b.row)) {
            let (x, y) = (self.2)(&r[0]);
            let x = a.f(x, y);
            for e in r {
                self.1[e.col as usize] += if e.k == K::ONE { x } else { a.fk(x, e.k) };
            }
        }
    }
}
fn column_sums(e: &[Entry], n: usize, coef: impl Fn(&Entry) -> (F, F)) -> Vec<F> {
    let mut v = vec![F::ZERO; n];
    with(Columns(e, &mut v, coef));
    v
}

/// For each row of each matrix of a circuit, the sum of k times the column's weight.
struct RowSums<'a>(&'a [Entry], &'a [u32], &'a [F], usize);
impl Kernel for RowSums<'_> {
    type Out = Vec<F>;
    #[inline(always)]
    fn run<A: Arith>(self, a: A) -> Vec<F> {
        let RowSums(entries, at, weights, rows) = self;
        let mut out = Vec::with_capacity(rows);
        let mut i = 0;
        while i < entries.len() {
            let r = &entries[i];
            let mut s = Wide::default();
            let mut ones = F::ZERO;
            while i < entries.len() && (entries[i].m, entries[i].row) == (r.m, r.row) {
                let w = weights[at[i] as usize];
                if entries[i].k == K::ONE { ones += w } else { s.add(a.wide_k(w, entries[i].k)) }
                i += 1;
            }
            out.push(ones + s.get());
        }
        out
    }
}
/// For places p with values v: out[a(p)] += v b(p).
struct Scatter<'a, I: Iterator<Item = (usize, F, F)>>(I, &'a mut [F]);
impl<I: Iterator<Item = (usize, F, F)>> Kernel for Scatter<'_, I> {
    type Out = ();
    #[inline(always)]
    fn run<A: Arith>(self, a: A) {
        for (at, x, y) in self.0 {
            self.1[at] += a.f(x, y);
        }
    }
}
/// The sums of k x[row] over a circuit's entries, for each of its columns.
struct ColumnSums<'a>(&'a [Entry], &'a [u32], &'a [F], &'a [(u8, u32)], usize);
impl Kernel for ColumnSums<'_> {
    type Out = Vec<F>;
    #[inline(always)]
    fn run<A: Arith>(self, a: A) -> Vec<F> {
        let ColumnSums(entries, at, x, rows, columns) = self;
        let mut out = vec![F::ZERO; columns];
        let mut g = 0;
        for (e, c) in entries.iter().zip(at) {
            if rows[g] != (e.m, e.row) {
                g += 1;
            }
            out[*c as usize] += if e.k == K::ONE { x[g] } else { a.fk(x[g], e.k) };
        }
        out
    }
}

/// Proves the fold of the claims (section 9): what [`crate::verify::fold`] reads.
///
/// The table is sparse and every weight is a product, so the rounds run on short vectors: first over the
/// circuit and matrix numbers, then over the high and the low half of the rows, then of the columns.
pub fn prove_fold(table: &Table, states: &[&[K; 4]], claims: &[Claim<Native>]) -> Vec<u64> {
    let d = table.dims;
    let mut o = Out { t: Transcript::from_state([DOM_FOLD, 0, 0, 0]), words: vec![] };
    let mut w: Vec<K> = states.iter().flat_map(|s| s.iter().copied()).collect();
    w.extend(claims.iter().flat_map(|c| c.value));
    o.t.absorb_words(b'M', &w);
    let beta = o.t.challenge_f();
    let small = 1usize << (M_BITS + ID_BITS);
    let (rcut, ccut) = (d.rows.div_ceil(2).max(6), d.cols.div_ceil(2).max(6));
    let ids = 0..table.circuits();
    // for each circuit its matrices' rows that have entries
    let groups: Vec<Vec<(u8, u32)>> = par(ids.clone().collect(), |id| {
        let mut g: Vec<(u8, u32)> = table.circuit(id).iter().map(|e| (e.m, e.row)).collect();
        g.dedup();
        g
    });
    struct Part {
        row: (Vec<F>, Vec<F>),
        col: (Vec<F>, Vec<F>),
        /// Row sums for each circuit.
        inner: Vec<Vec<F>>,
        mid: Vec<F>,
        sums: Vec<F>,
    }
    let mut coefs = vec![F::ONE];
    while coefs.len() < claims.len() {
        coefs.push(coefs[coefs.len() - 1] * beta);
    }
    let mut parts: Vec<Part> = par(coefs.iter().enumerate().collect(), |(i, coef): (usize, &F)| {
        let c = &claims[i];
        let (row, col) = (halves(&c.row, d.rows, rcut), halves(&c.col, d.cols, ccut));
        let (m, id) = (factors(&c.m), factors(&c.id));
        let mid = id.iter().flat_map(|i| m.iter().map(move |m| *i * *m)).map(|x| x * *coef).collect();
        let mut sums = vec![F::ZERO; small];
        let inner = ids
            .clone()
            .map(|id| {
                let (cols, at) = table.columns(id);
                let mut weights = vec![F::ZERO; cols.len()];
                let it = cols.iter().enumerate().map(|(i, c)| (i, col.0[*c as usize & ((1 << ccut) - 1)], col.1[*c as usize >> ccut]));
                with(Scatter(it, &mut weights));
                let x = with(RowSums(table.circuit(id), at, &weights, groups[id].len()));
                let mut high = vec![F::ZERO; row.1.len() << M_BITS];
                let it = groups[id].iter().zip(&x).map(|((m, r), x)| ((*m as usize) << (d.rows - rcut) | *r as usize >> rcut, *x, row.0[*r as usize & ((1 << rcut) - 1)]));
                with(Scatter(it, &mut high));
                for (m, h) in high.chunks(row.1.len()).enumerate() {
                    sums[id << M_BITS | m] = with(Dot(h, &row.1));
                }
                x
            })
            .collect();
        Part { row, col, inner, mid, sums }
    });
    /// Rounds on the sum over the parts of <w, f>, to the end; the point in bit order.
    fn rounds(o: &mut Out, mut pairs: Vec<(&mut Vec<F>, Vec<F>)>) -> Vec<F> {
        let mut pt = vec![];
        while pairs[0].1.len() > 1 {
            let mut e = [F::ZERO; 2];
            for (w, f) in &pairs {
                let x = quad(w, f);
                e = [e[0] + x[0], e[1] + x[1]];
            }
            o.send(b'r', &e);
            let th = o.t.challenge_f();
            for (w, f) in &mut pairs {
                fold(w, th);
                fold(f, th);
            }
            pt.push(th);
        }
        pt.reverse();
        pt
    }
    let mid_point = rounds(&mut o, parts.iter_mut().map(|p| (&mut p.mid, std::mem::take(&mut p.sums))).collect());
    let mid_eq = eq_vector(&mid_point);
    // the rows: for each claim the sums over all circuits and matrices
    let by_row: Vec<Vec<F>> = par(parts.iter_mut().collect(), |p: &mut Part| {
        let mut s = vec![F::ZERO; 1 << d.rows];
        for (id, x) in std::mem::take(&mut p.inner).into_iter().enumerate() {
            with(Scatter(groups[id].iter().zip(&x).map(|((m, r), x)| (*r as usize, *x, mid_eq[id << M_BITS | *m as usize])), &mut s));
        }
        let c = p.mid[0];
        p.row.1.iter_mut().for_each(|x| *x = *x * c);
        s
    });
    let high: Vec<Vec<F>> = parts.iter().zip(&by_row).map(|(p, s)| par(s.chunks(1 << rcut).collect(), |s| with(Dot(s, &p.row.0)))).collect();
    let high_point = rounds(&mut o, parts.iter_mut().zip(high).map(|(p, f)| (&mut p.row.1, f)).collect());
    let e = eq_vector(&high_point);
    let low: Vec<Vec<F>> = par(by_row, |s| {
        let mut f = vec![F::ZERO; 1 << rcut];
        for (s, e) in s.chunks(1 << rcut).zip(&e) {
            with(AddTimes(&mut f, s, *e));
        }
        f
    });
    for p in &mut parts {
        let c = p.row.1[0];
        p.row.0.iter_mut().for_each(|x| *x = *x * c);
    }
    let low_point = rounds(&mut o, parts.iter_mut().zip(low).map(|(p, f)| (&mut p.row.0, f)).collect());
    let row_point = [low_point, high_point].concat();
    let er = eq_vector(&row_point);
    // the columns
    let by_column: Vec<Vec<F>> = par(ids.clone().collect(), |id| {
        let mut x = vec![F::ZERO; groups[id].len()];
        with(Scatter(groups[id].iter().enumerate().map(|(i, (m, r))| (i, mid_eq[id << M_BITS | *m as usize], er[*r as usize])), &mut x));
        let (cols, at) = table.columns(id);
        if cols.is_empty() { vec![] } else { with(ColumnSums(table.circuit(id), at, &x, &groups[id], cols.len())) }
    });
    let columns = || ids.clone().flat_map(|id| table.columns(id).0.iter().zip(&by_column[id])).map(|(c, x)| (*c as usize, *x));
    let high: Vec<Vec<F>> = par(parts.iter_mut().collect(), |p: &mut Part| {
        let c = p.row.0[0];
        p.col.1.iter_mut().for_each(|x| *x = *x * c);
        let mut f = vec![F::ZERO; p.col.1.len()];
        with(Scatter(columns().map(|(c, x)| (c >> ccut, x, p.col.0[c & ((1 << ccut) - 1)])), &mut f));
        f
    });
    let high_point = rounds(&mut o, parts.iter_mut().zip(high).map(|(p, f)| (&mut p.col.1, f)).collect());
    let e = eq_vector(&high_point);
    let mut f = vec![F::ZERO; 1 << ccut];
    with(Scatter(columns().map(|(c, x)| (c & ((1 << ccut) - 1), x, e[c >> ccut])), &mut f));
    let mut w = vec![F::ZERO; 1 << ccut];
    for p in &parts {
        with(AddTimes(&mut w, &p.col.0, p.col.1[0]));
    }
    quad_rounds(&mut o, ccut, b'r', &mut w, &mut f);
    o.put(&f);
    o.words
}

/// w += x y.
struct AddTimes<'a>(&'a mut [F], &'a [F], F);
impl Kernel for AddTimes<'_> {
    type Out = ();
    #[inline(always)]
    fn run<A: Arith>(self, a: A) {
        for (w, x) in self.0.iter_mut().zip(self.1) {
            *w += a.f(*x, self.2);
        }
    }
}

/// Whether z satisfies the glue and every hash block: what an honest prover makes sure of.
pub fn satisfied(sys: &System, tr: &Triple, glue: &[Entry], z: &[K]) -> bool {
    if z.len() != 1 << sys.log_len() || z[sys.base()] != K::ONE {
        return false;
    }
    let mut sides = vec![[K::ZERO; 17]; 1 << sys.log_c];
    for e in glue {
        sides[e.row as usize][e.m as usize] += e.k * z[e.col as usize];
    }
    sides.iter().all(|s| s[1..].chunks(2).fold(s[0], |x, ab| x + ab[0] * ab[1]) == K::ZERO)
        && z[..sys.base()].chunks(256).all(|b| tr.holds(&b.iter().map(|k| k.0).collect::<Vec<_>>()))
}
