//! One proof of a whole circuit: blocks of BLAKE3 compressions (bit constraints) and glue (product
//! constraints over words), on one committed table. docs/RECURSION-SPEC.md, section 8.
use crate::bits::{self, Triple};
use crate::field::{F, K};
use crate::front::{self, Circuit as Glue};
use crate::merkle::Digest;
use crate::pcs::{self, Shape, Term};
use crate::transcript::Transcript;

/// A table of 2^log_len words. Its last 2^-store part holds words that only the glue uses; every block
/// of 256 words before it (the *hash region*) satisfies the triple. The glue acts on the whole table.
pub struct Circuit<'a> {
    pub log_len: u32,
    pub store: u32,
    pub triple: &'a Triple,
    pub glue: Glue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub root: Digest,
    pub zero: Vec<[F; 3]>,
    pub opened: Vec<F>,
    pub bits: bits::Proof,
    pub table: pcs::Proof,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Shape,
    Glue(front::Refused),
    Bits(bits::Refused),
    Table(pcs::Refused),
}

impl Circuit<'_> {
    fn hash_words(&self) -> usize {
        (1usize << self.log_len) - ((1usize << self.log_len) >> self.store)
    }
    fn fits(&self, shape: &Shape) -> bool {
        shape.log_len == self.log_len && self.glue.log_len == self.log_len && self.log_len >= 9 && self.store <= self.log_len - 8
    }
    pub fn satisfied(&self, z: &[K]) -> bool {
        z.len() == 1 << self.log_len
            && self.glue.satisfied(z)
            && z[..self.hash_words()].chunks(256).all(|b| self.triple.holds(&b.iter().map(|k| k.0).collect::<Vec<_>>()))
    }
}

/// The final linear claim: glue part, bit part scaled by lambda, and the public words.
fn combine(c: &Circuit, lin_glue: F, bits: bits::Claim, mu: F, lambda: F, publics: &[K]) -> (F, Vec<Term>) {
    let value = lin_glue + lambda * bits.value + c.glue.public_value(publics, mu);
    let mut terms = c.glue.public_terms(mu);
    for mut t in bits.terms {
        t.coef = t.coef * lambda;
        terms.push(t);
    }
    (value, terms)
}

pub fn prove(c: &Circuit, shape: &Shape, z: Vec<K>, t: &mut Transcript, seed: &Digest) -> Proof {
    assert!(c.fits(shape) && c.satisfied(&z));
    let base = c.glue.base as usize;
    let publics: Vec<K> = z[base + 1..=base + c.glue.public].to_vec();
    let com = pcs::commit_table(shape, z.clone(), seed);
    let root = com.root;
    t.absorb(b'R', &root);
    let (zero, opened, rho) = front::zero_prove(&c.glue, &z, t);
    let alpha = t.challenge_f();
    let (bp, bc) = bits::prove(c.triple, &z, c.store, t);
    let mu = t.challenge_f();
    let lambda = t.challenge_f();
    let lin = c.glue.linear(&opened, alpha);
    let (value, terms) = combine(c, lin, bc, mu, lambda, &publics);
    let gamma = c.glue.gamma(&rho, alpha);
    let (table, _) = pcs::open(shape, com, &terms, Some(gamma), value, t, seed);
    Proof { root, zero, opened, bits: bp, table }
}

/// `publics`: the words after the constant.
pub fn verify(c: &Circuit, shape: &Shape, publics: &[K], t: &mut Transcript, p: &Proof) -> Result<(), Refused> {
    if !c.fits(shape) || publics.len() != c.glue.public || p.table.root != p.root {
        return Err(Refused::Shape);
    }
    t.absorb(b'R', &p.root);
    let rho = front::zero_verify(&c.glue, t, &p.zero, &p.opened).map_err(Refused::Glue)?;
    let alpha = t.challenge_f();
    let bc = bits::verify(c.triple, c.log_len - 8, c.store, t, &p.bits).map_err(Refused::Bits)?;
    let mu = t.challenge_f();
    let lambda = t.challenge_f();
    let lin = c.glue.linear(&p.opened, alpha);
    let (value, terms) = combine(c, lin, bc, mu, lambda, publics);
    let extra = |pt: &[F]| c.glue.gamma_at(&rho, alpha, pt);
    pcs::check(shape, &terms, &extra, value, t, &p.table).map_err(Refused::Table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::{self, IV};
    use crate::gadget::{constant, lc, Builder, Lc};
    use crate::pcs::Level;

    /// Two chained compressions: the second takes the first's output as chaining value; its first word
    /// is public.
    fn chain(msg: [u64; 8]) -> (crate::gadget::Built, u64) {
        let mut b = Builder::new();
        let m: [Lc; 8] = msg.map(|w| lc(b.alloc(K(w))));
        let iv: [Lc; 4] = std::array::from_fn(|k| constant(K(IV[2 * k] as u64 | (IV[2 * k + 1] as u64) << 32)));
        let o0 = b.compress(&iv, &m, 0, 64, 1 | 2 | 8);
        let cv: [Lc; 4] = std::array::from_fn(|k| lc(o0[k]));
        let o1 = b.compress(&cv, &m, 1, 64, 2);
        let out = b.value(o1[0]).0;
        let p = b.public(out);
        b.equal(&lc(p), &lc(o1[0]));
        (b.finish(), out)
    }
    fn shape(log_len: u32) -> Shape {
        Shape {
            log_len,
            levels: vec![
                Level { kappa: 3, strata: 5, queries: 24, grind: 2 },
                Level { kappa: 2, strata: 3, queries: 20, grind: 2 },
            ],
        }
    }

    #[test]
    fn two_chained_compressions_are_proved_and_lies_are_refused() {
        let msg: [u64; 8] = std::array::from_fn(|i| 0x1111_1111_1111_1111u64.wrapping_mul(i as u64 + 3));
        let (built, out) = chain(msg);
        let c = Circuit { log_len: built.log_len, store: built.store, triple: block::triple(), glue: built.glue };
        assert!(c.satisfied(&built.z));
        let s = shape(built.log_len);
        let p = prove(&c, &s, built.z.clone(), &mut Transcript::new("chain", b""), &[3; 32]);
        assert_eq!(verify(&c, &s, &[K(out)], &mut Transcript::new("chain", b""), &p), Ok(()));
        assert!(verify(&c, &s, &[K(out ^ 1)], &mut Transcript::new("chain", b""), &p).is_err());
        let mut d = p.clone();
        d.bits.sums[5] += F::ONE;
        assert!(verify(&c, &s, &[K(out)], &mut Transcript::new("chain", b""), &d).is_err());
        let mut d = p;
        d.bits.quotient[0] += F::ONE;
        assert!(verify(&c, &s, &[K(out)], &mut Transcript::new("chain", b""), &d).is_err());
    }

    #[test]
    fn a_wrong_witness_is_not_satisfied() {
        let (built, _) = chain([7; 8]);
        let c = Circuit { log_len: built.log_len, store: built.store, triple: block::triple(), glue: built.glue };
        let mut z = built.z.clone();
        z[256 + 100].0 ^= 1;
        assert!(!c.satisfied(&z));
        let mut z = built.z.clone();
        let last = z.len() - 1;
        // a word of the glue region that no constraint reads may change; the constant may not
        z[last].0 ^= 1;
        assert!(c.satisfied(&z));
        let mut z = built.z;
        let base = c.glue.base as usize;
        z[base] = K(2);
        assert!(!c.satisfied(&z));
    }
}
