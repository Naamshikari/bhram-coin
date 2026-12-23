//! Committing to a long vector of words and proving a linear claim about it, by levels of row folds
//! (Ligero and Ligerito style, unique decoding). See docs/RECURSION-SPEC.md, section 4.
//!
//! The vector T (2^m words of K) is laid out as a table: row i holds T[i 2^m0 + j], j < 2^m0. Each row is
//! encoded at rate 2^-r on the points omega(0), omega(1), ..., and the columns are committed. The claim is
//! <W, T> = c, with W a sum of product-form terms (eq vectors and basis vectors), which the verifier keeps
//! symbolic. Sum rounds fold the rows into one row f; spot checks of the oracle at random points become
//! linear claims about f, which is cut into rows and committed again, and so on until the last row is short
//! enough to send in the clear.
use crate::basis::{fft, omega};
use crate::field::{F, K};
use crate::merkle::{self, Digest, Tree};
use crate::transcript::Transcript;

/// The challenge field has 2^192 elements.
const LOG_Q: f64 = 192.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// Row folds at this level: the table has 2^kappa rows.
    pub kappa: u32,
    /// The code lives on `queries` strata of 2^strata consecutive points, one query in each.
    pub strata: u32,
    pub queries: usize,
    pub grind: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The committed vector has 2^log_len words.
    pub log_len: u32,
    pub levels: Vec<Level>,
}

impl Level {
    /// Number of points of the code.
    pub fn points(&self) -> u64 {
        (self.queries as u64) << self.strata
    }
    /// Depth of the Merkle tree: leaves at the points, padded to a power of two with zero digests.
    pub fn depth(&self) -> u32 {
        self.points().next_power_of_two().trailing_zeros()
    }
}

impl Shape {
    /// Variables left after the folds of level l: rows of level l have 2^left(l) entries.
    pub fn left(&self, l: usize) -> u32 {
        self.log_len - self.levels[..=l].iter().map(|v| v.kappa).sum::<u32>()
    }
    pub fn valid(&self) -> bool {
        !self.levels.is_empty()
            && self.levels.iter().all(|v| v.kappa >= 1 && v.queries >= 1 && v.grind < 64 && v.strata < 40)
            && self.levels.iter().map(|v| v.kappa).sum::<u32>() <= self.log_len
            // rate at most 1/2, and at most 2^40 points
            && (0..self.levels.len()).all(|l| {
                let v = &self.levels[l];
                v.points() >= 2u64 << self.left(l) && v.depth() <= 40
            })
            // a column with its salt fits one chunk of BLAKE3 (128 words), and never has 4 words
            && (0..self.levels.len()).all(|l| {
                let w = (if l == 0 { 1 } else { 3 }) << self.levels[l].kappa;
                w + 4 <= 128 && w != 4
            })
    }
    /// log2 of the error of every round, by unique decoding (docs/RECURSION-SPEC.md, section 6).
    pub fn rounds(&self) -> Vec<(String, f64)> {
        let mut out = vec![];
        for (l, v) in self.levels.iter().enumerate() {
            let m = self.left(l);
            let n = v.points() as f64;
            let k = 2f64.powi(m as i32);
            let a = ((n + k) / 2.0).ceil();
            for i in 0..v.kappa {
                // E = s n bad challenges (BCIKS20 Theorem 4.1, times the s rows), and 2 for the sum round
                let s = 2f64.powi((v.kappa - 1 - i) as i32);
                out.push((format!("level {l} fold {i}"), (s * n + 2.0).log2() - LOG_Q));
            }
            let hit = v.queries as f64 * ((a - 1.0) / n).log2();
            let merge = ((v.queries + 1) as f64).log2() - LOG_Q;
            let m2 = hit.max(merge);
            let sum = m2 + (1.0 + 2f64.powf(hit.min(merge) - m2)).log2();
            out.push((format!("level {l} test"), sum - v.grind as f64));
        }
        for i in 0..self.left(self.levels.len() - 1) {
            out.push((format!("last sum round {i}"), 1.0 - LOG_Q));
        }
        out
    }
    /// Bits of the weakest round.
    pub fn bits(&self) -> f64 {
        -self.rounds().iter().map(|r| r.1).fold(f64::MIN, f64::max)
    }
}

/// One factor a + c * bit per variable, bit 0 first: the vector whose entry p is coef * prod_b (a_b + c_b p_b).
#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    pub coef: F,
    pub factors: Vec<(F, F)>,
}

impl Term {
    /// eq(r, p) = prod (1 + r_b + p_b).
    pub fn eq(r: &[F]) -> Term {
        Term { coef: F::ONE, factors: r.iter().map(|&x| (x + F::ONE, F::ONE)).collect() }
    }
    /// The basis vector (X_p(omega(x)))_p over m variables: X_p = prod over set bits of sigma_b, and
    /// sigma_b(omega(x)) = omega(x >> b).
    pub fn basis(x: u64, m: u32) -> Term {
        Term { coef: F::ONE, factors: (0..m).map(|b| (F::ONE, F::from_k(K::ONE + omega(x >> b)))).collect() }
    }
    /// Fixes the top variable to th.
    pub fn fold_top(&mut self, th: F) {
        let (a, c) = self.factors.pop().expect("a variable to fold");
        self.coef = self.coef * (a + c * th);
    }
    pub fn vector(&self) -> Vec<F> {
        let mut v = vec![self.coef];
        for &(a, c) in &self.factors {
            let hi = a + c;
            let lo: Vec<F> = v.iter().map(|x| *x * a).collect();
            let up: Vec<F> = v.iter().map(|x| *x * hi).collect();
            v = lo;
            v.extend(up);
        }
        v
    }
    /// The multilinear extension at a point, bit b at pt[b].
    pub fn at(&self, pt: &[F]) -> F {
        assert_eq!(pt.len(), self.factors.len());
        self.factors.iter().zip(pt).fold(self.coef, |s, (&(a, c), &x)| s * (a + c * x))
    }
}

/// eq(th, i) for i < 2^k, where th[0] fixed the top bit of i.
pub fn eq_table(th: &[F]) -> Vec<F> {
    let mut r = th.to_vec();
    r.reverse();
    Term::eq(&r).vector()
}

/// Multilinear extension of v at pt (bit b at pt[b]).
pub fn mle(v: &[F], pt: &[F]) -> F {
    assert_eq!(v.len(), 1 << pt.len());
    let mut w = v.to_vec();
    for &x in pt.iter().rev() {
        w = fold_top(&w, x);
    }
    w[0]
}

fn fold_top(v: &[F], th: F) -> Vec<F> {
    let h = v.len() / 2;
    (0..h).map(|i| v[i] + th * (v[i] + v[i + h])).collect()
}

/// (e0, e2) of the round polynomial e0 + e1 X + e2 X^2 of sum_p W[p] f[p] over the top variable.
fn round(w: &[F], f: &[F]) -> [F; 2] {
    let h = w.len() / 2;
    let (mut e0, mut e2) = (F::ZERO, F::ZERO);
    for i in 0..h {
        e0 += w[i] * f[i];
        e2 += (w[i] + w[i + h]) * (f[i] + f[i + h]);
    }
    [e0, e2]
}

/// The new claim after a round: g(th), where g(0) + g(1) = claim fixes e1 = claim + e2.
fn next_claim(claim: F, e: [F; 2], th: F) -> F {
    let e1 = claim + e[1];
    e[0] + th * (e1 + th * e[1])
}

fn absorb_f(t: &mut Transcript, label: u8, v: &[F]) {
    let w: Vec<K> = v.iter().flat_map(|x| x.0).collect();
    t.absorb_words(label, &w);
}

/// Encodes a row of length 2^m: its values at omega(0) .. omega(n - 1), by FFTs on blocks of 2^m points.
fn encode(row: &[K], n: u64) -> Vec<K> {
    let len = row.len() as u64;
    let mut out = Vec::with_capacity(n as usize);
    let mut blk = 0;
    while (out.len() as u64) < n {
        let mut b = row.to_vec();
        fft(&mut b, blk * len);
        out.extend(b);
        blk += 1;
    }
    out.truncate(n as usize);
    out
}

/// A level's table, encoded and committed. Words of column x: for each row, its value(s) at x.
struct Committed {
    /// [x][words]
    columns: Vec<Vec<u64>>,
    salts: Vec<Digest>,
    tree: Tree,
}

fn salt(seed: &Digest, level: usize, x: usize) -> Digest {
    let mut h = blake3::Hasher::new();
    h.update(b"bhram-recursion salt");
    h.update(seed);
    h.update(&(level as u64).to_le_bytes());
    h.update(&(x as u64).to_le_bytes());
    *h.finalize().as_bytes()
}

/// `rows` of K words each, all of length 2^m, encoded on the level's points.
fn commit(rows: &[Vec<K>], v: &Level, seed: &Digest, level: usize) -> Committed {
    let n = v.points();
    let enc: Vec<Vec<K>> = rows.iter().map(|row| encode(row, n)).collect();
    let columns: Vec<Vec<u64>> = (0..n as usize).map(|x| enc.iter().map(|e| e[x].0).collect()).collect();
    let salts: Vec<Digest> = (0..n as usize).map(|x| salt(seed, level, x)).collect();
    let mut leaves: Vec<Digest> = columns.iter().zip(&salts).map(|(c, s)| merkle::leaf(s, c)).collect();
    leaves.resize(1 << v.depth(), [0; 32]);
    Committed { columns, salts, tree: Tree::new(leaves) }
}

/// A table over F as K rows: component e of row i is K row 3i + e.
fn f_rows(f: &[F], kappa: u32) -> Vec<Vec<K>> {
    let len = f.len() >> kappa;
    (0..1usize << kappa)
        .flat_map(|i| (0..3).map(move |e| (i, e)))
        .map(|(i, e)| f[i * len..(i + 1) * len].iter().map(|x| x.0[e]).collect())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    /// Distinct query indices, ascending, with their columns and salts.
    pub columns: Vec<Vec<u64>>,
    pub salts: Vec<Digest>,
    pub siblings: Vec<Digest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelProof {
    pub rounds: Vec<[F; 2]>,
    /// The root of the next level's oracle, or for the last level the folded row in the clear.
    pub next: Next,
    pub nonce: u64,
    pub opening: Opening,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Root(Digest),
    Row(Vec<F>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub root: Digest,
    pub levels: Vec<LevelProof>,
    pub last_rounds: Vec<[F; 2]>,
}

/// One point in each stratum: stratum j, offset below 2^strata.
fn queries(t: &mut Transcript, v: &Level) -> Vec<u64> {
    (0..v.queries as u64).map(|j| (j << v.strata) + t.index(v.strata)).collect()
}

fn distinct(q: &[u64]) -> Vec<u64> {
    let mut d = q.to_vec();
    d.sort_unstable();
    d.dedup();
    d
}

/// The committed table of level 0, kept by the prover until it opens.
pub struct Commitment {
    com: Committed,
    table: Vec<K>,
    pub root: Digest,
}

/// Commits to `table` (2^log_len words); the caller absorbs `root` into the transcript at once.
/// `seed` makes the salts and must be secret.
pub fn commit_table(shape: &Shape, table: Vec<K>, seed: &Digest) -> Commitment {
    assert!(shape.valid() && table.len() == 1 << shape.log_len);
    let v0 = &shape.levels[0];
    let len0 = 1usize << (shape.log_len - v0.kappa);
    let rows0: Vec<Vec<K>> = table.chunks(len0).map(<[K]>::to_vec).collect();
    let com = commit(&rows0, v0, seed, 0);
    let root = com.tree.root();
    Commitment { com, table, root }
}

/// Proves <W, T> = claim, with W the sum of `terms` over log_len variables. The transcript must already
/// hold the statement; the root is absorbed here first.
pub fn prove(shape: &Shape, table: &[K], terms: &[Term], claim: F, t: &mut Transcript, seed: &Digest) -> Proof {
    let c = commit_table(shape, table.to_vec(), seed);
    t.absorb(b'R', &c.root);
    open(shape, c, terms, None, claim, t, seed).0
}

/// Proves <W, T> = claim after the root is in the transcript, with W = `extra` + the sum of `terms`.
/// Returns the proof and the point (bit b at [b]) at which the verifier needs the extension of `extra`.
pub fn open(
    shape: &Shape,
    c: Commitment,
    terms: &[Term],
    extra: Option<Vec<F>>,
    claim: F,
    t: &mut Transcript,
    seed: &Digest,
) -> (Proof, Vec<F>) {
    assert!(terms.iter().all(|x| x.factors.len() == shape.log_len as usize));
    let Commitment { com, table, root } = c;
    let mut com = com;
    let mut point = vec![];
    let mut f: Vec<F> = table.iter().map(|&x| F::from_k(x)).collect();
    let mut w: Vec<F> = extra.unwrap_or_else(|| vec![F::ZERO; f.len()]);
    assert_eq!(w.len(), f.len());
    for x in terms {
        for (a, b) in w.iter_mut().zip(x.vector()) {
            *a += b;
        }
    }
    let mut terms = terms.to_vec();
    let mut claim = claim;
    let mut levels = vec![];
    let jl = shape.levels.len() - 1;
    for (l, v) in shape.levels.iter().enumerate() {
        let mut rounds = vec![];
        for _ in 0..v.kappa {
            let e = round(&w, &f);
            absorb_f(t, b'r', &e);
            let th = t.challenge_f();
            claim = next_claim(claim, e, th);
            f = fold_top(&f, th);
            w = fold_top(&w, th);
            terms.iter_mut().for_each(|x| x.fold_top(th));
            rounds.push(e);
            point.push(th);
        }
        let m = shape.left(l);
        let next_com;
        let next = if l < jl {
            let c = commit(&f_rows(&f, shape.levels[l + 1].kappa), &shape.levels[l + 1], seed, l + 1);
            let root = c.tree.root();
            t.absorb(b'R', &root);
            next_com = Some(c);
            Next::Root(root)
        } else {
            absorb_f(t, b'f', &f);
            next_com = None;
            Next::Row(f.clone())
        };
        let nonce = t.grind(v.grind);
        t.take_nonce(nonce);
        let q = queries(t, v);
        let d = distinct(&q);
        let at: Vec<usize> = d.iter().map(|&x| x as usize).collect();
        let opening = Opening {
            columns: at.iter().map(|&x| com.columns[x].clone()).collect(),
            salts: at.iter().map(|&x| com.salts[x]).collect(),
            siblings: com.tree.open(&at),
        };
        {
            // every level, the last too, merges its spot checks into the claim
            let g = t.challenge_f();
            let mut gp = g;
            for &x in &q {
                claim += gp * fhat(&f, x);
                let mut b = Term::basis(x, m);
                b.coef = gp;
                for (a, bv) in w.iter_mut().zip(b.vector()) {
                    *a += bv;
                }
                terms.push(b);
                gp = gp * g;
            }
        }
        levels.push(LevelProof { rounds, next, nonce, opening });
        if let Some(c) = next_com {
            com = c;
        }
    }
    let mut last_rounds = vec![];
    for _ in 0..shape.left(jl) {
        let e = round(&w, &f);
        absorb_f(t, b'r', &e);
        let th = t.challenge_f();
        claim = next_claim(claim, e, th);
        f = fold_top(&f, th);
        w = fold_top(&w, th);
        last_rounds.push(e);
        point.push(th);
    }
    debug_assert_eq!(claim, w[0] * f[0]);
    point.reverse();
    (Proof { root, levels, last_rounds }, point)
}

/// sum_p f[p] X_p(omega(x)).
fn fhat(f: &[F], x: u64) -> F {
    let m = f.len().trailing_zeros();
    Term::basis(x, m).vector().iter().zip(f).fold(F::ZERO, |s, (b, c)| s + *b * *c)
}

/// Why a proof is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Shape,
    Grinding,
    Tree,
    Final,
}

/// Checks a proof of <W, T> = claim, the transcript as for [`prove`].
pub fn verify(shape: &Shape, terms: &[Term], claim: F, t: &mut Transcript, p: &Proof) -> Result<(), Refused> {
    t.absorb(b'R', &p.root);
    check(shape, terms, &|_: &[F]| F::ZERO, claim, t, p)
}

/// The check after the root is in the transcript. `extra` gives the extension at a point of the weights
/// that are not terms (the matrix claims of the front, which the recursion defers).
pub fn check(
    shape: &Shape,
    terms: &[Term],
    extra: &dyn Fn(&[F]) -> F,
    claim: F,
    t: &mut Transcript,
    p: &Proof,
) -> Result<(), Refused> {
    use Refused::*;
    let jl = shape.levels.len() - 1;
    if !shape.valid()
        || p.levels.len() != shape.levels.len()
        || p.last_rounds.len() != shape.left(jl) as usize
        || terms.iter().any(|x| x.factors.len() != shape.log_len as usize)
    {
        return Err(Shape);
    }
    let mut terms = terms.to_vec();
    let mut all = vec![];
    let mut claim = claim;
    let mut root = p.root;
    for (l, (v, lp)) in shape.levels.iter().zip(&p.levels).enumerate() {
        if lp.rounds.len() != v.kappa as usize {
            return Err(Shape);
        }
        let mut th = vec![];
        for &e in &lp.rounds {
            absorb_f(t, b'r', &e);
            let x = t.challenge_f();
            claim = next_claim(claim, e, x);
            terms.iter_mut().for_each(|y| y.fold_top(x));
            th.push(x);
            all.push(x);
        }
        let m = shape.left(l);
        match (&lp.next, l < jl) {
            (Next::Root(r), true) => t.absorb(b'R', r),
            (Next::Row(f), false) if f.len() == 1 << m => absorb_f(t, b'f', f),
            _ => return Err(Shape),
        }
        if !t.works(v.grind, lp.nonce) {
            return Err(Grinding);
        }
        t.take_nonce(lp.nonce);
        let q = queries(t, v);
        let d = distinct(&q);
        let o = &lp.opening;
        let width = if l == 0 { 1usize << v.kappa } else { 3usize << v.kappa };
        if o.columns.len() != d.len() || o.salts.len() != d.len() || o.columns.iter().any(|c| c.len() != width) {
            return Err(Shape);
        }
        let leaves: Vec<(usize, Digest)> =
            d.iter().zip(o.columns.iter().zip(&o.salts)).map(|(&x, (c, s))| (x as usize, merkle::leaf(s, c))).collect();
        if !merkle::verify(&root, v.depth() as usize, &leaves, &o.siblings) {
            return Err(Tree);
        }
        let eq = eq_table(&th);
        let folded = |x: u64| -> F {
            let c = &o.columns[d.binary_search(&x).unwrap()];
            if l == 0 {
                eq.iter().zip(c).fold(F::ZERO, |s, (e, &u)| s + e.scale(K(u)))
            } else {
                eq.iter().zip(c.chunks(3)).fold(F::ZERO, |s, (e, u)| s + *e * F([K(u[0]), K(u[1]), K(u[2])]))
            }
        };
        let g = t.challenge_f();
        let mut gp = g;
        for &x in &q {
            claim += gp * folded(x);
            let mut b = Term::basis(x, m);
            b.coef = gp;
            terms.push(b);
            gp = gp * g;
        }
        if let Next::Root(r) = &lp.next {
            root = *r;
        }
    }
    let Next::Row(f) = &p.levels[jl].next else { return Err(Shape) };
    let mut pt = vec![];
    for &e in &p.last_rounds {
        absorb_f(t, b'r', &e);
        let x = t.challenge_f();
        claim = next_claim(claim, e, x);
        pt.push(x);
        all.push(x);
    }
    // pt[0] fixed the top variable
    pt.reverse();
    all.reverse();
    let w: F = terms.iter().fold(extra(&all), |s, x| s + x.at(&pt));
    if claim != w * mle(f, &pt) {
        return Err(Final);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(n: usize, seed: u64) -> Vec<K> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                K(x)
            })
            .collect()
    }
    fn small() -> Shape {
        Shape {
            log_len: 10,
            levels: vec![
                Level { kappa: 3, strata: 5, queries: 20, grind: 2 },
                Level { kappa: 2, strata: 3, queries: 16, grind: 2 },
            ],
        }
    }
    fn point(m: u32, s: u64) -> Vec<F> {
        words(3 * m as usize, s).chunks(3).map(|c| F([c[0], c[1], c[2]])).collect()
    }

    #[test]
    fn terms_and_their_vectors_agree() {
        let r = point(5, 3);
        let e = Term::eq(&r);
        let v = e.vector();
        let p = 13usize;
        let direct = (0..5).fold(F::ONE, |s, b| s * if p >> b & 1 == 1 { r[b] } else { r[b] + F::ONE });
        assert_eq!(v[p], direct);
        let x = point(5, 9);
        assert_eq!(e.at(&x), mle(&v, &x));
        let b = Term::basis(77, 5);
        let bv = b.vector();
        for (q, val) in bv.iter().enumerate() {
            assert_eq!(*val, F::from_k(crate::basis::basis_at(q as u64, omega(77))));
        }
        let mut f = b.clone();
        let th = point(1, 5)[0];
        f.fold_top(th);
        assert_eq!(f.vector(), fold_top(&bv, th));
    }

    #[test]
    fn an_evaluation_is_proved_and_damage_is_refused() {
        let s = small();
        let table = words(1 << 10, 5);
        let r = point(10, 7);
        let tf: Vec<F> = table.iter().map(|&x| F::from_k(x)).collect();
        let v = mle(&tf, &r);
        let terms = vec![Term::eq(&r)];
        let seed = [9; 32];
        let p = prove(&s, &table, &terms, v, &mut Transcript::new("t", b"st"), &seed);
        assert_eq!(verify(&s, &terms, v, &mut Transcript::new("t", b"st"), &p), Ok(()));
        // a false claim, another statement
        assert!(verify(&s, &terms, v + F::ONE, &mut Transcript::new("t", b"st"), &p).is_err());
        assert!(verify(&s, &terms, v, &mut Transcript::new("t", b"other"), &p).is_err());
        // damage in each part
        let mut d = p.clone();
        d.levels[0].rounds[1][0] += F::ONE;
        assert!(verify(&s, &terms, v, &mut Transcript::new("t", b"st"), &d).is_err());
        let mut d = p.clone();
        d.levels[1].opening.columns[0][2] ^= 1;
        assert_eq!(verify(&s, &terms, v, &mut Transcript::new("t", b"st"), &d), Err(Refused::Tree));
        let mut d = p.clone();
        if let Next::Row(f) = &mut d.levels[1].next {
            f[0] += F::ONE;
        }
        assert!(verify(&s, &terms, v, &mut Transcript::new("t", b"st"), &d).is_err());
        let mut d = p.clone();
        d.last_rounds[0][1] += F::ONE;
        assert!(verify(&s, &terms, v, &mut Transcript::new("t", b"st"), &d).is_err());
    }

    #[test]
    fn a_table_that_is_not_the_claim_cannot_be_proved_by_the_honest_prover() {
        // The honest prover on a wrong claim produces a proof the verifier refuses.
        let s = small();
        let table = words(1 << 10, 11);
        let r = point(10, 2);
        let terms = vec![Term::eq(&r)];
        let p = prove(&s, &table, &terms, F::ONE, &mut Transcript::new("t", b"x"), &[1; 32]);
        assert!(verify(&s, &terms, F::ONE, &mut Transcript::new("t", b"x"), &p).is_err());
    }

    #[test]
    fn bits_are_counted() {
        let s = Shape {
            log_len: 22,
            levels: vec![
                Level { kappa: 6, strata: 11, queries: 160, grind: 20 },
                Level { kappa: 5, strata: 6, queries: 160, grind: 20 },
                Level { kappa: 4, strata: 2, queries: 160, grind: 20 },
            ],
        };
        assert!(s.valid());
        assert!(s.bits() > 128.0, "{}", s.bits());
    }
}
