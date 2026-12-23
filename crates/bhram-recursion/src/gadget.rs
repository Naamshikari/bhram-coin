//! Building circuits: hash blocks, words that only the glue uses, and product constraints, together with
//! their witness. docs/RECURSION-SPEC.md, section 8.
use crate::block::{self, CV, IV, IVW, LF, OUT, TB};
use crate::field::{F, K};
use crate::front::Circuit as Glue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Var {
    One,
    Public(u8),
    Hash(u32, u8),
    Store(u32),
}

/// A linear combination over K.
pub type Lc = Vec<(Var, K)>;

pub fn lc(v: Var) -> Lc {
    vec![(v, K::ONE)]
}
pub fn constant(k: K) -> Lc {
    vec![(Var::One, k)]
}
pub fn add(a: &Lc, b: &Lc) -> Lc {
    a.iter().chain(b).copied().collect()
}
pub fn scale(a: &Lc, k: K) -> Lc {
    a.iter().map(|&(v, c)| (v, c * k)).collect()
}

/// An element of F as three linear combinations.
pub type Fe = [Lc; 3];

pub struct Builder {
    blocks: Vec<[u64; 256]>,
    store: Vec<u64>,
    publics: Vec<u64>,
    rows: Vec<(Vec<(Lc, Lc)>, Lc)>,
}

pub struct Built {
    pub log_len: u32,
    /// The last 2^-store part of the table holds the glue's words.
    pub store: u32,
    pub glue: Glue,
    pub z: Vec<K>,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    pub fn new() -> Builder {
        Builder { blocks: vec![], store: vec![], publics: vec![], rows: vec![] }
    }
    pub fn value(&self, v: Var) -> K {
        K(match v {
            Var::One => 1,
            Var::Public(i) => self.publics[i as usize],
            Var::Hash(u, j) => self.blocks[u as usize][j as usize],
            Var::Store(i) => self.store[i as usize],
        })
    }
    pub fn eval(&self, a: &Lc) -> K {
        a.iter().fold(K::ZERO, |s, &(v, c)| s + c * self.value(v))
    }
    pub fn eval_f(&self, a: &Fe) -> F {
        F([self.eval(&a[0]), self.eval(&a[1]), self.eval(&a[2])])
    }
    pub fn public(&mut self, v: u64) -> Var {
        self.publics.push(v);
        Var::Public(self.publics.len() as u8 - 1)
    }
    pub fn alloc(&mut self, v: K) -> Var {
        self.store.push(v.0);
        Var::Store(self.store.len() as u32 - 1)
    }
    pub fn alloc_f(&mut self, v: F) -> Fe {
        v.0.map(|k| lc(self.alloc(k)))
    }
    pub fn constrain(&mut self, a: Lc, b: Lc, c: Lc) {
        self.constrain_sum(vec![(a, b)], c);
    }
    pub fn assert_zero(&mut self, a: Lc) {
        self.constrain(a, lc(Var::One), vec![]);
    }
    pub fn equal(&mut self, a: &Lc, b: &Lc) {
        self.assert_zero(add(a, b));
    }
    pub fn mul(&mut self, a: &Lc, b: &Lc) -> Var {
        self.dot(&[(a.clone(), b.clone())])
    }
    /// sum of a_i b_i as one new word: one constraint for each eight pairs.
    pub fn dot(&mut self, pairs: &[(Lc, Lc)]) -> Var {
        let mut prev: Option<Var> = None;
        for chunk in pairs.chunks(8) {
            let v = chunk.iter().fold(K::ZERO, |s, (a, b)| s + self.eval(a) * self.eval(b))
                + prev.map_or(K::ZERO, |p| self.value(p));
            let c = self.alloc(v);
            let mut rhs = lc(c);
            if let Some(p) = prev {
                rhs.push((p, K::ONE));
            }
            self.constrain_sum(chunk.to_vec(), rhs);
            prev = Some(c);
        }
        prev.expect("at least one pair")
    }
    /// sum of the products of the pairs equals c.
    pub fn constrain_sum(&mut self, pairs: Vec<(Lc, Lc)>, c: Lc) {
        assert!(!pairs.is_empty() && pairs.len() <= 8);
        debug_assert_eq!(pairs.iter().fold(K::ZERO, |s, (a, b)| s + self.eval(a) * self.eval(b)), self.eval(&c));
        self.rows.push((pairs, c));
    }
    /// One BLAKE3 compression; returns its 8 output words (64 bytes).
    pub fn compress(&mut self, cv: &[Lc; 4], msg: &[Lc; 8], t: u64, len: u32, flags: u32) -> [Var; 8] {
        self.compress_swapped(cv, msg, None, t, len, flags)
    }
    /// A Merkle node: BLAKE3(cur || sib), or BLAKE3(sib || cur) if the bit (a word that is 0 or 1) is 1.
    pub fn node(&mut self, cur: &[Lc; 4], sib: &[Lc; 4], bit: &Lc) -> [Var; 4] {
        let pre: [Lc; 8] = std::array::from_fn(|k| if k < 4 { cur[k].clone() } else { sib[k - 4].clone() });
        let iv: [Lc; 4] = std::array::from_fn(|k| constant(K(IV[2 * k] as u64 | (IV[2 * k + 1] as u64) << 32)));
        let out = self.compress_swapped(&iv, &pre, Some(bit), 0, 64, 1 | 2 | 8);
        std::array::from_fn(|k| out[k])
    }
    /// A compression whose message is `pre`, its halves exchanged if `swap` (a 0/1 word) is 1.
    pub fn compress_swapped(&mut self, cv: &[Lc; 4], pre: &[Lc; 8], swap: Option<&Lc>, t: u64, len: u32, flags: u32) -> [Var; 8] {
        let split = |w: K| [w.0 as u32, (w.0 >> 32) as u32];
        let cvv: Vec<u32> = cv.iter().flat_map(|x| split(self.eval(x))).collect();
        let pv: [u64; 8] = std::array::from_fn(|k| self.eval(&pre[k]).0);
        let s = swap.map_or(false, |x| self.eval(x) == K::ONE);
        let w = block::fill_swapped(pv, s, cvv.try_into().unwrap(), t, len, flags);
        let u = self.blocks.len() as u32;
        self.blocks.push(w);
        let at = |j: usize| lc(Var::Hash(u, j as u8));
        for k in 0..4 {
            self.equal(&at(CV + k), &cv[k]);
        }
        for k in 0..8 {
            self.equal(&at(k), &pre[k]);
        }
        self.equal(&at(TB), &constant(K(t)));
        let mut lfw = constant(K(len as u64 | (flags as u64) << 32));
        if let Some(b) = swap {
            // the bit is 0 or 1, and sits at bit 63 of the word
            self.constrain(b.clone(), b.clone(), b.clone());
            lfw.extend(scale(b, K(1 << 63)));
        }
        self.equal(&at(LF), &lfw);
        for k in 0..2 {
            self.equal(&at(IVW + k), &constant(K(IV[2 * k] as u64 | (IV[2 * k + 1] as u64) << 32)));
        }
        std::array::from_fn(|k| Var::Hash(u, (OUT + k) as u8))
    }
    /// The plain BLAKE3 hash of at most 128 words (one chunk).
    pub fn hash(&mut self, words: &[Lc]) -> [Var; 4] {
        assert!(words.len() <= 128);
        let iv: [Lc; 4] = std::array::from_fn(|k| constant(K(IV[2 * k] as u64 | (IV[2 * k + 1] as u64) << 32)));
        let blocks = words.len().div_ceil(8).max(1);
        let mut cv = iv;
        let mut out = [Var::One; 8];
        for bi in 0..blocks {
            let part = &words[(8 * bi).min(words.len())..(8 * bi + 8).min(words.len())];
            let msg: [Lc; 8] = std::array::from_fn(|k| part.get(k).cloned().unwrap_or_default());
            let last = bi + 1 == blocks;
            let flags = (if bi == 0 { 1 } else { 0 }) | if last { 2 | 8 } else { 0 };
            let len = 8 * part.len() as u32;
            out = self.compress(&cv, &msg, 0, len, flags);
            cv = std::array::from_fn(|k| lc(out[k]));
        }
        std::array::from_fn(|k| out[k])
    }
    /// a * b in F: three sums of products. With y^3 = y + 1 and y^4 = y^2 + y, the coefficients are
    /// c0 + c3, c1 + c3 + c4 and c2 + c4 of the convolution c.
    pub fn fmul(&mut self, a: &Fe, b: &Fe) -> Fe {
        let pairs = |list: &[(usize, usize)]| -> Vec<(Lc, Lc)> { list.iter().map(|&(i, j)| (a[i].clone(), b[j].clone())).collect() };
        // c0 = a0b0, c1 = a0b1 + a1b0, c2 = a0b2 + a1b1 + a2b0, c3 = a1b2 + a2b1, c4 = a2b2
        let r0 = self.dot(&pairs(&[(0, 0), (1, 2), (2, 1)]));
        let r1 = self.dot(&pairs(&[(0, 1), (1, 0), (1, 2), (2, 1), (2, 2)]));
        let r2 = self.dot(&pairs(&[(0, 2), (1, 1), (2, 0), (2, 2)]));
        [lc(r0), lc(r1), lc(r2)]
    }
    /// The table and the glue: hash blocks from the start, the last 2^-store part of the table for the
    /// constant, the public words and the stored words, in that order.
    pub fn finish(self) -> Built {
        let need = 1 + self.publics.len() + self.store.len();
        let hash = 256 * self.blocks.len();
        let mut log_len = 9u32;
        let store = loop {
            let len = 1usize << log_len;
            let fit = (1..=log_len - 8).rev().find(|&k| (len >> k) >= need && len - (len >> k) >= hash);
            if let Some(k) = fit {
                break k;
            }
            log_len += 1;
        };
        let len = 1usize << log_len;
        let base = len - (len >> store);
        let at = |v: Var| -> u32 {
            (match v {
                Var::One => base,
                Var::Public(i) => base + 1 + i as usize,
                Var::Hash(u, j) => 256 * u as usize + j as usize,
                Var::Store(i) => base + 1 + self.publics.len() + i as usize,
            }) as u32
        };
        let mut z = vec![K::ZERO; len];
        for (u, b) in self.blocks.iter().enumerate() {
            for (j, w) in b.iter().enumerate() {
                z[256 * u + j] = K(*w);
            }
        }
        z[base] = K::ONE;
        for (i, p) in self.publics.iter().enumerate() {
            z[base + 1 + i] = K(*p);
        }
        for (i, w) in self.store.iter().enumerate() {
            z[base + 1 + self.publics.len() + i] = K(*w);
        }
        let pairs = self.rows.iter().map(|r| r.0.len()).max().unwrap_or(1);
        let log_c = self.rows.len().max(1).next_power_of_two().trailing_zeros();
        let mut glue = Glue {
            log_len,
            log_constraints: log_c,
            public: self.publics.len(),
            base: base as u32,
            a: vec![vec![]; pairs],
            b: vec![vec![]; pairs],
            c: vec![],
        };
        for (g, (prs, c)) in self.rows.iter().enumerate() {
            for (i, (a, b)) in prs.iter().enumerate() {
                for &(v, k) in a {
                    glue.a[i].push((g as u32, at(v), k));
                }
                for &(v, k) in b {
                    glue.b[i].push((g as u32, at(v), k));
                }
            }
            for &(v, k) in c {
                glue.c.push((g as u32, at(v), k));
            }
        }
        Built { log_len, store, glue, z }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::circuit::{self, Circuit};
    use crate::pcs::{Level, Shape};
    use crate::transcript::{bytes_of, Transcript};

    #[test]
    fn hashes_and_field_products_as_a_circuit() {
        let mut b = Builder::new();
        let words: Vec<u64> = (0..37u64).map(|i| i.wrapping_mul(0x9e37_79b9_7f4a_7c15)).collect();
        let ins: Vec<Lc> = words.iter().map(|&w| lc(b.alloc(K(w)))).collect();
        let d = b.hash(&ins);
        let got: [u64; 4] = d.map(|v| b.value(v).0);
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(bytes_of(&got), *blake3::hash(&bytes).as_bytes());
        let e = b.hash(&[]);
        assert_eq!(bytes_of(&e.map(|v| b.value(v).0)), *blake3::hash(b"").as_bytes());
        let x = F([K(3), K(5), K(7)]);
        let y = F([K(11), K(13), K(17)]);
        let (xa, ya) = (b.alloc_f(x), b.alloc_f(y));
        let p = b.fmul(&xa, &ya);
        assert_eq!(b.eval_f(&p), x * y);
        let pubv = b.value(d[0]).0;
        let pv = b.public(pubv);
        b.equal(&lc(pv), &lc(d[0]));
        // a node with the swap bit set: BLAKE3(sib || cur)
        let cur: [Lc; 4] = std::array::from_fn(|k| lc(d[k]));
        let sib: [Lc; 4] = std::array::from_fn(|k| lc(b.alloc(K(k as u64 + 100))));
        let one = lc(b.alloc(K::ONE));
        let nd = b.node(&cur, &sib, &one);
        let mut nb = vec![];
        for k in 0..4 {
            nb.extend((100 + k as u64).to_le_bytes());
        }
        nb.extend(bytes_of(&got));
        assert_eq!(bytes_of(&nd.map(|v| b.value(v).0)), *blake3::hash(&nb).as_bytes());
        let built = b.finish();
        let c = Circuit { log_len: built.log_len, store: built.store, triple: crate::block::triple(), glue: built.glue };
        assert!(c.satisfied(&built.z));
        let shape = Shape {
            log_len: built.log_len,
            levels: vec![
                Level { kappa: 4, strata: 6, queries: 24, grind: 2 },
                Level { kappa: 3, strata: 3, queries: 20, grind: 2 },
            ],
        };
        let pr = circuit::prove(&c, &shape, built.z.clone(), &mut Transcript::new("g", b""), &[2; 32]);
        assert_eq!(circuit::verify(&c, &shape, &[K(pubv)], &mut Transcript::new("g", b""), &pr), Ok(()));
        assert!(circuit::verify(&c, &shape, &[K(pubv ^ 1)], &mut Transcript::new("g", b""), &pr).is_err());
        println!("words 2^{}, glue in the last 2^-{}", built.log_len, built.store);
    }
}
