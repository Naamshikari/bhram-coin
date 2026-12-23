//! Building circuits: hash blocks, words that only the glue uses, and product constraints, together with
//! their witness. docs/RECURSION-SPEC.md, section 8.
use crate::block::{self, CV, IV, IVW, LF, MSG, OUT, TB};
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
    rows: Vec<(Lc, Lc, Lc)>,
}

pub struct Built {
    pub log_blocks: u32,
    pub log_len: u32,
    pub glue: Glue,
    pub z: Vec<K>,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    /// Block 0 is a zero block whose free words hold the constant and the public words.
    pub fn new() -> Builder {
        Builder { blocks: vec![[0; 256]], store: vec![], publics: vec![], rows: vec![] }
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
        assert!(self.publics.len() < 7);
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
        debug_assert_eq!(self.eval(&a) * self.eval(&b), self.eval(&c), "constraint {} does not hold", self.rows.len());
        self.rows.push((a, b, c));
    }
    pub fn assert_zero(&mut self, a: Lc) {
        self.constrain(a, lc(Var::One), vec![]);
    }
    pub fn equal(&mut self, a: &Lc, b: &Lc) {
        self.assert_zero(add(a, b));
    }
    pub fn mul(&mut self, a: &Lc, b: &Lc) -> Var {
        let v = self.eval(a) * self.eval(b);
        let c = self.alloc(v);
        self.constrain(a.clone(), b.clone(), lc(c));
        c
    }
    /// One BLAKE3 compression; returns its 8 output words (64 bytes).
    pub fn compress(&mut self, cv: &[Lc; 4], msg: &[Lc; 8], t: u64, len: u32, flags: u32) -> [Var; 8] {
        let split = |w: K| [w.0 as u32, (w.0 >> 32) as u32];
        let cvv: Vec<u32> = cv.iter().flat_map(|x| split(self.eval(x))).collect();
        let mv: Vec<u32> = msg.iter().flat_map(|x| split(self.eval(x))).collect();
        let w = block::fill(cvv.try_into().unwrap(), mv.try_into().unwrap(), t, len, flags);
        let u = self.blocks.len() as u32;
        self.blocks.push(w);
        let at = |j: usize| lc(Var::Hash(u, j as u8));
        for k in 0..4 {
            self.equal(&at(CV + k), &cv[k]);
        }
        for k in 0..8 {
            self.equal(&at(MSG + k), &msg[k]);
        }
        self.equal(&at(TB), &constant(K(t)));
        self.equal(&at(LF), &constant(K(len as u64 | (flags as u64) << 32)));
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
    /// a * b in F: nine products of words.
    pub fn fmul(&mut self, a: &Fe, b: &Fe) -> Fe {
        let mut c: [Lc; 5] = Default::default();
        for i in 0..3 {
            for j in 0..3 {
                let p = self.mul(&a[i], &b[j]);
                c[i + j].push((p, K::ONE));
            }
        }
        // y^3 = y + 1, y^4 = y^2 + y
        [add(&c[0], &c[3]), add(&add(&c[1], &c[3]), &c[4]), add(&c[2], &c[4])]
    }
    /// The table and the glue: the hash region padded to a power of two of blocks, then the stored words.
    pub fn finish(self) -> Built {
        let log_blocks = self.blocks.len().next_power_of_two().trailing_zeros();
        let base = 256usize << log_blocks;
        let len = (base + self.store.len()).next_power_of_two();
        let log_len = len.trailing_zeros();
        let at = |v: Var| -> u32 {
            match v {
                Var::One => 0,
                Var::Public(i) => 1 + i as u32,
                Var::Hash(u, j) => 256 * u + j as u32,
                Var::Store(i) => base as u32 + i,
            }
        };
        let mut z = vec![K::ZERO; len];
        for (u, b) in self.blocks.iter().enumerate() {
            for (j, w) in b.iter().enumerate() {
                z[256 * u + j] = K(*w);
            }
        }
        z[0] = K::ONE;
        for (i, p) in self.publics.iter().enumerate() {
            z[1 + i] = K(*p);
        }
        for (i, w) in self.store.iter().enumerate() {
            z[base + i] = K(*w);
        }
        let log_c = self.rows.len().max(1).next_power_of_two().trailing_zeros();
        let mut glue = Glue { log_len, log_constraints: log_c, public: self.publics.len(), ..Default::default() };
        for (g, (a, b, c)) in self.rows.iter().enumerate() {
            for (m, side) in [(&mut glue.a, a), (&mut glue.b, b), (&mut glue.c, c)] {
                for &(v, k) in side {
                    m.push((g as u32, at(v), k));
                }
            }
        }
        Built { log_blocks, log_len, glue, z }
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
        let built = b.finish();
        let c = Circuit { log_blocks: built.log_blocks, log_len: built.log_len, triple: crate::block::triple(), glue: built.glue };
        assert!(c.satisfied(&built.z));
        let shape = Shape {
            log_len: built.log_len,
            levels: vec![
                Level { kappa: 4, log_inv_rate: 2, queries: 24, grind: 2 },
                Level { kappa: 3, log_inv_rate: 2, queries: 20, grind: 2 },
            ],
        };
        let pr = circuit::prove(&c, &shape, built.z.clone(), &mut Transcript::new("g", b""), &[2; 32]);
        assert_eq!(circuit::verify(&c, &shape, &[K(pubv)], &mut Transcript::new("g", b""), &pr), Ok(()));
        assert!(circuit::verify(&c, &shape, &[K(pubv ^ 1)], &mut Transcript::new("g", b""), &pr).is_err());
        println!("blocks 2^{}, words 2^{}", built.log_blocks, built.log_len);
    }
}
