//! Building circuits: hash blocks, words that only the glue uses, and product constraints, together with
//! their witness; and [`Circuit`], the backend with which [`crate::verify`] builds the circuit that checks a
//! proof. docs/RECURSION-SPEC.md, sections 5, 8 and 10.
use crate::block::{self, CV, IV, IVW, LF, OUT, TB};
use crate::field::{F, K};
use crate::table::Entry;
use crate::verify::{Backend, Refused, System, PUBLIC};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Var {
    One,
    Public(u8),
    /// Word of a hash block.
    Hash(u32, u8),
    /// A new word: it lives in the first hash block that has it as a message word, or among the glue's words.
    Free(u32),
}

/// A linear combination over K, sorted by variable, each once and with a coefficient that is not 0.
pub type Lc = Vec<(Var, K)>;

pub fn lc(v: Var) -> Lc {
    vec![(v, K::ONE)]
}
pub fn constant(k: K) -> Lc {
    norm(vec![(Var::One, k)])
}
fn norm(mut v: Lc) -> Lc {
    v.sort_unstable_by_key(|x| x.0);
    v.dedup_by(|b, a| {
        let same = a.0 == b.0;
        if same {
            a.1 += b.1;
        }
        same
    });
    v.retain(|x| x.1 != K::ZERO);
    v
}
pub fn add(a: &Lc, b: &Lc) -> Lc {
    norm(a.iter().chain(b).copied().collect())
}
pub fn scale(a: &Lc, k: K) -> Lc {
    norm(a.iter().map(|&(v, c)| (v, c * k)).collect())
}
/// The value of a combination that is a constant.
fn known(a: &Lc) -> Option<K> {
    match a[..] {
        [] => Some(K::ZERO),
        [(Var::One, k)] => Some(k),
        _ => None,
    }
}

/// A constraint: the sum of the products equals the combination.
type Row = (Vec<(Lc, Lc)>, Lc);

/// What a constraint is there for. Tests show for each group a lie that no other group notices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// The words around a hash block: chaining value, message, counter, length, flags, constants.
    Wire,
    /// A word is 0 or 1.
    Bit,
    /// A new word is a sum of products, a sum of bits, a quotient.
    Value,
    /// A refusal of the verifier.
    Check(Refused),
    Public,
}

#[derive(Default)]
pub struct Builder {
    blocks: Vec<[u64; 256]>,
    free: Vec<(u64, Option<(u32, u8)>)>,
    publics: Vec<u64>,
    rows: Vec<Row>,
    /// For each constraint its group.
    groups: Vec<Group>,
    group: Option<Group>,
}

/// A circuit's matrices and a witness.
pub struct Built {
    pub entries: Vec<Entry>,
    pub z: Vec<K>,
}

/// What a circuit needs of its system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub blocks: usize,
    pub glue_words: usize,
    pub constraints: usize,
}

const fn iv(k: usize) -> K {
    K(IV[2 * k] as u64 | (IV[2 * k + 1] as u64) << 32)
}
const IVS: [K; 4] = [iv(0), iv(1), iv(2), iv(3)];

impl Builder {
    pub fn new() -> Builder {
        Builder::default()
    }
    pub fn value(&self, v: Var) -> K {
        K(match v {
            Var::One => 1,
            Var::Public(i) => self.publics[i as usize],
            Var::Hash(u, j) => self.blocks[u as usize][j as usize],
            Var::Free(i) => self.free[i as usize].0,
        })
    }
    pub fn eval(&self, a: &Lc) -> K {
        a.iter().fold(K::ZERO, |s, &(v, c)| s + if c == K::ONE { self.value(v) } else { c * self.value(v) })
    }
    fn products(&self, p: &[(Lc, Lc)]) -> K {
        p.iter().fold(K::ZERO, |s, (a, b)| s + self.eval(a) * self.eval(b))
    }
    fn push(&mut self, r: Row) {
        self.rows.push(r);
        self.groups.push(self.group.unwrap_or(Group::Value));
    }
    /// Runs f with its constraints in group g, but for those that have one of their own.
    fn within<T>(&mut self, g: Group, f: impl FnOnce(&mut Self) -> T) -> T {
        let old = self.group.replace(g);
        let x = f(self);
        self.group = old;
        x
    }
    /// The groups of the constraints that the values do not satisfy.
    pub fn violated(&self) -> std::collections::BTreeSet<Group> {
        let bad = |r: &Row| self.products(&r.0) != self.eval(&r.1);
        self.rows.iter().zip(&self.groups).filter(|(r, _)| bad(r)).map(|(_, g)| *g).collect()
    }
    /// Gives a word another value: for tests.
    pub fn set(&mut self, v: Var, k: K) {
        match v {
            Var::One => {}
            Var::Public(i) => self.publics[i as usize] = k.0,
            Var::Hash(u, j) => self.blocks[u as usize][j as usize] = k.0,
            Var::Free(i) => self.free[i as usize].0 = k.0,
        }
    }
    fn uses(&self) -> std::collections::HashMap<Var, usize> {
        let mut n = std::collections::HashMap::new();
        for (p, c) in &self.rows {
            p.iter().flat_map(|(a, b)| [a, b]).chain([c]).flatten().for_each(|x| *n.entry(x.0).or_insert(0) += 1);
        }
        n
    }
    /// Neighbouring bits, lower first, that only their own constraint and one sum have: for tests.
    pub fn bits_with_no_other_use(&self) -> Vec<(Var, Var)> {
        let n = self.uses();
        let bits: Vec<Var> = self.rows.iter().zip(&self.groups).filter(|(_, g)| **g == Group::Bit).map(|(r, _)| r.1[0].0).collect();
        // three times in its own constraint and once in the sum
        let lone = |v: &Var| n[v] == 4;
        bits.windows(2)
            .filter(|w| lone(&w[0]) && lone(&w[1]) && matches!((w[0], w[1]), (Var::Free(a), Var::Free(b)) if b == a + 1))
            .map(|w| (w[0], w[1]))
            .collect()
    }
    /// The last word that a sum of products defines: for tests.
    pub fn last_product(&self) -> Var {
        let r = self.rows.iter().zip(&self.groups).rev().find(|(r, g)| **g == Group::Value && !r.0.is_empty());
        r.expect("a product").0 .1.iter().map(|x| x.0).max().expect("a new word")
    }
    /// The next public word.
    pub fn public(&mut self, a: &Lc) {
        self.publics.push(self.eval(a).0);
        let p = lc(Var::Public(self.publics.len() as u8 - 1));
        self.within(Group::Public, |b| b.equal(&p, a));
    }
    pub fn alloc(&mut self, v: K) -> Var {
        self.free.push((v.0, None));
        Var::Free(self.free.len() as u32 - 1)
    }
    pub fn zero(&mut self, a: Lc) {
        if !a.is_empty() {
            self.push((vec![], a));
        }
    }
    pub fn equal(&mut self, a: &Lc, b: &Lc) {
        self.zero(add(a, b));
    }
    /// Pairs without a constant side, and the sum of the others as a combination.
    fn split(pairs: &[(Lc, Lc)]) -> (Vec<(Lc, Lc)>, Lc) {
        let (mut real, mut linear) = (vec![], vec![]);
        for (a, b) in pairs {
            match (known(a), known(b)) {
                (Some(k), _) => linear.extend(scale(b, k)),
                (_, Some(k)) => linear.extend(scale(a, k)),
                _ => real.push((a.clone(), b.clone())),
            }
        }
        (real, norm(linear))
    }
    /// Constrains sum of pairs = c, by sums of eight.
    pub fn sum_is(&mut self, pairs: &[(Lc, Lc)], c: &Lc) {
        let (real, linear) = Self::split(pairs);
        let mut rest = add(c, &linear);
        let mut chunks = real.chunks(8).peekable();
        if chunks.peek().is_none() {
            return self.zero(rest);
        }
        while let Some(p) = chunks.next() {
            if chunks.peek().is_none() {
                self.push((p.to_vec(), std::mem::take(&mut rest)));
            } else {
                let part = lc(self.alloc(self.products(p)));
                self.push((p.to_vec(), part.clone()));
                rest = add(&rest, &part);
            }
        }
    }
    pub fn dot(&mut self, pairs: &[(Lc, Lc)]) -> Lc {
        let (real, linear) = Self::split(pairs);
        if real.is_empty() {
            return linear;
        }
        let v = self.products(&real) + self.eval(&linear);
        let v = lc(self.alloc(v));
        self.sum_is(&real, &add(&v, &linear));
        v
    }
    /// A word that is 0 or 1.
    pub fn bit(&mut self, v: bool) -> Var {
        let x = self.alloc(K(v as u64));
        self.within(Group::Bit, |b| b.push((vec![(lc(x), lc(x))], lc(x))));
        x
    }
    /// A compression whose message is `pre`, its halves exchanged if `swap`, which must be 0 or 1, is 1.
    pub fn compress(&mut self, cv: &[Lc; 4], pre: &[Lc; 8], swap: Option<&Lc>, t: u64, len: u32, flags: u32) -> [Lc; 8] {
        let halves = |w: K| [w.0 as u32, (w.0 >> 32) as u32];
        let cvv: Vec<u32> = cv.iter().flat_map(|x| halves(self.eval(x))).collect();
        let pv: [u64; 8] = std::array::from_fn(|k| self.eval(&pre[k]).0);
        let s = swap.is_some_and(|x| self.eval(x) == K::ONE);
        let u = self.blocks.len() as u32;
        self.blocks.push(block::fill_swapped(pv, s, cvv.try_into().unwrap(), t, len, flags));
        let at = |j: usize| lc(Var::Hash(u, j as u8));
        let old = self.group.replace(Group::Wire);
        for k in 0..4 {
            self.equal(&at(CV + k), &cv[k]);
        }
        for (k, p) in pre.iter().enumerate() {
            if let [(Var::Free(i), K::ONE)] = p[..] {
                let place = &mut self.free[i as usize].1;
                if place.is_none() {
                    *place = Some((u, k as u8));
                    continue;
                }
            }
            self.equal(&at(k), p);
        }
        self.equal(&at(TB), &constant(K(t)));
        let mut lf = constant(K(len as u64 | (flags as u64) << 32));
        if let Some(b) = swap {
            // the bit sits at bit 63 of the word
            lf = add(&lf, &scale(b, K(1 << 63)));
        }
        self.equal(&at(LF), &lf);
        for k in 0..2 {
            self.equal(&at(IVW + k), &constant(IVS[k]));
        }
        self.group = old;
        std::array::from_fn(|k| at(OUT + k))
    }
    /// The plain BLAKE3 hash of at most 128 words (one chunk).
    pub fn hash(&mut self, words: &[Lc]) -> [Lc; 4] {
        self.hash_bytes(words, 8 * words.len())
    }
    /// The plain BLAKE3 hash of the first `len` bytes of the words, at most 1024; the bytes after them in the
    /// last word must be 0.
    pub fn hash_bytes(&mut self, words: &[Lc], len: usize) -> [Lc; 4] {
        self.keyed(IVS.map(constant), 0, words, len)
    }
    /// BLAKE3 keyed hash of the first `len` bytes of the words, as [`Self::hash_bytes`].
    pub fn keyed_hash(&mut self, key: &[Lc; 4], words: &[Lc], len: usize) -> [Lc; 4] {
        self.keyed(key.clone(), 16, words, len)
    }
    fn keyed(&mut self, mut cv: [Lc; 4], mode: u32, words: &[Lc], len: usize) -> [Lc; 4] {
        assert!(len <= 1024 && words.len() == len.div_ceil(8));
        let blocks = len.div_ceil(64).max(1);
        for i in 0..blocks {
            let msg: [Lc; 8] = std::array::from_fn(|k| words.get(8 * i + k).cloned().unwrap_or_default());
            let last = i + 1 == blocks;
            let flags = mode | (i == 0) as u32 | if last { 2 | 8 } else { 0 };
            let out = self.compress(&cv, &msg, None, 0, if last { len - 64 * i } else { 64 } as u32, flags);
            cv = std::array::from_fn(|k| out[k].clone());
        }
        cv
    }
    /// The keyed hash of 64 bytes `cur || sib`, or `sib || cur` if `swap`, which must be 0 or 1, is 1.
    pub fn keyed_node(&mut self, key: &[Lc; 4], cur: &[Lc; 4], sib: &[Lc; 4], swap: Option<&Lc>) -> [Lc; 4] {
        let pre: [Lc; 8] = std::array::from_fn(|k| if k < 4 { cur[k].clone() } else { sib[k - 4].clone() });
        let out = self.compress(key, &pre, swap, 0, 64, 1 | 2 | 8 | 16);
        std::array::from_fn(|k| out[k].clone())
    }
    pub fn size(&self) -> Size {
        Size {
            blocks: self.blocks.len(),
            glue_words: 1 + PUBLIC + self.free.iter().filter(|x| x.1.is_none()).count(),
            constraints: self.rows.len(),
        }
    }
    /// The matrices and the witness laid out for `sys`: hash blocks from the start; from word `base` the
    /// constant, the public words and the glue's words. `None` if the circuit does not fit.
    pub fn finish(self, sys: &System) -> Option<Built> {
        let (size, base, len) = (self.size(), sys.base(), 1usize << sys.log_len());
        let pairs = self.rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
        if self.publics.len() != PUBLIC || size.glue_words > len - base || 256 * size.blocks > base || size.constraints > 1 << sys.log_c || pairs > sys.pairs {
            return None;
        }
        let mut z = vec![K::ZERO; len];
        for (b, z) in self.blocks.iter().zip(z.chunks_mut(256)) {
            z.iter_mut().zip(b).for_each(|(z, w)| *z = K(*w));
        }
        z[base] = K::ONE;
        z[base + 1..].iter_mut().zip(&self.publics).for_each(|(z, p)| *z = K(*p));
        let mut next = base + 1 + PUBLIC;
        let places: Vec<u32> = self
            .free
            .iter()
            .map(|(v, place)| match place {
                Some((u, j)) => 256 * u + *j as u32,
                None => {
                    z[next] = K(*v);
                    next += 1;
                    next as u32 - 1
                }
            })
            .collect();
        let at = |v: Var| match v {
            Var::One => base as u32,
            Var::Public(i) => base as u32 + 1 + i as u32,
            Var::Hash(u, j) => 256 * u + j as u32,
            Var::Free(i) => places[i as usize],
        };
        let mut entries = vec![];
        // constraints with more products first: the prover's vectors for the later products are short
        let mut rows: Vec<&Row> = self.rows.iter().collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.0.len()));
        for (g, (pairs, c)) in rows.into_iter().enumerate() {
            let mut put = |m: usize, a: &Lc| entries.extend(a.iter().map(|&(v, k)| Entry { m: m as u8, row: g as u32, col: at(v), k }));
            put(0, c);
            for (i, (a, b)) in pairs.iter().enumerate() {
                put(2 * i + 1, a);
                put(2 * i + 2, b);
            }
        }
        entries.sort_unstable();
        Some(Built { entries, z })
    }
}

/// The verifier's backend that builds a circuit, reading the witness's proofs from a stream.
pub struct Circuit {
    pub b: Builder,
    stream: Vec<u64>,
    at: usize,
    bits: HashSet<Var>,
    /// Refuse as soon as a check fails.
    strict: bool,
}

impl Circuit {
    pub fn new(stream: &[u64]) -> Self {
        Circuit { b: Builder::new(), stream: stream.to_vec(), at: 0, bits: HashSet::new(), strict: true }
    }
    /// Refuses nothing, and reads 0 after the stream's end. With an empty stream this gives the matrices, which
    /// do not depend on what is read; with a false proof, what a lying prover would have.
    pub fn lenient(stream: &[u64]) -> Self {
        let mut c = Circuit::new(stream);
        c.strict = false;
        c
    }
    /// More words to read, after those before.
    pub fn then(&mut self, stream: &[u64]) {
        self.stream.extend(stream);
    }
    pub fn done(&self) -> Result<(), Refused> {
        if self.at == self.stream.len() { Ok(()) } else { Err(Refused::Length) }
    }
}

impl Backend for Circuit {
    type W = Lc;
    fn k(&mut self, c: K) -> Lc {
        constant(c)
    }
    fn lin(&mut self, terms: &[(&Lc, K)]) -> Lc {
        norm(terms.iter().flat_map(|(w, c)| w.iter().map(move |&(v, k)| (v, if *c == K::ONE { k } else { k * *c }))).collect())
    }
    fn read(&mut self) -> Result<Lc, Refused> {
        let x = match self.stream.get(self.at) {
            Some(x) => {
                self.at += 1;
                *x
            }
            None if self.strict => return Err(Refused::Length),
            None => 0,
        };
        Ok(lc(self.b.alloc(K(x))))
    }
    fn dot(&mut self, pairs: &[(Lc, Lc)]) -> Lc {
        self.b.dot(pairs)
    }
    fn check(&mut self, pairs: &[(Lc, Lc)], c: &Lc, why: Refused) -> Result<(), Refused> {
        if self.strict && self.b.products(pairs) != self.b.eval(c) {
            return Err(why);
        }
        self.b.within(Group::Check(why), |b| b.sum_is(pairs, c));
        Ok(())
    }
    fn bits(&mut self, w: &Lc, from: u32, why: Refused) -> Result<Vec<Lc>, Refused> {
        let v = self.b.eval(w).0;
        if self.strict && from > 0 && v.trailing_zeros() < from {
            return Err(why);
        }
        let mut all = w.clone();
        let mut out = vec![];
        for i in from..64 {
            let x = self.b.bit(v >> i & 1 == 1);
            self.bits.insert(x);
            all.push((x, K(1 << i)));
            out.push(lc(x));
        }
        let g = if from > 0 { Group::Check(why) } else { Group::Value };
        self.b.within(g, |b| b.zero(norm(all)));
        Ok(out)
    }
    fn quotients(&mut self, n: &[Lc; 3], d: &[[Lc; 3]], why: Refused) -> Result<Vec<[Lc; 3]>, Refused> {
        let value = |b: &Builder, x: &[Lc; 3]| F([b.eval(&x[0]), b.eval(&x[1]), b.eval(&x[2])]);
        let nv = value(&self.b, n);
        let lenient = !self.strict;
        let inverse = |x: F| x.inv().or(lenient.then_some(F::ZERO)).ok_or(why);
        // n has an inverse, so it is not 0
        let inv = inverse(nv)?;
        let inv = inv.0.map(|k| lc(self.b.alloc(k)));
        let one = self.f(F::ONE);
        self.fcheck(&[(n, &inv)], &one, why)?;
        let mut out = vec![];
        for d in d {
            let q = nv * inverse(value(&self.b, d))?;
            let q = q.0.map(|k| lc(self.b.alloc(k)));
            self.fcheck(&[(d, &q)], n, why)?;
            out.push(q);
        }
        Ok(out)
    }
    fn hash(&mut self, m: &[Lc]) -> [Lc; 4] {
        self.b.hash(m)
    }
    fn node(&mut self, cur: &[Lc; 4], sib: &[Lc; 4], bit: Option<&Lc>) -> [Lc; 4] {
        assert!(bit.is_none_or(|b| b.len() == 1 && b[0].1 == K::ONE && self.bits.contains(&b[0].0)), "a word from `bits`");
        let pre: [Lc; 8] = std::array::from_fn(|k| if k < 4 { cur[k].clone() } else { sib[k - 4].clone() });
        let out = self.b.compress(&IVS.map(constant), &pre, bit, 0, 64, 1 | 2 | 8);
        std::array::from_fn(|k| out[k].clone())
    }
}
