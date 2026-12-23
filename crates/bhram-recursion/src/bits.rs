//! Bit constraints inside blocks, checked on the committed words: docs/RECURSION-SPEC.md, section 6.
//!
//! The table is 2^b blocks of 256 words. Bit (i, j) of a block is bit i of its word j. A *triple* gives,
//! for each constraint word j' < 256, three linear forms of the block's bits as XORs of shifted and masked
//! words; constraint (i, j') says bit i of A_j' AND bit i of B_j' equals bit i of C_j'. The same triple
//! holds in every block, and an all-zero block satisfies it.
//!
//! The protocol follows the narrow zero check of note 000012 (format page, section 3): the 64 bit
//! positions become one variable Z on the points omega(0..63) (univariate skip), the rest is a cubic
//! zero check over (j', u), and the linear claim on bits that remains becomes 64 claims on words by
//! squaring (ring switching), merged by two challenges. It leaves a linear claim on the words whose
//! weights are 64 product-form terms.
use crate::basis::omega;
use crate::field::{F, K};
use crate::pcs::Term;
use crate::transcript::Transcript;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    /// Source word within the block.
    pub word: u8,
    /// Left by this many places if positive, right if negative.
    pub shift: i8,
    pub mask: u64,
}

impl Op {
    fn apply(&self, w: u64) -> u64 {
        let s = if self.shift >= 0 { w << self.shift } else { w >> (-self.shift) };
        s & self.mask
    }
}

/// For each of the 256 constraint words: the forms A, B, C.
#[derive(Clone, Debug, Default)]
pub struct Triple {
    pub rows: Vec<[Vec<Op>; 3]>,
}

impl Triple {
    /// The three sides of constraint word j' of a block.
    pub fn sides(&self, block: &[u64], j: usize) -> [u64; 3] {
        let r = &self.rows[j];
        [0, 1, 2].map(|s| r[s].iter().fold(0, |x, o| x ^ o.apply(block[o.word as usize])))
    }
    pub fn holds(&self, block: &[u64]) -> bool {
        (0..256).all(|j| {
            let [a, b, c] = self.sides(block, j);
            a & b == c
        })
    }
    fn valid(&self) -> bool {
        self.rows.len() == 256 && self.rows.iter().flatten().flatten().all(|o| o.shift.unsigned_abs() < 64)
    }
}

fn sigma6(z: F) -> F {
    (0..6).fold(z, |s, _| s * s + s)
}

/// L_i(z) = sigma_6(z) / (z + omega(i)) for i < 64; for z among the points, the indicator.
fn lagrange(z: F) -> [F; 64] {
    let s = sigma6(z);
    std::array::from_fn(|i| {
        let d = z + F::from_k(omega(i as u64));
        match d.inv() {
            Some(inv) => s * inv,
            None => F::ONE,
        }
    })
}

/// Sum over the set bits i of w of table[i], by bytes.
struct ByteTables(Vec<[F; 256]>);
impl ByteTables {
    fn new(v: &[F; 64]) -> Self {
        ByteTables(
            (0..8)
                .map(|k| {
                    let mut t = [F::ZERO; 256];
                    for b in 1..256usize {
                        let low = b.trailing_zeros() as usize;
                        t[b] = t[b & (b - 1)] + v[8 * k + low];
                    }
                    t
                })
                .collect(),
        )
    }
    fn of(&self, w: u64) -> F {
        (0..8).fold(F::ZERO, |s, k| s + self.0[k][(w >> (8 * k)) as usize & 255])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub quotient: Vec<F>,
    pub zero: Vec<[F; 3]>,
    pub opened: [F; 3],
    pub fold: Vec<[F; 2]>,
    pub sums: Vec<F>,
}

fn absorb(t: &mut Transcript, label: u8, v: &[F]) {
    let w: Vec<K> = v.iter().flat_map(|x| x.0).collect();
    t.absorb_words(label, &w);
}

fn frob(x: F, n: u32) -> F {
    (0..n).fold(x, |s, _| s * s)
}

fn fold_vec(v: &mut Vec<F>, th: F) {
    let h = v.len() / 2;
    let n: Vec<F> = (0..h).map(|i| v[i] + th * (v[i] + v[i + h])).collect();
    *v = n;
}

fn cubic(claim: F, e: [F; 3], th: F) -> F {
    let e1 = claim + e[1] + e[2];
    e[0] + th * (e1 + th * (e[1] + th * e[2]))
}

fn quad(claim: F, e: [F; 2], th: F) -> F {
    let e1 = claim + e[1];
    e[0] + th * (e1 + th * e[1])
}

/// N(i', j) for the bits of a block: sum over constraints g = (i, j') of rt(g) (alpha A + alpha^2 B + C)[g, (i', j)],
/// with rt(i, j') = L_i(z) eq(ylo, j'). Returned as [i'][j].
fn weights(tr: &Triple, lz: &[F; 64], eqlo: &[F], alpha: F) -> Vec<[F; 256]> {
    let mut n = vec![[F::ZERO; 256]; 64];
    let coef = [alpha, alpha * alpha, F::ONE];
    for (jp, row) in tr.rows.iter().enumerate() {
        for (s, ops) in row.iter().enumerate() {
            let w = coef[s] * eqlo[jp];
            for o in ops {
                for i in 0..64i32 {
                    if o.mask >> i & 1 == 0 {
                        continue;
                    }
                    let src = i - o.shift as i32;
                    if (0..64).contains(&src) {
                        n[src as usize][o.word as usize] += w * lz[i as usize];
                    }
                }
            }
        }
    }
    n
}

/// N~(i, l) for i < 64.
fn weights_at(tr: &Triple, lz: &[F; 64], eqlo: &[F], alpha: F, l: &[F]) -> Vec<F> {
    let el = Term::eq(l).vector();
    weights(tr, lz, eqlo, alpha).iter().map(|row| row.iter().zip(&el).fold(F::ZERO, |s, (a, b)| s + *a * *b)).collect()
}

/// The linear claim left: value and terms over b + 8 variables (word index low, block high).
pub struct Claim {
    pub value: F,
    pub terms: Vec<Term>,
}

fn word_claim(sums: &[F], l: &[F], yhi: &[F], t: &mut Transcript) -> Claim {
    let vs = t.challenge_f();
    let vs2 = t.challenge_f();
    let mut value = F::ZERO;
    let mut terms = vec![];
    for n in 0..64u32 {
        let sg = frob(if n < 32 { vs } else { vs2 }, n);
        let inner = sums.iter().enumerate().fold(F::ZERO, |s, (i, x)| s + frob(*x, n).scale(K(1 << i)));
        value += sg * inner;
        let pt: Vec<F> = l.iter().chain(yhi).map(|x| frob(*x, n)).collect();
        let mut tm = Term::eq(&pt);
        tm.coef = sg;
        terms.push(tm);
    }
    Claim { value, terms }
}

/// The extension at y (bit order) of eq(r, .) times the indicator of the hash region (1 unless the top
/// `store` bits are all 1): prod_low e_b (prod_top e_b + prod_top r_b y_b), with e_b = 1 + r_b + y_b.
pub fn eq_region(r: &[F], y: &[F], store: u32) -> F {
    let cut = y.len() - store as usize;
    let e = |b: usize| F::ONE + r[b] + y[b];
    let low = (0..cut).fold(F::ONE, |s, b| s * e(b));
    if store == 0 {
        return low;
    }
    let top = (cut..y.len()).fold(F::ONE, |s, b| s * e(b));
    let ones = (cut..y.len()).fold(F::ONE, |s, b| s * r[b] * y[b]);
    low * (top + ones)
}

/// Proves that every block of the hash region of `table` (2^b blocks; the region is all blocks but the
/// last 2^-store part) satisfies `tr`; the table's root is already in `t`.
pub fn prove(tr: &Triple, table: &[K], store: u32, t: &mut Transcript) -> (Proof, Claim) {
    assert!(tr.valid() && table.len() % 256 == 0 && (table.len() / 256).is_power_of_two());
    let blocks = table.len() / 256;
    let b = blocks.trailing_zeros();
    let words: Vec<u64> = table.iter().map(|k| k.0).collect();
    let nv = (b + 8) as usize;
    let r: Vec<F> = (0..nv).map(|_| t.challenge_f()).collect();
    // sides of every constraint word: y = j' + 256 u
    let mut sides = vec![[0u64; 3]; table.len()];
    for u in 0..blocks {
        let blk = &words[256 * u..256 * u + 256];
        for j in 0..256 {
            sides[256 * u + j] = tr.sides(blk, j);
        }
    }
    let mut er = Term::eq(&r).vector();
    if store > 0 {
        // zero on the last 2^-store part, which holds the glue's words
        let from = er.len() - (er.len() >> store);
        er[from..].iter_mut().for_each(|x| *x = F::ZERO);
    }
    // P at omega(64 + k), k < 63, divided by sigma_6 there, then interpolated in the monomial basis.
    let pts: Vec<F> = (0..63).map(|k| F::from_k(omega(64 + k))).collect();
    let mut qv = vec![];
    for &zk in &pts {
        let tb = ByteTables::new(&lagrange(zk));
        let mut p = F::ZERO;
        for (y, s) in sides.iter().enumerate() {
            let (a, bb, c) = (tb.of(s[0]), tb.of(s[1]), tb.of(s[2]));
            p += er[y] * (a * bb + c);
        }
        qv.push(p * sigma6(zk).inv().expect("sigma_6 is not zero off the first 64 points"));
    }
    let quotient = interpolate(&pts, &qv);
    absorb(t, b'q', &quotient);
    let z = t.challenge_f();
    let mut claim = sigma6(z) * horner(&quotient, z);
    let lz = lagrange(z);
    let tb = ByteTables::new(&lz);
    let mut av: Vec<F> = sides.iter().map(|s| tb.of(s[0])).collect();
    let mut bv: Vec<F> = sides.iter().map(|s| tb.of(s[1])).collect();
    let mut cv: Vec<F> = sides.iter().map(|s| tb.of(s[2])).collect();
    let mut e = er;
    let mut zero = vec![];
    let mut ys = vec![];
    for _ in 0..nv {
        let h = e.len() / 2;
        let (mut e0, mut e2, mut e3) = (F::ZERO, F::ZERO, F::ZERO);
        for i in 0..h {
            let (q0, q1) = (e[i], e[i] + e[i + h]);
            let (a0, a1) = (av[i], av[i] + av[i + h]);
            let (b0, b1) = (bv[i], bv[i] + bv[i + h]);
            let (c0, c1) = (cv[i], cv[i] + cv[i + h]);
            let p0 = a0 * b0 + c0;
            let p1 = a0 * b1 + a1 * b0 + c1;
            let p2 = a1 * b1;
            e0 += q0 * p0;
            e2 += q0 * p2 + q1 * p1;
            e3 += q1 * p2;
        }
        let rr = [e0, e2, e3];
        absorb(t, b'z', &rr);
        let th = t.challenge_f();
        claim = cubic(claim, rr, th);
        for v in [&mut e, &mut av, &mut bv, &mut cv] {
            fold_vec(v, th);
        }
        zero.push(rr);
        ys.push(th);
    }
    ys.reverse();
    let opened = [av[0], bv[0], cv[0]];
    debug_assert_eq!(claim, e[0] * (opened[0] * opened[1] + opened[2]));
    absorb(t, b'o', &opened);
    let alpha = t.challenge_f();
    claim = alpha * opened[0] + alpha * alpha * opened[1] + opened[2];
    let (ylo, yhi) = ys.split_at(8);
    let eqlo = Term::eq(ylo).vector();
    let eu = Term::eq(yhi).vector();
    let n = weights(tr, &lz, &eqlo, alpha);
    // S_i(j) = sum_u eu[u] bit_i(W[u, j])
    let mut s: Vec<Vec<F>> = vec![vec![F::ZERO; 256]; 64];
    for j in 0..256 {
        let mut tabs = vec![[F::ZERO; 256]; 8];
        for u in 0..blocks {
            let w = words[256 * u + j];
            for (k, tk) in tabs.iter_mut().enumerate() {
                tk[(w >> (8 * k)) as usize & 255] += eu[u];
            }
        }
        for (k, tk) in tabs.iter().enumerate() {
            for (byte, val) in tk.iter().enumerate() {
                for bit in 0..8 {
                    if byte >> bit & 1 == 1 {
                        s[8 * k + bit][j] += *val;
                    }
                }
            }
        }
    }
    let mut nn: Vec<Vec<F>> = n.iter().map(|r| r.to_vec()).collect();
    let mut fold = vec![];
    let mut ls = vec![];
    for _ in 0..8 {
        let (mut e0, mut e2) = (F::ZERO, F::ZERO);
        for i in 0..64 {
            let h = nn[i].len() / 2;
            for x in 0..h {
                e0 += nn[i][x] * s[i][x];
                e2 += (nn[i][x] + nn[i][x + h]) * (s[i][x] + s[i][x + h]);
            }
        }
        let ee = [e0, e2];
        absorb(t, b'j', &ee);
        let th = t.challenge_f();
        claim = quad(claim, ee, th);
        for i in 0..64 {
            fold_vec(&mut nn[i], th);
            fold_vec(&mut s[i], th);
        }
        fold.push(ee);
        ls.push(th);
    }
    ls.reverse();
    let sums: Vec<F> = s.iter().map(|v| v[0]).collect();
    debug_assert_eq!(claim, (0..64).fold(F::ZERO, |a, i| a + nn[i][0] * sums[i]));
    absorb(t, b's', &sums);
    let c = word_claim(&sums, &ls, yhi, t);
    (Proof { quotient, zero, opened, fold, sums }, c)
}

fn horner(c: &[F], z: F) -> F {
    c.iter().rev().fold(F::ZERO, |s, x| s * z + *x)
}

/// Monomial coefficients of the polynomial of degree < n through (x_k, v_k).
fn interpolate(x: &[F], v: &[F]) -> Vec<F> {
    let n = x.len();
    let mut out = vec![F::ZERO; n];
    for k in 0..n {
        // basis polynomial prod_{m != k} (X + x_m) / (x_k + x_m)
        let mut poly = vec![F::ONE];
        let mut den = F::ONE;
        for m in 0..n {
            if m == k {
                continue;
            }
            let mut np = vec![F::ZERO; poly.len() + 1];
            for (d, c) in poly.iter().enumerate() {
                np[d + 1] += *c;
                np[d] += *c * x[m];
            }
            poly = np;
            den = den * (x[k] + x[m]);
        }
        let f = v[k] * den.inv().expect("distinct points");
        for (o, c) in out.iter_mut().zip(&poly) {
            *o += f * *c;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Shape,
    Point,
    ZeroCheck,
    Sums,
}

/// The verifier's side: returns the linear claim on the words, or why it refuses.
pub fn verify(tr: &Triple, b: u32, store: u32, t: &mut Transcript, p: &Proof) -> Result<Claim, Refused> {
    let nv = (b + 8) as usize;
    if !tr.valid() || store > b || p.quotient.len() != 63 || p.zero.len() != nv || p.fold.len() != 8 || p.sums.len() != 64 {
        return Err(Refused::Shape);
    }
    let r: Vec<F> = (0..nv).map(|_| t.challenge_f()).collect();
    absorb(t, b'q', &p.quotient);
    let z = t.challenge_f();
    if sigma6(z) == F::ZERO {
        return Err(Refused::Point);
    }
    let mut claim = sigma6(z) * horner(&p.quotient, z);
    let mut ys = vec![];
    for &rr in &p.zero {
        absorb(t, b'z', &rr);
        let th = t.challenge_f();
        claim = cubic(claim, rr, th);
        ys.push(th);
    }
    ys.reverse();
    let [a, bb, c] = p.opened;
    if claim != eq_region(&r, &ys, store) * (a * bb + c) {
        return Err(Refused::ZeroCheck);
    }
    absorb(t, b'o', &p.opened);
    let alpha = t.challenge_f();
    claim = alpha * a + alpha * alpha * bb + c;
    let mut ls = vec![];
    for &ee in &p.fold {
        absorb(t, b'j', &ee);
        let th = t.challenge_f();
        claim = quad(claim, ee, th);
        ls.push(th);
    }
    ls.reverse();
    let (ylo, yhi) = ys.split_at(8);
    let lz = lagrange(z);
    let nl = weights_at(tr, &lz, &Term::eq(ylo).vector(), alpha, &ls);
    if claim != nl.iter().zip(&p.sums).fold(F::ZERO, |s, (n, x)| s + *n * *x) {
        return Err(Refused::Sums);
    }
    absorb(t, b's', &p.sums);
    Ok(word_claim(&p.sums, &ls, yhi, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcs::{self, Level, Shape};

    /// Word 2 = word 0 AND word 1 (all bits); word 3 = word 0 rotated left by 5 within 64 bits XOR word 1.
    fn toy() -> Triple {
        let mut rows: Vec<[Vec<Op>; 3]> = (0..256).map(|_| [vec![], vec![], vec![]]).collect();
        let all = u64::MAX;
        rows[0] = [vec![Op { word: 0, shift: 0, mask: all }], vec![Op { word: 1, shift: 0, mask: all }], vec![Op { word: 2, shift: 0, mask: all }]];
        // 1 * (rotl(w0, 5) ^ w1 ^ w3) = 0, with "1" as the AND-identity: A = the form, B = all ones is not
        // linear; instead A = form, B = form, C = 0 (x * x = x for bits, so x = 0).
        let form = vec![
            Op { word: 0, shift: 5, mask: all << 5 },
            Op { word: 0, shift: -59, mask: (1 << 5) - 1 },
            Op { word: 1, shift: 0, mask: all },
            Op { word: 3, shift: 0, mask: all },
        ];
        rows[1] = [form.clone(), form, vec![]];
        Triple { rows }
    }
    fn table(blocks: usize, seed: u64) -> Vec<K> {
        let mut x = seed | 1;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut t = vec![];
        for _ in 0..blocks {
            let mut blk = vec![0u64; 256];
            blk[0] = next();
            blk[1] = next();
            blk[2] = blk[0] & blk[1];
            blk[3] = blk[0].rotate_left(5) ^ blk[1];
            for w in blk.iter_mut().skip(4) {
                *w = next();
            }
            t.extend(blk.into_iter().map(K));
        }
        t
    }

    #[test]
    fn lagrange_is_the_indicator_on_the_points() {
        for i in [0u64, 7, 63] {
            let l = lagrange(F::from_k(omega(i)));
            assert!((0..64).all(|k| l[k] == if k as u64 == i { F::ONE } else { F::ZERO }));
        }
        let x: Vec<F> = (0..5).map(|k| F::from_k(omega(100 + k))).collect();
        let v: Vec<F> = (0..5).map(|k| F::from_k(K(k * 11 + 3))).collect();
        let c = interpolate(&x, &v);
        assert!((0..5).all(|k| horner(&c, x[k]) == v[k]));
    }

    #[test]
    fn blocks_are_proved_with_the_table_and_a_broken_bit_is_refused() {
        let tr = toy();
        let tb = table(4, 3);
        assert!((0..4).all(|u| tr.holds(&tb[256 * u..256 * u + 256].iter().map(|k| k.0).collect::<Vec<_>>())));
        let shape = Shape { log_len: 10, levels: vec![Level { kappa: 3, strata: 5, queries: 20, grind: 2 }] };
        let run = |tb: Vec<K>| -> bool {
            let mut t = Transcript::new("b", b"");
            let com = pcs::commit_table(&shape, tb.clone(), &[1; 32]);
            t.absorb(b'R', &com.root);
            let (bp, cl) = prove(&tr, &tb, 0, &mut t);
            let (pp, _) = pcs::open(&shape, com, &cl.terms, None, cl.value, &mut t, &[1; 32]);
            let mut v = Transcript::new("b", b"");
            v.absorb(b'R', &pp.root);
            match verify(&tr, 2, 0, &mut v, &bp) {
                Ok(c) => pcs::check(&shape, &c.terms, &|_: &[F]| F::ZERO, c.value, &mut v, &pp).is_ok(),
                Err(_) => false,
            }
        };
        assert!(run(tb.clone()));
        // one bit of the AND word wrong in block 2: the honest prover's proof must be refused
        let mut bad = tb.clone();
        bad[256 * 2 + 2].0 ^= 1 << 17;
        assert!(!run(bad));
        // one bit of the rotated word wrong in block 3
        let mut bad = tb;
        bad[256 * 3 + 3].0 ^= 1 << 2;
        assert!(!run(bad));
    }
}
