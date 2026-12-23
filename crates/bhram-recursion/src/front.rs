//! Product constraints over words (the glue): docs/RECURSION-SPEC.md, section 5.
//!
//! A circuit has a witness of 2^m words z with z[base] = 1 and z[base+1..=base+public] the public words,
//! and 2^c constraints `sum_{i<P} (A_i z)_g (B_i z)_g = (C z)_g` over K, with sparse matrices and P <= 8
//! pairs (one product, or a sum of up to eight). XOR is addition, so bits held in words are added and
//! multiplied as K elements.
//!
//! The proof: commit z; draw tau; a cubic zero check of sum_g eq(tau, g)(sum_i a_ig b_ig + c_g), which
//! leaves eq(tau, rho)(sum_i a'_i b'_i + c') at a point rho; the prover sends the a'_i, b'_i, c'; with
//! alpha the claim becomes sum_i (alpha^(2i+1) a'_i + alpha^(2i+2) b'_i) + c' = <Gamma, z>, Gamma =
//! eq(rho, .)^T (sum_i (alpha^(2i+1) A_i + alpha^(2i+2) B_i) + C), plus mu^(i+1) z[base+i] for the public
//! words. The table's proof binds all variables; the verifier evaluates Gamma at the end itself (the
//! recursion defers it to the accumulator).
use crate::field::{F, K};
use crate::pcs::{self, Shape, Term};
use crate::transcript::Transcript;

pub type Matrix = Vec<(u32, u32, K)>;

#[derive(Clone, Debug, Default)]
pub struct Circuit {
    pub log_len: u32,
    pub log_constraints: u32,
    pub public: usize,
    /// Index of the constant word 1; the public words follow it.
    pub base: u32,
    /// (constraint, word, coefficient) for A_i and B_i, i < pairs, and for C.
    pub a: Vec<Matrix>,
    pub b: Vec<Matrix>,
    pub c: Matrix,
}

fn rows(m: &[(u32, u32, K)], z: &[K], n: usize) -> Vec<K> {
    let mut out = vec![K::ZERO; n];
    for &(g, y, k) in m {
        out[g as usize] += k * z[y as usize];
    }
    out
}

impl Circuit {
    pub fn pairs(&self) -> usize {
        self.a.len()
    }
    fn valid(&self) -> bool {
        self.a.len() == self.b.len() && (1..=8).contains(&self.a.len())
    }
    /// (A_i z), (B_i z) for each pair, and C z, one entry per constraint.
    pub fn sides(&self, z: &[K]) -> (Vec<Vec<K>>, Vec<Vec<K>>, Vec<K>) {
        let n = 1usize << self.log_constraints;
        (
            self.a.iter().map(|m| rows(m, z, n)).collect(),
            self.b.iter().map(|m| rows(m, z, n)).collect(),
            rows(&self.c, z, n),
        )
    }
    pub fn satisfied(&self, z: &[K]) -> bool {
        self.valid() && z.len() == 1 << self.log_len && z[self.base as usize] == K::ONE && {
            let (a, b, c) = self.sides(z);
            (0..c.len()).all(|g| (0..a.len()).fold(K::ZERO, |s, i| s + a[i][g] * b[i][g]) == c[g])
        }
    }
    /// The coefficient of each matrix in Gamma: A_i, B_i in order, then C.
    fn coefs(&self, alpha: F) -> Vec<F> {
        let mut out = vec![];
        let mut p = alpha;
        for _ in 0..2 * self.pairs() {
            out.push(p);
            p = p * alpha;
        }
        out.push(F::ONE);
        out
    }
    fn matrices(&self) -> Vec<&Matrix> {
        let mut m: Vec<&Matrix> = vec![];
        for i in 0..self.pairs() {
            m.push(&self.a[i]);
            m.push(&self.b[i]);
        }
        m.push(&self.c);
        m
    }
    /// Gamma~(pt): sum over entries of eq(rho, g) coefficient k eq(pt, y).
    pub fn gamma_at(&self, rho: &[F], alpha: F, pt: &[F]) -> F {
        let er = Term::eq(rho).vector();
        let ep = Term::eq(pt).vector();
        let mut s = F::ZERO;
        for (m, w) in self.matrices().into_iter().zip(self.coefs(alpha)) {
            for &(g, y, k) in m {
                s += w * (er[g as usize] * ep[y as usize]).scale(k);
            }
        }
        s
    }
    pub fn gamma(&self, rho: &[F], alpha: F) -> Vec<F> {
        let er = Term::eq(rho).vector();
        let mut v = vec![F::ZERO; 1 << self.log_len];
        for (m, w) in self.matrices().into_iter().zip(self.coefs(alpha)) {
            for &(g, y, k) in m {
                v[y as usize] += w * er[g as usize].scale(k);
            }
        }
        v
    }
    /// The linear value sum of coefficient times opened value.
    pub fn linear(&self, opened: &[F], alpha: F) -> F {
        opened.iter().zip(self.coefs(alpha)).fold(F::ZERO, |s, (o, w)| s + *o * w)
    }
    /// mu^(i+1) at word base + i, i <= public (word base is the constant 1).
    pub fn public_terms(&self, mu: F) -> Vec<Term> {
        let mut out = vec![];
        let mut w = mu;
        for i in 0..=self.public {
            let at = self.base as usize + i;
            out.push(Term {
                coef: w,
                factors: (0..self.log_len).map(|b| if at >> b & 1 == 1 { (F::ZERO, F::ONE) } else { (F::ONE, F::ONE) }).collect(),
            });
            w = w * mu;
        }
        out
    }
    /// sum of mu^(i+1) times the constant and the public words.
    pub fn public_value(&self, publics: &[K], mu: F) -> F {
        let mut v = F::ZERO;
        let mut w = mu;
        for p in std::iter::once(&K::ONE).chain(publics) {
            v += w.scale(*p);
            w = w * mu;
        }
        v
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub root: crate::merkle::Digest,
    /// (e0, e2, e3) of each cubic round
    pub zero: Vec<[F; 3]>,
    pub opened: Vec<F>,
    pub table: pcs::Proof,
}

fn absorb(t: &mut Transcript, label: u8, v: &[F]) {
    let w: Vec<K> = v.iter().flat_map(|x| x.0).collect();
    t.absorb_words(label, &w);
}

fn challenges(t: &mut Transcript, n: u32) -> Vec<F> {
    (0..n).map(|_| t.challenge_f()).collect()
}

fn fold(v: &mut Vec<F>, th: F) {
    let h = v.len() / 2;
    let nv: Vec<F> = (0..h).map(|i| v[i] + th * (v[i] + v[i + h])).collect();
    *v = nv;
}

/// g(th) of e0 + e1 X + e2 X^2 + e3 X^3 with g(0) + g(1) = claim.
pub(crate) fn cubic(claim: F, e: [F; 3], th: F) -> F {
    let e1 = claim + e[1] + e[2];
    e[0] + th * (e1 + th * (e[1] + th * e[2]))
}

/// The zero check after the root: returns the rounds, the opened values (a'_0, b'_0, a'_1, ..., c') and
/// the point rho (bit order). Absorbs the opened values.
pub(crate) fn zero_prove(c: &Circuit, z: &[K], t: &mut Transcript) -> (Vec<[F; 3]>, Vec<F>, Vec<F>) {
    let tau = challenges(t, c.log_constraints);
    let (a, b, cc) = c.sides(z);
    let up = |v: Vec<K>| -> Vec<F> { v.into_iter().map(F::from_k).collect() };
    let mut a: Vec<Vec<F>> = a.into_iter().map(up).collect();
    let mut b: Vec<Vec<F>> = b.into_iter().map(up).collect();
    let mut cc = up(cc);
    let mut e = Term::eq(&tau).vector();
    let mut claim = F::ZERO;
    let mut zero = vec![];
    let mut rho = vec![];
    for _ in 0..c.log_constraints {
        let h = e.len() / 2;
        let (mut e0, mut e2, mut e3) = (F::ZERO, F::ZERO, F::ZERO);
        for x in 0..h {
            let (q0, q1) = (e[x], e[x] + e[x + h]);
            let (mut p0, mut p1, mut p2) = (cc[x], cc[x] + cc[x + h], F::ZERO);
            for i in 0..a.len() {
                let (a0, a1) = (a[i][x], a[i][x] + a[i][x + h]);
                let (b0, b1) = (b[i][x], b[i][x] + b[i][x + h]);
                p0 += a0 * b0;
                p1 += a0 * b1 + a1 * b0;
                p2 += a1 * b1;
            }
            e0 += q0 * p0;
            e2 += q0 * p2 + q1 * p1;
            e3 += q1 * p2;
        }
        let r = [e0, e2, e3];
        absorb(t, b'z', &r);
        let th = t.challenge_f();
        claim = cubic(claim, r, th);
        fold(&mut e, th);
        fold(&mut cc, th);
        for v in a.iter_mut().chain(b.iter_mut()) {
            fold(v, th);
        }
        zero.push(r);
        rho.push(th);
    }
    rho.reverse();
    let mut opened = vec![];
    for i in 0..a.len() {
        opened.push(a[i][0]);
        opened.push(b[i][0]);
    }
    opened.push(cc[0]);
    debug_assert_eq!(claim, e[0] * products(&opened));
    absorb(t, b'o', &opened);
    (zero, opened, rho)
}

/// sum_i a'_i b'_i + c'.
fn products(o: &[F]) -> F {
    let n = (o.len() - 1) / 2;
    (0..n).fold(o[2 * n], |s, i| s + o[2 * i] * o[2 * i + 1])
}

/// The verifier's side of [`zero_prove`]: the point rho, or a refusal.
pub(crate) fn zero_verify(c: &Circuit, t: &mut Transcript, zero: &[[F; 3]], opened: &[F]) -> Result<Vec<F>, Refused> {
    if !c.valid() || zero.len() != c.log_constraints as usize || opened.len() != 2 * c.pairs() + 1 {
        return Err(Refused::Shape);
    }
    let tau = challenges(t, c.log_constraints);
    let mut claim = F::ZERO;
    let mut rho = vec![];
    for &r in zero {
        absorb(t, b'z', &r);
        let th = t.challenge_f();
        claim = cubic(claim, r, th);
        rho.push(th);
    }
    rho.reverse();
    if claim != Term::eq(&tau).at(&rho) * products(opened) {
        return Err(Refused::ZeroCheck);
    }
    absorb(t, b'o', opened);
    Ok(rho)
}

pub fn prove(c: &Circuit, shape: &Shape, z: Vec<K>, t: &mut Transcript, seed: &[u8; 32]) -> Proof {
    assert!(c.satisfied(&z) && shape.log_len == c.log_len);
    let base = c.base as usize;
    let publics: Vec<K> = z[base + 1..=base + c.public].to_vec();
    let com = pcs::commit_table(shape, z.clone(), seed);
    let root = com.root;
    t.absorb(b'R', &root);
    let (zero, opened, rho) = zero_prove(c, &z, t);
    let alpha = t.challenge_f();
    let mu = t.challenge_f();
    let gamma = c.gamma(&rho, alpha);
    let terms = c.public_terms(mu);
    let lin = c.linear(&opened, alpha) + c.public_value(&publics, mu);
    let (table, _) = pcs::open(shape, com, &terms, Some(gamma), lin, t, seed);
    Proof { root, zero, opened, table }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Shape,
    ZeroCheck,
    Table(pcs::Refused),
}

/// `publics` are the words base+1..=base+public.
pub fn verify(c: &Circuit, shape: &Shape, publics: &[K], t: &mut Transcript, p: &Proof) -> Result<(), Refused> {
    if shape.log_len != c.log_len || publics.len() != c.public || p.table.root != p.root {
        return Err(Refused::Shape);
    }
    t.absorb(b'R', &p.root);
    let rho = zero_verify(c, t, &p.zero, &p.opened)?;
    let alpha = t.challenge_f();
    let mu = t.challenge_f();
    let terms = c.public_terms(mu);
    let lin = c.linear(&p.opened, alpha) + c.public_value(publics, mu);
    pcs::check(shape, &terms, &|pt: &[F]| c.gamma_at(&rho, alpha, pt), lin, t, &p.table).map_err(Refused::Table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcs::Level;

    /// words: 0:1, 1:x (public), 2:out (public), 3:x^2, 4:x^3; out = x^3 + x + 5; row 3 is a sum of two
    /// products: x * x + x^2 * 1 = 0.
    fn cubic_circuit() -> Circuit {
        let one = K::ONE;
        Circuit {
            log_len: 8,
            log_constraints: 2,
            public: 2,
            base: 0,
            a: vec![vec![(0, 1, one), (1, 3, one), (2, 4, one), (2, 1, one), (2, 0, K(5)), (3, 1, one)], vec![(3, 3, one)]],
            b: vec![vec![(0, 1, one), (1, 1, one), (2, 0, one), (3, 1, one)], vec![(3, 0, one)]],
            c: vec![(0, 3, one), (1, 4, one), (2, 2, one)],
        }
    }
    fn shape() -> Shape {
        Shape { log_len: 8, levels: vec![Level { kappa: 3, strata: 3, queries: 24, grind: 2 }] }
    }
    fn witness(x: K) -> Vec<K> {
        let mut z = vec![K::ZERO; 256];
        let x2 = x * x;
        let x3 = x2 * x;
        z[0] = K::ONE;
        z[1] = x;
        z[2] = x3 + x + K(5);
        z[3] = x2;
        z[4] = x3;
        for (i, v) in z.iter_mut().enumerate().skip(5) {
            *v = K(i as u64 * 77);
        }
        z
    }

    #[test]
    fn a_circuit_is_proved_and_lies_are_refused() {
        let c = cubic_circuit();
        let z = witness(K(3));
        assert!(c.satisfied(&z));
        let pubs = [z[1], z[2]];
        let p = prove(&c, &shape(), z.clone(), &mut Transcript::new("c", b""), &[4; 32]);
        assert_eq!(verify(&c, &shape(), &pubs, &mut Transcript::new("c", b""), &p), Ok(()));
        assert!(verify(&c, &shape(), &[z[1], z[2] + K::ONE], &mut Transcript::new("c", b""), &p).is_err());
        let mut d = p.clone();
        d.opened[0] += F::ONE;
        assert!(verify(&c, &shape(), &pubs, &mut Transcript::new("c", b""), &d).is_err());
        let mut d = p.clone();
        d.zero[1][2] += F::ONE;
        assert!(verify(&c, &shape(), &pubs, &mut Transcript::new("c", b""), &d).is_err());
    }

    #[test]
    fn the_circuit_refuses_a_wrong_witness() {
        let c = cubic_circuit();
        let mut z = witness(K(3));
        z[4] += K::ONE;
        assert!(!c.satisfied(&z));
        let mut z = witness(K(3));
        z[3] += K::ONE;
        assert!(!c.satisfied(&z));
    }
}
