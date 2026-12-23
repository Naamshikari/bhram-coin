//! Product constraints over words, and the proof of one circuit: docs/RECURSION-SPEC.md, section 5.
//!
//! A circuit has a witness of 2^m words z with z[0] = 1 and z[1..=public] the public words, and 2^c
//! constraints (A z)_g (B z)_g = (C z)_g over K, with sparse A, B, C. (XOR is addition, so bits held in
//! words are added and multiplied as K elements.)
//!
//! The proof: commit z; draw tau; a zero check (c cubic sum rounds) of sum_g eq(tau, g) (a_g b_g + c_g),
//! which leaves the claim eq(tau, rho) (a' b' + c') at a point rho; the prover sends a', b', c'; with
//! alpha the claim becomes a' + alpha b' + alpha^2 c' = <Gamma, z>, Gamma = eq(rho, .)^T (A + alpha B +
//! alpha^2 C), plus mu^(i+1) z[i] for the public words. The table's proof binds all variables; the
//! verifier evaluates Gamma at the end itself (the recursion will take it as a hint and defer it).
use crate::field::{F, K};
use crate::pcs::{self, Shape, Term};
use crate::transcript::Transcript;

#[derive(Clone, Debug, Default)]
pub struct Circuit {
    pub log_len: u32,
    pub log_constraints: u32,
    pub public: usize,
    /// (constraint, word, coefficient), for A, B and C.
    pub a: Vec<(u32, u32, K)>,
    pub b: Vec<(u32, u32, K)>,
    pub c: Vec<(u32, u32, K)>,
}

impl Circuit {
    fn rows(m: &[(u32, u32, K)], z: &[K], n: usize) -> Vec<K> {
        let mut out = vec![K::ZERO; n];
        for &(g, y, k) in m {
            out[g as usize] += k * z[y as usize];
        }
        out
    }
    /// The products (A z, B z, C z), one entry per constraint.
    pub fn sides(&self, z: &[K]) -> [Vec<K>; 3] {
        let n = 1usize << self.log_constraints;
        [Self::rows(&self.a, z, n), Self::rows(&self.b, z, n), Self::rows(&self.c, z, n)]
    }
    pub fn satisfied(&self, z: &[K]) -> bool {
        z.len() == 1 << self.log_len && z[0] == K::ONE && {
            let [a, b, c] = self.sides(z);
            a.iter().zip(&b).zip(&c).all(|((a, b), c)| *a * *b == *c)
        }
    }
    /// sum over entries of eq(rho, g) * (coefficient) * eq(pt, y), for the combination (1, alpha, alpha^2).
    fn gamma_at(&self, rho: &[F], alpha: F, pt: &[F]) -> F {
        let er = pcs::Term::eq(rho).vector();
        let ep = pcs::Term::eq(pt).vector();
        let mut s = F::ZERO;
        for (m, w) in [(&self.a, F::ONE), (&self.b, alpha), (&self.c, alpha * alpha)] {
            for &(g, y, k) in m {
                s += w * (er[g as usize] * ep[y as usize]).scale(k);
            }
        }
        s
    }
    fn gamma(&self, rho: &[F], alpha: F) -> Vec<F> {
        let er = pcs::Term::eq(rho).vector();
        let mut v = vec![F::ZERO; 1 << self.log_len];
        for (m, w) in [(&self.a, F::ONE), (&self.b, alpha), (&self.c, alpha * alpha)] {
            for &(g, y, k) in m {
                v[y as usize] += w * er[g as usize].scale(k);
            }
        }
        v
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub root: crate::merkle::Digest,
    /// (e0, e2, e3) of each cubic round
    pub zero: Vec<[F; 3]>,
    pub opened: [F; 3],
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
fn cubic(claim: F, e: [F; 3], th: F) -> F {
    let e1 = claim + e[1] + e[2];
    e[0] + th * (e1 + th * (e[1] + th * e[2]))
}

/// The public words as terms: mu^(i+1) at word i, i < public + 1 (word 0 is the constant 1).
fn public_terms(m: u32, n: usize, mu: F) -> Vec<Term> {
    let mut out = vec![];
    let mut w = mu;
    for i in 0..n {
        out.push(Term {
            coef: w,
            factors: (0..m).map(|b| if i >> b & 1 == 1 { (F::ZERO, F::ONE) } else { (F::ONE, F::ONE) }).collect(),
        });
        w = w * mu;
    }
    out
}

/// The zero check of the product constraints, after the root: returns the rounds, the opened (a', b', c')
/// and the point rho (bit order). Absorbs the opened values.
pub(crate) fn zero_prove(c: &Circuit, z: &[K], t: &mut Transcript) -> (Vec<[F; 3]>, [F; 3], Vec<F>) {
    let tau = challenges(t, c.log_constraints);
    let [a, b, cc] = c.sides(&z);
    let up = |v: Vec<K>| -> Vec<F> { v.into_iter().map(F::from_k).collect() };
    let (mut a, mut b, mut cc) = (up(a), up(b), up(cc));
    let mut e = Term::eq(&tau).vector();
    let mut claim = F::ZERO;
    let mut zero = vec![];
    let mut rho = vec![];
    for _ in 0..c.log_constraints {
        let h = e.len() / 2;
        // g(X) = sum eq(X) (a(X) b(X) + c(X)); evaluate at 0, 1, x, x+1 ... use coefficients directly
        let (mut e0, mut e2, mut e3) = (F::ZERO, F::ZERO, F::ZERO);
        for i in 0..h {
            let (q0, q1) = (e[i], e[i] + e[i + h]);
            let (a0, a1) = (a[i], a[i] + a[i + h]);
            let (b0, b1) = (b[i], b[i] + b[i + h]);
            let (c0, c1) = (cc[i], cc[i] + cc[i + h]);
            // (q0 + q1 X)((a0 + a1 X)(b0 + b1 X) + c0 + c1 X)
            let p0 = a0 * b0 + c0;
            let p1 = a0 * b1 + a1 * b0 + c1;
            let p2 = a1 * b1;
            e0 += q0 * p0;
            e2 += q0 * p2 + q1 * p1;
            e3 += q1 * p2;
        }
        let r = [e0, e2, e3];
        absorb(t, b'z', &r);
        let th = t.challenge_f();
        claim = cubic(claim, r, th);
        for v in [&mut e, &mut a, &mut b, &mut cc] {
            fold(v, th);
        }
        zero.push(r);
        rho.push(th);
    }
    rho.reverse();
    let opened = [a[0], b[0], cc[0]];
    debug_assert_eq!(claim, e[0] * (a[0] * b[0] + cc[0]));
    absorb(t, b'o', &opened);
    (zero, opened, rho)
}

/// The verifier's side of [`zero_prove`]: the point rho, or a refusal.
pub(crate) fn zero_verify(c: &Circuit, t: &mut Transcript, zero: &[[F; 3]], opened: &[F; 3]) -> Result<Vec<F>, Refused> {
    if zero.len() != c.log_constraints as usize {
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
    let [a, b, cc] = *opened;
    if claim != Term::eq(&tau).at(&rho) * (a * b + cc) {
        return Err(Refused::ZeroCheck);
    }
    absorb(t, b'o', opened);
    Ok(rho)
}

pub(crate) fn gamma_parts(c: &Circuit, rho: &[F], alpha: F) -> Vec<F> {
    c.gamma(rho, alpha)
}
pub(crate) fn gamma_at(c: &Circuit, rho: &[F], alpha: F, pt: &[F]) -> F {
    c.gamma_at(rho, alpha, pt)
}
pub(crate) fn public_terms_of(m: u32, n: usize, mu: F) -> Vec<Term> {
    public_terms(m, n, mu)
}

pub fn prove(c: &Circuit, shape: &Shape, z: Vec<K>, t: &mut Transcript, seed: &[u8; 32]) -> Proof {
    assert!(c.satisfied(&z) && shape.log_len == c.log_len);
    let publics: Vec<K> = z[..=c.public].to_vec();
    let com = pcs::commit_table(shape, z.clone(), seed);
    let root = com.root;
    t.absorb(b'R', &root);
    let (zero, opened, rho) = zero_prove(c, &z, t);
    let alpha = t.challenge_f();
    let mu = t.challenge_f();
    let gamma = c.gamma(&rho, alpha);
    let terms = public_terms(c.log_len, c.public + 1, mu);
    let mut lin = opened[0] + alpha * opened[1] + alpha * alpha * opened[2];
    let mut w = mu;
    for p in &publics {
        lin += w.scale(*p);
        w = w * mu;
    }
    let (table, _) = pcs::open(shape, com, &terms, Some(gamma), lin, t, seed);
    Proof { root, zero, opened, table }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Shape,
    ZeroCheck,
    Table(pcs::Refused),
}

/// `publics` are the words 1..=public (word 0 is 1).
pub fn verify(c: &Circuit, shape: &Shape, publics: &[K], t: &mut Transcript, p: &Proof) -> Result<(), Refused> {
    if shape.log_len != c.log_len || publics.len() != c.public {
        return Err(Refused::Shape);
    }
    t.absorb(b'R', &p.root);
    let rho = zero_verify(c, t, &p.zero, &p.opened)?;
    let [a, b, cc] = p.opened;
    let alpha = t.challenge_f();
    let mu = t.challenge_f();
    let terms = public_terms(c.log_len, c.public + 1, mu);
    let mut lin = a + alpha * b + alpha * alpha * cc;
    let mut w = mu;
    for x in std::iter::once(&K::ONE).chain(publics) {
        lin += w.scale(*x);
        w = w * mu;
    }
    if p.table.root != p.root {
        return Err(Refused::Shape);
    }
    pcs::check(shape, &terms, &|pt: &[F]| c.gamma_at(&rho, alpha, pt), lin, t, &p.table).map_err(Refused::Table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcs::Level;

    /// z = (1, x, y, x^2, x^2 y, ...): word 1 public x, word 2 public out; out = x^3 + x + 5 with helper words.
    fn cubic_circuit() -> Circuit {
        let one = K::ONE;
        // words: 0:1, 1:x, 2:out, 3:x2, 4:x3
        Circuit {
            log_len: 8,
            log_constraints: 2,
            public: 2,
            a: vec![(0, 1, one), (1, 3, one), (2, 4, one), (2, 1, one), (2, 0, K(5))],
            b: vec![(0, 1, one), (1, 1, one), (2, 0, one)],
            c: vec![(0, 3, one), (1, 4, one), (2, 2, one)],
        }
    }
    fn shape() -> Shape {
        Shape { log_len: 8, levels: vec![Level { kappa: 3, log_inv_rate: 2, queries: 24, grind: 2 }] }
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
        // other public words
        assert!(verify(&c, &shape(), &[z[1], z[2] + K::ONE], &mut Transcript::new("c", b""), &p).is_err());
        // damaged parts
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
    }
}
