//! The verifier, written once over a [`Backend`]: with [`Native`] it checks a proof; with
//! [`crate::gadget::Builder`] the same text builds the circuit that checks it (docs/RECURSION-SPEC.md,
//! sections 3 to 9). A proof is a stream of words, read in the order in which this file reads them; its
//! length follows from the [`System`] alone.
//!
//! What the verifier does not check here are linear claims about the circuit's matrices ([`Claim`]): a merge
//! folds them ([`fold`]) into one claim about the table of all circuits, and [`crate::table`] decides it.
use crate::basis::omega;
use crate::field::{F, K};
use crate::pcs::Shape;
use crate::transcript::{tag, MAX_PIECE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The stream does not have the length of the system's proofs.
    Length,
    Grinding,
    Tree,
    /// The challenge z is one of the 64 points of the bit positions.
    Point,
    Glue,
    Bits,
    Table,
    Fold,
    /// The claim about the matrices is false.
    Matrix,
    /// A circuit that may not stand here.
    Circuit,
}

/// Variables of the table of all matrices beyond row and column.
pub const M_BITS: usize = 5;
pub const ID_BITS: usize = 3;
/// Public words of every circuit: the digest of its statement.
pub const PUBLIC: usize = 4;

const fn word(s: &[u8; 8]) -> u64 {
    u64::from_le_bytes(*s)
}
pub const DOM_PROOF: u64 = word(b"bhr-prf1");
pub const DOM_FOLD: u64 = word(b"bhr-fld1");
pub const DOM_STATEMENT: u64 = word(b"bhr-stm1");

pub type E<B> = [<B as Backend>::W; 3];

/// Arithmetic on words of K, reading the proof, hashing, and refusing.
pub trait Backend {
    type W: Clone;
    fn k(&mut self, c: K) -> Self::W;
    /// The sum of c_i w_i with known c_i.
    fn lin(&mut self, terms: &[(&Self::W, K)]) -> Self::W;
    /// The next word of the proof.
    fn read(&mut self) -> Result<Self::W, Refused>;
    /// The sum of products.
    fn dot(&mut self, pairs: &[(Self::W, Self::W)]) -> Self::W;
    /// Refuses unless the sum of products equals c.
    fn check(&mut self, pairs: &[(Self::W, Self::W)], c: &Self::W, why: Refused) -> Result<(), Refused>;
    /// Bits from..64 of w as words 0 or 1; refuses if a lower bit is set.
    fn bits(&mut self, w: &Self::W, from: u32, why: Refused) -> Result<Vec<Self::W>, Refused>;
    /// n / d_i for each i; refuses if n = 0 (then no d_i of a true quotient is 0 either).
    fn quotients(&mut self, n: &[Self::W; 3], d: &[[Self::W; 3]], why: Refused) -> Result<Vec<[Self::W; 3]>, Refused>;
    /// Plain BLAKE3 of at most 128 words.
    fn hash(&mut self, m: &[Self::W]) -> [Self::W; 4];
    /// BLAKE3(cur || sib), or BLAKE3(sib || cur) if `bit` (a word from [`Backend::bits`]) is 1.
    fn node(&mut self, cur: &[Self::W; 4], sib: &[Self::W; 4], bit: Option<&Self::W>) -> [Self::W; 4];

    // F over those words
    fn f(&mut self, x: F) -> E<Self> where Self: Sized {
        x.0.map(|c| self.k(c))
    }
    fn plus(&mut self, a: &Self::W, b: &Self::W) -> Self::W {
        self.lin(&[(a, K::ONE), (b, K::ONE)])
    }
    fn fadd(&mut self, a: &E<Self>, b: &E<Self>) -> E<Self> where Self: Sized {
        std::array::from_fn(|i| self.plus(&a[i], &b[i]))
    }
    fn fsum(&mut self, v: &[&E<Self>]) -> E<Self> where Self: Sized {
        std::array::from_fn(|i| self.lin(&v.iter().map(|x| (&x[i], K::ONE)).collect::<Vec<_>>()))
    }
    fn one_plus(&mut self, a: &E<Self>) -> E<Self> where Self: Sized {
        let o = self.k(K::ONE);
        [self.plus(&a[0], &o), a[1].clone(), a[2].clone()]
    }
    /// The three sums of products of sum a_i b_i. With y^3 = y + 1: c0 = a0 b0 + a1 b2 + a2 b1,
    /// c1 = a0 b1 + a1 (b0 + b2) + a2 (b1 + b2), c2 = a0 b2 + a1 b1 + a2 (b0 + b2).
    fn fpairs(&mut self, p: &[(&E<Self>, &E<Self>)]) -> [Vec<(Self::W, Self::W)>; 3] where Self: Sized {
        let mut out: [Vec<(Self::W, Self::W)>; 3] = Default::default();
        for (a, b) in p {
            let b02 = self.plus(&b[0], &b[2]);
            let b12 = self.plus(&b[1], &b[2]);
            let w = |i: usize, x: &Self::W| (a[i].clone(), x.clone());
            out[0].extend([w(0, &b[0]), w(1, &b[2]), w(2, &b[1])]);
            out[1].extend([w(0, &b[1]), w(1, &b02), w(2, &b12)]);
            out[2].extend([w(0, &b[2]), w(1, &b[1]), w(2, &b02)]);
        }
        out
    }
    fn fdot(&mut self, p: &[(&E<Self>, &E<Self>)]) -> E<Self> where Self: Sized {
        self.fpairs(p).map(|x| self.dot(&x))
    }
    fn fmul(&mut self, a: &E<Self>, b: &E<Self>) -> E<Self> where Self: Sized {
        self.fdot(&[(a, b)])
    }
    /// Sum of an element of F times a word.
    fn fdotw(&mut self, p: &[(&E<Self>, &Self::W)]) -> E<Self> where Self: Sized {
        std::array::from_fn(|i| self.dot(&p.iter().map(|(a, w)| (a[i].clone(), (*w).clone())).collect::<Vec<_>>()))
    }
    fn fcheck(&mut self, p: &[(&E<Self>, &E<Self>)], c: &E<Self>, why: Refused) -> Result<(), Refused> where Self: Sized {
        for (x, c) in self.fpairs(p).iter().zip(c) {
            self.check(x, c, why)?;
        }
        Ok(())
    }
    fn squares(&mut self, a: &E<Self>) -> [Self::W; 3] where Self: Sized {
        // the words whose squares are the coordinates of a^2
        [a[0].clone(), a[2].clone(), self.plus(&a[1], &a[2])]
    }
    fn fsquare(&mut self, a: &E<Self>) -> E<Self> where Self: Sized {
        self.squares(a).map(|x| self.dot(&[(x.clone(), x)]))
    }
    fn readf(&mut self) -> Result<E<Self>, Refused> where Self: Sized {
        Ok([self.read()?, self.read()?, self.read()?])
    }
    fn readfs(&mut self, n: usize) -> Result<Vec<E<Self>>, Refused> where Self: Sized {
        (0..n).map(|_| self.readf()).collect()
    }
    fn read4(&mut self) -> Result<[Self::W; 4], Refused> {
        Ok([self.read()?, self.read()?, self.read()?, self.read()?])
    }
}

/// The transcript of [`crate::transcript::Transcript`], over a backend.
pub struct Tr<B: Backend> {
    s: [B::W; 4],
    spare: Vec<B::W>,
}

impl<B: Backend> Tr<B> {
    pub fn new(s: [B::W; 4]) -> Self {
        Tr { s, spare: vec![] }
    }
    pub fn state(&self) -> &[B::W; 4] {
        &self.s
    }
    pub fn absorb(&mut self, b: &mut B, label: u8, w: &[B::W]) {
        self.spare.clear();
        let mut pieces = w.chunks(MAX_PIECE).collect::<Vec<_>>();
        if pieces.is_empty() {
            pieces.push(&[]);
        }
        for p in pieces {
            let mut m = self.s.to_vec();
            m.push(b.k(K(tag(label, p.len()))));
            m.extend_from_slice(p);
            self.s = b.hash(&m);
        }
    }
    pub fn absorbf(&mut self, b: &mut B, label: u8, v: &[E<B>]) {
        let w: Vec<B::W> = v.iter().flatten().cloned().collect();
        self.absorb(b, label, &w);
    }
    fn squeeze(&mut self, b: &mut B) {
        let mut m = self.s.to_vec();
        m.push(b.k(K(tag(b'C', 0))));
        self.s = b.hash(&m);
    }
    pub fn challenge(&mut self, b: &mut B) -> E<B> {
        self.spare.clear();
        self.squeeze(b);
        [self.s[0].clone(), self.s[1].clone(), self.s[2].clone()]
    }
    pub fn challenges(&mut self, b: &mut B, n: usize) -> Vec<E<B>> {
        (0..n).map(|_| self.challenge(b)).collect()
    }
    /// A random word whose low bits are an index.
    fn index(&mut self, b: &mut B) -> B::W {
        if self.spare.is_empty() {
            self.squeeze(b);
            self.spare = self.s.iter().rev().cloned().collect();
        }
        self.spare.pop().unwrap()
    }
    fn grind(&mut self, b: &mut B, bits: u32) -> Result<(), Refused> {
        let nonce = b.read()?;
        let mut m = self.s.to_vec();
        m.push(b.k(K(tag(b'W', 1))));
        m.push(nonce.clone());
        m.push(b.k(K::ZERO));
        m.push(b.k(K::ZERO));
        let h = b.hash(&m);
        if bits > 0 {
            b.bits(&h[0], bits, Refused::Grinding)?;
        }
        self.absorb(b, b'W', &[nonce]);
        Ok(())
    }
}

/// What the verifier must know of a circuit besides its matrices. The constant 1 is word `base()`, followed
/// by the [`PUBLIC`] words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct System {
    pub shape: Shape,
    /// 2^log_c glue constraints.
    pub log_c: u32,
    /// Products per glue constraint, 1 to 8.
    pub pairs: usize,
    /// The last 2^-store part of the table holds the glue's words, the rest hash blocks.
    pub store: u32,
}

impl System {
    pub fn log_len(&self) -> usize {
        self.shape.log_len as usize
    }
    pub fn base(&self) -> usize {
        (1 << self.log_len()) - ((1usize << self.log_len()) >> self.store)
    }
    pub fn valid(&self) -> bool {
        self.shape.valid()
            && (12..=30).contains(&self.shape.log_len)
            && self.store >= 1
            && self.store <= self.shape.log_len - 8
            && (1..=30).contains(&self.log_c)
            && (1..=8).contains(&self.pairs)
    }
    /// The length of every proof, in words.
    pub fn proof_words(&self) -> usize {
        let nv = self.log_len();
        let mut n = 4 + 9 * self.log_c as usize + 3 * (2 * self.pairs + 1);
        n += 3 * 63 + 9 * nv + 9 + 8 * 6 + 3 * 64;
        let last = self.shape.levels.len() - 1;
        for (l, v) in self.shape.levels.iter().enumerate() {
            n += 6 * v.kappa as usize + 1;
            n += if l < last { 4 } else { 3 << self.shape.left(l) };
            n += v.queries * (4 + self.shape.width(l) + 4 * v.strata as usize) + 4 * top_siblings(v.queries, v.depth() - v.strata);
        }
        n + 6 * self.shape.left(last) as usize + 3
    }
}

/// Siblings that the tree over the strata's roots takes from the proof.
fn top_siblings(mut n: usize, depth: u32) -> usize {
    let mut s = 0;
    for _ in 0..depth {
        s += n & 1;
        n = n.div_ceil(2);
    }
    s
}

/// One factor of a weight, in a variable x: `Eq(p)` is 1 + p + x, `Power(a)` is 1 + (1 + a) x (that is, 1 at
/// 0 and a at 1).
pub enum Factor<B: Backend> {
    Eq(E<B>),
    Power(E<B>),
}

/// Weights over the rows or the columns: a vector over the low six variables if `low` is there, eq with
/// the point `eq` over the next variables, and the indicator of 0 over the rest.
pub struct Side<B: Backend> {
    pub low: Option<Vec<E<B>>>,
    pub eq: Vec<E<B>>,
}

/// The claim that the table of all matrices M, summed with weights of product form, gives `value`.
pub struct Claim<B: Backend> {
    pub col: Side<B>,
    pub row: Side<B>,
    pub m: Vec<Factor<B>>,
    pub id: Vec<Factor<B>>,
    pub value: E<B>,
}

/// The extension of M at a point (columns, rows, m, id; low bits first) has this value.
pub struct Acc<B: Backend> {
    pub point: Vec<E<B>>,
    pub value: E<B>,
}

/// The size of the table of all matrices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dims {
    pub cols: usize,
    pub rows: usize,
}
impl Dims {
    pub fn vars(&self) -> usize {
        self.cols + self.rows + M_BITS + ID_BITS
    }
}

impl<B: Backend> Acc<B> {
    pub fn read(b: &mut B, d: Dims) -> Result<Self, Refused> {
        Ok(Acc { point: b.readfs(d.vars())?, value: b.readf()? })
    }
    pub fn claim(&self, d: Dims) -> Claim<B> {
        let f = |r: std::ops::Range<usize>| self.point[r].iter().cloned().map(Factor::Eq).collect();
        Claim {
            col: Side { low: None, eq: self.point[..d.cols].to_vec() },
            row: Side { low: None, eq: self.point[d.cols..d.cols + d.rows].to_vec() },
            m: f(d.cols + d.rows..d.cols + d.rows + M_BITS),
            id: f(d.cols + d.rows + M_BITS..d.vars()),
            value: self.value.clone(),
        }
    }
}

/// The digest that a circuit has as its public words: its own number, what it proves (`d`) and its accumulator.
pub fn statement<B: Backend>(b: &mut B, id: &B::W, d: &[B::W; 4], acc: &Acc<B>) -> [B::W; 4] {
    let z = b.k(K::ZERO);
    let mut t = Tr::<B>::new([b.k(K(DOM_STATEMENT)), z.clone(), z.clone(), z]);
    let mut w = vec![id.clone()];
    w.extend_from_slice(d);
    w.extend(acc.point.iter().flatten().cloned());
    w.extend(acc.value.iter().cloned());
    t.absorb(b, b'S', &w);
    t.s
}

/// g(th) for the quadratic with g(0) = e0, leading coefficient e2 and g(0) + g(1) = claim.
fn quad<B: Backend>(b: &mut B, claim: &E<B>, e: &[E<B>], th: &E<B>) -> E<B> {
    let e1 = b.fadd(claim, &e[1]);
    let x = b.fmul(th, &e[1]);
    let x = b.fadd(&e1, &x);
    let x = b.fmul(th, &x);
    b.fadd(&e[0], &x)
}
fn cubic<B: Backend>(b: &mut B, claim: &E<B>, e: &[E<B>], th: &E<B>) -> E<B> {
    let e1 = b.fsum(&[claim, &e[1], &e[2]]);
    let x = b.fmul(th, &e[2]);
    let x = b.fadd(&e[1], &x);
    let x = b.fmul(th, &x);
    let x = b.fadd(&e1, &x);
    let x = b.fmul(th, &x);
    b.fadd(&e[0], &x)
}

/// n rounds of a sum check with polynomials of degree `deg`: the claim left and the challenges, last first.
fn rounds<B: Backend>(b: &mut B, t: &mut Tr<B>, n: usize, deg: usize, label: u8, mut claim: E<B>) -> Result<(E<B>, Vec<E<B>>), Refused> {
    let mut pt = vec![];
    for _ in 0..n {
        let e = b.readfs(deg)?;
        t.absorbf(b, label, &e);
        let th = t.challenge(b);
        claim = if deg == 2 { quad(b, &claim, &e, &th) } else { cubic(b, &claim, &e, &th) };
        pt.push(th);
    }
    pt.reverse();
    Ok((claim, pt))
}

/// 1 + p + x.
fn eq1<B: Backend>(b: &mut B, p: &E<B>, x: &E<B>) -> E<B> {
    let s = b.fadd(p, x);
    b.one_plus(&s)
}
fn product<B: Backend>(b: &mut B, v: Vec<E<B>>) -> E<B> {
    let mut it = v.into_iter();
    let mut run = it.next().expect("a factor");
    for f in it {
        run = b.fmul(&run, &f);
    }
    run
}
fn eq_at<B: Backend>(b: &mut B, p: &[E<B>], x: &[E<B>]) -> E<B> {
    let v = p.iter().zip(x).map(|(p, x)| eq1(b, p, x)).collect();
    product(b, v)
}
/// eq(p, i) for all i, bit k of i belonging to p[k].
fn eq_vector<B: Backend>(b: &mut B, p: &[E<B>]) -> Vec<E<B>> {
    let mut v = vec![b.f(F::ONE)];
    for (k, x) in p.iter().enumerate() {
        let hi: Vec<E<B>> = if k == 0 { vec![x.clone()] } else { v.iter().map(|e| b.fmul(e, x)).collect() };
        let lo: Vec<E<B>> = v.iter().zip(&hi).map(|(e, h)| b.fadd(e, h)).collect();
        v = lo;
        v.extend(hi);
    }
    v
}
/// x, x^2, ..., x^n.
fn powers<B: Backend>(b: &mut B, x: &E<B>, n: usize) -> Vec<E<B>> {
    let mut v = vec![x.clone()];
    while v.len() < n {
        let k = v.len() + 1;
        let p = if k % 2 == 0 { b.fsquare(&v[k / 2 - 1]) } else { b.fmul(&v[k - 2], x) };
        v.push(p);
    }
    v.truncate(n);
    v
}
fn fdot_own<B: Backend>(b: &mut B, x: &[E<B>], y: &[E<B>]) -> E<B> {
    b.fdot(&x.iter().zip(y).collect::<Vec<_>>())
}

/// What an accepted proof leaves to check.
pub struct Left<B: Backend> {
    /// The claims about the glue's matrices and about the hash blocks' triple.
    pub claims: [Claim<B>; 2],
    /// The transcript's last state, which binds the whole proof.
    pub state: [B::W; 4],
}

/// Checks one proof of circuit number `id` with the public words `h`, up to the claims it leaves.
pub fn verify<B: Backend>(b: &mut B, sys: &System, id: &B::W, id_factors: Vec<Factor<B>>, h: &[B::W; 4]) -> Result<Left<B>, Refused> {
    let nv = sys.log_len();
    let first = [b.k(K(DOM_PROOF)), id.clone(), h[0].clone(), h[1].clone(), h[2].clone(), h[3].clone()];
    let s = b.hash(&first);
    let mut t = Tr::<B>::new(s);
    let root = b.read4()?;
    t.absorb(b, b'R', &root);

    // the glue's zero check
    let tau = t.challenges(b, sys.log_c as usize);
    let zero = b.f(F::ZERO);
    let (claim, rho) = rounds(b, &mut t, sys.log_c as usize, 3, b'z', zero)?;
    let opened = b.readfs(2 * sys.pairs + 1)?;
    let mut p = fdot_own(b, &opened.iter().step_by(2).take(sys.pairs).cloned().collect::<Vec<_>>(), &opened.iter().skip(1).step_by(2).cloned().collect::<Vec<_>>());
    p = b.fadd(&p, &opened[2 * sys.pairs]);
    let e = eq_at(b, &tau, &rho);
    b.fcheck(&[(&e, &p)], &claim, Refused::Glue)?;
    t.absorbf(b, b'o', &opened);
    let alpha = t.challenge(b);
    let ap = powers(b, &alpha, 2 * sys.pairs);
    let glue_value = {
        let x = fdot_own(b, &ap, &opened[..2 * sys.pairs]);
        b.fadd(&x, &opened[2 * sys.pairs])
    };

    // the bits of the hash blocks
    let r = t.challenges(b, nv);
    let quotient = b.readfs(63)?;
    t.absorbf(b, b'q', &quotient);
    let z = t.challenge(b);
    let s6 = {
        let mut s = z.clone();
        for _ in 0..6 {
            let q = b.fsquare(&s);
            s = b.fadd(&q, &s);
        }
        s
    };
    let dens: Vec<E<B>> = (0..64)
        .map(|i| {
            let w = b.f(F::from_k(omega(i)));
            b.fadd(&z, &w)
        })
        .collect();
    let lz = b.quotients(&s6, &dens, Refused::Point)?;
    let zp = powers(b, &z, 8);
    let mut rz: Option<E<B>> = None;
    for c in quotient.chunks(8).rev() {
        let mut pairs: Vec<(&E<B>, &E<B>)> = c[1..].iter().zip(&zp).collect();
        if let Some(x) = &rz {
            pairs.push((x, &zp[7]));
        }
        let x = b.fdot(&pairs);
        rz = Some(b.fadd(&x, &c[0]));
    }
    let claim = b.fmul(&s6, &rz.unwrap());
    let (claim, ys) = rounds(b, &mut t, nv, 3, b'z', claim)?;
    let abc = b.readfs(3)?;
    let e = {
        // eq(r, y) times the indicator of the hash region
        let cut = nv - sys.store as usize;
        let low = eq_at(b, &r[..cut], &ys[..cut]);
        let top = eq_at(b, &r[cut..], &ys[cut..]);
        let ones = product(b, r[cut..].iter().chain(&ys[cut..]).cloned().collect());
        let s = b.fadd(&top, &ones);
        b.fmul(&low, &s)
    };
    let p = b.fmul(&abc[0], &abc[1]);
    let p = b.fadd(&p, &abc[2]);
    b.fcheck(&[(&e, &p)], &claim, Refused::Bits)?;
    t.absorbf(b, b'o', &abc);
    let alpha2 = t.challenge(b);
    let a2 = b.fsquare(&alpha2);
    let claim = b.fdot(&[(&alpha2, &abc[0]), (&a2, &abc[1])]);
    let claim = b.fadd(&claim, &abc[2]);
    let (triple_value, l) = rounds(b, &mut t, 8, 2, b'j', claim)?;
    let sums = b.readfs(64)?;
    t.absorbf(b, b's', &sums);
    let (ylo, yhi) = ys.split_at(8);
    let v = [t.challenge(b), t.challenge(b)];
    // sum over n of (v_n sum_i x^(i 2^-n) s_i)^(2^n), by Horner's rule in the squaring map
    let bits_value = {
        let mut acc = b.f(F::ZERO);
        for n in (0..64u32).rev() {
            let roots: Vec<K> = (0..64).map(|i| root(K(1 << i), n)).collect();
            let inner: E<B> = std::array::from_fn(|c| b.lin(&sums.iter().zip(&roots).map(|(s, r)| (&s[c], *r)).collect::<Vec<_>>()));
            let vn = &v[(n / 32) as usize];
            let mut p = b.fpairs(&[(vn, &inner)]);
            for (p, s) in p.iter_mut().zip(b.squares(&acc)) {
                p.push((s.clone(), s));
            }
            acc = p.map(|x| b.dot(&x));
        }
        acc
    };
    let mu = t.challenge(b);
    let lambda = t.challenge(b);
    let mup = powers(b, &mu, 1 + PUBLIC);
    let value = {
        let x = b.fdotw(&mup[1..].iter().zip(h).collect::<Vec<_>>());
        let y = b.fmul(&lambda, &bits_value);
        b.fsum(&[&glue_value, &x, &y, &mup[0]])
    };

    // the table: the linear claim, level by level
    let (claim, queries, x, row, root_left) = levels(b, sys, &mut t, root, value)?;
    let _ = root_left;

    // the weights at the point
    let mut w: Vec<E<B>> = vec![];
    {
        // public words: base is a multiple of 8, and base + PUBLIC < base + 8
        let hi: Vec<E<B>> = (3..nv).map(|k| if sys.base() >> k & 1 == 1 { x[k].clone() } else { b.one_plus(&x[k]) }).collect();
        let hi = product(b, hi);
        let lo = eq_vector(b, &x[..3]);
        let s = fdot_own(b, &mup, &lo[..1 + PUBLIC]);
        w.push(b.fmul(&hi, &s));
    }
    {
        let mut p: Vec<E<B>> = l.iter().chain(yhi).cloned().collect();
        let mut vn = v.clone();
        let mut parts = vec![];
        for n in 0..64usize {
            let mut f = vec![vn[n / 32].clone()];
            f.extend(p.iter().zip(&x).map(|(p, x)| eq1(b, p, x)).collect::<Vec<_>>());
            parts.push(product(b, f));
            if n < 63 {
                p = p.iter().map(|p| b.fsquare(p)).collect();
                for (k, v) in vn.iter_mut().enumerate() {
                    if (k == 0 && n < 31) || (k == 1 && n < 63) {
                        *v = b.fsquare(v);
                    }
                }
            }
        }
        let s = b.fsum(&parts.iter().collect::<Vec<_>>());
        w.push(b.fmul(&lambda, &s));
    }
    w.push(basis_terms(b, &queries, &x));
    let matrix = b.readf()?;
    w.push(matrix.clone());
    let w = b.fsum(&w.iter().collect::<Vec<_>>());
    let f = extension(b, &row, &x[..row.len().trailing_zeros() as usize]);
    b.fcheck(&[(&w, &f)], &claim, Refused::Table)?;

    // the two claims about matrices
    let zeros = |b: &mut B| -> Vec<Factor<B>> { (0..ID_BITS).map(|_| Factor::Eq(b.f(F::ZERO))).collect() };
    let frobs = |b: &mut B, a: &E<B>, ap: Option<&Vec<E<B>>>| -> Vec<Factor<B>> {
        let mut v = vec![a.clone()];
        for k in 1..M_BITS {
            let s = match ap.and_then(|p| p.get((1 << k) - 1)) {
                Some(x) => x.clone(),
                None => b.fsquare(&v[k - 1]),
            };
            v.push(s);
        }
        v.into_iter().map(Factor::Power).collect()
    };
    let glue = Claim {
        col: Side { low: None, eq: x },
        row: Side { low: None, eq: rho },
        m: frobs(b, &alpha, Some(&ap)),
        id: id_factors,
        value: matrix,
    };
    let triple = Claim {
        col: Side { low: Some(sums), eq: l },
        row: Side { low: Some(lz), eq: ylo.to_vec() },
        m: frobs(b, &alpha2, None),
        id: zeros(b),
        value: triple_value,
    };
    Ok(Left { claims: [glue, triple], state: t.s })
}

/// r with r^(2^n) = x.
pub(crate) fn root(x: K, n: u32) -> K {
    (0..(64 - n) % 64).fold(x, |r, _| r.square())
}

/// The spot checks of one level: the index's bits, the stratum's number, the power of gamma.
struct Query<B: Backend> {
    bits: Vec<B::W>,
    stratum: u64,
    strata: u32,
    coef: E<B>,
    vars: usize,
}

type Levels<B> = (E<B>, Vec<Query<B>>, Vec<E<B>>, Vec<E<B>>, ());

/// Section 4 from step 2: the claim left, the queries' terms, the point (low bits first), the last row.
fn levels<B: Backend>(b: &mut B, sys: &System, t: &mut Tr<B>, mut root: [B::W; 4], mut claim: E<B>) -> Result<Levels<B>, Refused> {
    let shape = &sys.shape;
    let last = shape.levels.len() - 1;
    let mut queries: Vec<Query<B>> = vec![];
    let mut all: Vec<E<B>> = vec![];
    let mut row = vec![];
    for (l, v) in shape.levels.iter().enumerate() {
        let (c, th) = rounds(b, t, v.kappa as usize, 2, b'r', claim)?;
        claim = c;
        // all is kept low bits first: later challenges fix lower variables
        all.splice(0..0, th.iter().cloned());
        let vars = shape.left(l) as usize;
        let mut next = None;
        if l < last {
            let r = b.read4()?;
            t.absorb(b, b'R', &r);
            next = Some(r);
        } else {
            row = b.readfs(1 << vars)?;
            t.absorbf(b, b'f', &row);
        }
        t.grind(b, v.grind)?;
        let words: Vec<B::W> = (0..v.queries).map(|_| t.index(b)).collect();
        let eq = eq_vector(b, &th);
        let mut tops = vec![];
        let mut folded = vec![];
        let mut bits = vec![];
        for w in &words {
            let ix = b.bits(w, 0, Refused::Tree)?;
            let salt = b.read4()?;
            let col = (0..shape.width(l)).map(|_| b.read()).collect::<Result<Vec<_>, _>>()?;
            let mut m = salt.to_vec();
            m.extend_from_slice(&col);
            while m.len() % 8 != 0 {
                m.push(b.k(K::ZERO));
            }
            let mut cur = b.hash(&m);
            for bit in &ix[..v.strata as usize] {
                let sib = b.read4()?;
                cur = b.node(&cur, &sib, Some(bit));
            }
            tops.push(cur);
            folded.push(if l == 0 {
                b.fdotw(&eq.iter().zip(&col).collect::<Vec<_>>())
            } else {
                let u: Vec<E<B>> = col.chunks(3).map(|c| [c[0].clone(), c[1].clone(), c[2].clone()]).collect();
                fdot_own(b, &eq, &u)
            });
            bits.push(ix);
        }
        for _ in v.strata..v.depth() {
            if tops.len() % 2 == 1 {
                let s = b.read4()?;
                tops.push(s);
            }
            tops = tops.chunks(2).map(|p| b.node(&p[0], &p[1], None)).collect();
        }
        for (x, y) in tops[0].iter().zip(&root) {
            let one = b.k(K::ONE);
            b.check(&[(x.clone(), one)], y, Refused::Tree)?;
        }
        let g = t.challenge(b);
        let gp = powers(b, &g, v.queries);
        let s = fdot_own(b, &gp, &folded);
        claim = b.fadd(&claim, &s);
        for (j, (bits, coef)) in bits.into_iter().zip(gp).enumerate() {
            queries.push(Query { bits, stratum: j as u64, strata: v.strata, coef, vars });
        }
        if let Some(r) = next {
            root = r;
        }
    }
    let (claim, th) = rounds(b, t, shape.left(last) as usize, 2, b'r', claim)?;
    all.splice(0..0, th);
    Ok((claim, queries, all, row, ()))
}

/// The sum over the queries of coef * prod_k (1 + (1 + omega(x >> k)) p_k), three variables at a time: the
/// product of three factors is a sum over the subsets of {k, k+1, k+2} of a word times a product of p's.
fn basis_terms<B: Backend>(b: &mut B, queries: &[Query<B>], p: &[E<B>]) -> E<B> {
    let most = queries.iter().map(|q| q.vars).max().unwrap_or(0);
    // products of the p's of each full or partial group, indexed by the subset
    let mut groups: Vec<Vec<E<B>>> = vec![];
    for g in p[..most].chunks(3) {
        let mut v = vec![b.f(F::ONE)];
        for (k, x) in g.iter().enumerate() {
            let hi: Vec<E<B>> = v.iter().enumerate().map(|(i, e)| if i == 0 { x.clone() } else { b.fmul(e, x) }).collect();
            debug_assert_eq!(v.len(), 1 << k);
            v.extend(hi);
        }
        groups.push(v);
    }
    let one = b.k(K::ONE);
    let mut out = vec![];
    for q in queries {
        let factor = |b: &mut B, k: usize| -> B::W {
            // 1 + omega(x >> k), linear in the bits of x
            let known = b.k(K::ONE + omega((q.stratum << q.strata) >> k));
            let mut terms: Vec<(&B::W, K)> = vec![(&known, K::ONE)];
            for i in k..q.strata as usize {
                terms.push((&q.bits[i], omega(1 << (i - k))));
            }
            b.lin(&terms)
        };
        let mut run = q.coef.clone();
        for (gi, start) in (0..q.vars).step_by(3).enumerate() {
            let n = 3.min(q.vars - start);
            let mut ws = vec![one.clone()];
            for k in 0..n {
                let w = factor(b, start + k);
                let hi: Vec<B::W> = ws.iter().enumerate().map(|(i, e)| if i == 0 { w.clone() } else { b.dot(&[(e.clone(), w.clone())]) }).collect();
                ws.extend(hi);
            }
            let s = b.fdotw(&groups[gi][1..1 << n].iter().zip(&ws[1..]).collect::<Vec<_>>());
            let s = b.one_plus(&s);
            run = b.fmul(&run, &s);
        }
        out.push(run);
    }
    b.fsum(&out.iter().collect::<Vec<_>>())
}

/// The extension of `f` at `p`.
fn extension<B: Backend>(b: &mut B, f: &[E<B>], p: &[E<B>]) -> E<B> {
    let half = p.len().div_ceil(2);
    let lo = eq_vector(b, &p[..half]);
    let hi = eq_vector(b, &p[half..]);
    let inner: Vec<E<B>> = f.chunks(1 << half).map(|c| fdot_own(b, c, &lo)).collect();
    fdot_own(b, &inner, &hi)
}

/// Folds claims about the table of all matrices into one evaluation (section 9). `states` bind the claims.
pub fn fold<B: Backend>(b: &mut B, d: Dims, states: &[&[B::W; 4]], claims: &[Claim<B>]) -> Result<Acc<B>, Refused> {
    let z = b.k(K::ZERO);
    let mut t = Tr::<B>::new([b.k(K(DOM_FOLD)), z.clone(), z.clone(), z]);
    let mut w: Vec<B::W> = states.iter().flat_map(|s| s.iter().cloned()).collect();
    w.extend(claims.iter().flat_map(|c| c.value.iter().cloned()));
    t.absorb(b, b'M', &w);
    let beta = t.challenge(b);
    let mut coefs = vec![b.f(F::ONE)];
    coefs.extend(powers(b, &beta, claims.len() - 1));
    let values: Vec<E<B>> = claims.iter().map(|c| c.value.clone()).collect();
    let claim = {
        let s = fdot_own(b, &coefs[1..], &values[1..]);
        b.fadd(&s, &values[0])
    };
    let (claim, point) = rounds(b, &mut t, d.vars(), 2, b'r', claim)?;
    let value = b.readf()?;
    // the weights at the point
    let (col, rest) = point.split_at(d.cols);
    let (row, rest) = rest.split_at(d.rows);
    let (m, id) = rest.split_at(M_BITS);
    let tables = [eq_vector(b, &col[..6]), eq_vector(b, &row[..6])];
    let mut ws = vec![];
    for (c, coef) in claims.iter().zip(&coefs) {
        let mut f = vec![coef.clone()];
        for (side, x, tab) in [(&c.col, col, &tables[0]), (&c.row, row, &tables[1])] {
            let mut at = 0;
            if let Some(low) = &side.low {
                f.push(fdot_own(b, low, tab));
                at = 6;
            }
            f.extend(side.eq.iter().zip(&x[at..]).map(|(p, x)| eq1(b, p, x)).collect::<Vec<_>>());
            f.extend(x[at + side.eq.len()..].iter().map(|x| b.one_plus(x)).collect::<Vec<_>>());
        }
        for (g, x) in c.m.iter().zip(m).chain(c.id.iter().zip(id)) {
            let v = match g {
                Factor::Eq(p) => eq1(b, p, x),
                Factor::Power(a) => {
                    let a1 = b.one_plus(a);
                    let y = b.fmul(&a1, x);
                    b.one_plus(&y)
                }
            };
            f.push(v);
        }
        ws.push(product(b, f));
    }
    let w = b.fsum(&ws.iter().collect::<Vec<_>>());
    b.fcheck(&[(&w, &value)], &claim, Refused::Fold)?;
    Ok(Acc { point, value })
}

/// Field values and a stream of words: the verifier itself.
pub struct Native<'a> {
    stream: &'a [u64],
}

impl<'a> Native<'a> {
    pub fn new(stream: &'a [u64]) -> Self {
        Native { stream }
    }
    /// Refuses unless every word was read.
    pub fn done(&self) -> Result<(), Refused> {
        if self.stream.is_empty() { Ok(()) } else { Err(Refused::Length) }
    }
}

pub fn to_f(x: &[K; 3]) -> F {
    F(*x)
}

impl Backend for Native<'_> {
    type W = K;
    fn k(&mut self, c: K) -> K {
        c
    }
    fn lin(&mut self, terms: &[(&K, K)]) -> K {
        terms.iter().fold(K::ZERO, |s, (w, c)| s + if *c == K::ONE { **w } else { **w * *c })
    }
    fn read(&mut self) -> Result<K, Refused> {
        let (x, rest) = self.stream.split_first().ok_or(Refused::Length)?;
        self.stream = rest;
        Ok(K(*x))
    }
    fn dot(&mut self, pairs: &[(K, K)]) -> K {
        pairs.iter().fold(K::ZERO, |s, (a, b)| s + *a * *b)
    }
    fn check(&mut self, pairs: &[(K, K)], c: &K, why: Refused) -> Result<(), Refused> {
        if self.dot(pairs) == *c { Ok(()) } else { Err(why) }
    }
    fn bits(&mut self, w: &K, from: u32, why: Refused) -> Result<Vec<K>, Refused> {
        if from > 0 && w.0.trailing_zeros() < from {
            return Err(why);
        }
        Ok((from..64).map(|i| K(w.0 >> i & 1)).collect())
    }
    fn quotients(&mut self, n: &[K; 3], d: &[[K; 3]], why: Refused) -> Result<Vec<[K; 3]>, Refused> {
        if F(*n) == F::ZERO {
            return Err(why);
        }
        // one inverse for all
        let mut run = vec![F::ONE];
        for x in d {
            run.push(run[run.len() - 1] * F(*x));
        }
        let mut inv = run[d.len()].inv().ok_or(why)?;
        let mut out = vec![[K::ZERO; 3]; d.len()];
        for i in (0..d.len()).rev() {
            out[i] = (F(*n) * inv * run[i]).0;
            inv = inv * F(d[i]);
        }
        Ok(out)
    }
    fn hash(&mut self, m: &[K]) -> [K; 4] {
        hash_k(m)
    }
    fn node(&mut self, cur: &[K; 4], sib: &[K; 4], bit: Option<&K>) -> [K; 4] {
        let (l, r) = if bit == Some(&K::ONE) { (sib, cur) } else { (cur, sib) };
        hash_k(&[l[0], l[1], l[2], l[3], r[0], r[1], r[2], r[3]])
    }
}

pub(crate) fn hash_k(m: &[K]) -> [K; 4] {
    let mut buf = [0u8; 1024];
    for (c, w) in buf.chunks_mut(8).zip(m) {
        c.copy_from_slice(&w.0.to_le_bytes());
    }
    let d = blake3::hash(&buf[..8 * m.len()]);
    crate::transcript::words_of(d.as_bytes()).map(K)
}

/// The bits of a known circuit number as factors.
pub fn id_factors<B: Backend>(b: &mut B, id: u64) -> Vec<Factor<B>> {
    (0..ID_BITS).map(|k| Factor::Eq(b.f(F::from_k(K(id >> k & 1))))).collect()
}
