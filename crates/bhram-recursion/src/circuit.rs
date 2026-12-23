//! One proof of a whole circuit: blocks of BLAKE3 compressions (bit constraints) and glue (product
//! constraints over words), on one committed table. docs/RECURSION-SPEC.md, section 8.
use crate::bits::{self, Triple};
use crate::field::{F, K};
use crate::front::{self, Circuit as Glue};
use crate::merkle::Digest;
use crate::pcs::{self, Shape, Term};
use crate::transcript::Transcript;

/// A table of 2^log_len words. Its first 2^log_blocks blocks of 256 words are the *hash region*, where
/// every block satisfies the triple; the rest holds words that only the glue uses. The glue acts on the
/// whole table. Word 0 is the constant 1 and words 1..=public are public (they lie in block 0's free
/// words, so public <= 7).
pub struct Circuit<'a> {
    pub log_blocks: u32,
    pub log_len: u32,
    pub triple: &'a Triple,
    pub glue: Glue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub root: Digest,
    pub zero: Vec<[F; 3]>,
    pub opened: [F; 3],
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
    fn log_len(&self) -> u32 {
        self.log_len
    }
    fn hash_words(&self) -> usize {
        1 << (self.log_blocks + 8)
    }
    fn fits(&self, shape: &Shape) -> bool {
        shape.log_len == self.log_len
            && self.glue.log_len == self.log_len
            && self.log_blocks + 8 <= self.log_len
            && self.glue.public <= 7
    }
    pub fn satisfied(&self, z: &[K]) -> bool {
        z.len() == 1 << self.log_len
            && self.glue.satisfied(z)
            && z[..self.hash_words()].chunks(256).all(|b| self.triple.holds(&b.iter().map(|k| k.0).collect::<Vec<_>>()))
    }
}

/// The final linear claim: glue part, bit part scaled by lambda, and the public words.
fn combine(
    lin_glue: F,
    bits: bits::Claim,
    mu: F,
    lambda: F,
    publics: &[K],
    m: u32,
) -> (F, Vec<Term>) {
    let mut value = lin_glue + lambda * bits.value;
    let mut w = mu;
    for p in publics {
        value += w.scale(*p);
        w = w * mu;
    }
    let mut terms = front::public_terms_of(m, publics.len(), mu);
    for mut t in bits.terms {
        t.coef = t.coef * lambda;
        // zero outside the hash region: the variables above it must be 0
        while t.factors.len() < m as usize {
            t.factors.push((F::ONE, F::ONE));
        }
        terms.push(t);
    }
    (value, terms)
}

pub fn prove(c: &Circuit, shape: &Shape, z: Vec<K>, t: &mut Transcript, seed: &Digest) -> Proof {
    assert!(c.fits(shape) && c.satisfied(&z));
    let publics: Vec<K> = z[..=c.glue.public].to_vec();
    let com = pcs::commit_table(shape, z.clone(), seed);
    let root = com.root;
    t.absorb(b'R', &root);
    let (zero, opened, rho) = front::zero_prove(&c.glue, &z, t);
    let alpha = t.challenge_f();
    let (bp, bc) = bits::prove(c.triple, &z[..c.hash_words()], t);
    let mu = t.challenge_f();
    let lambda = t.challenge_f();
    let lin = opened[0] + alpha * opened[1] + alpha * alpha * opened[2];
    let (value, terms) = combine(lin, bc, mu, lambda, &publics, c.log_len());
    let gamma = front::gamma_parts(&c.glue, &rho, alpha);
    let (table, _) = pcs::open(shape, com, &terms, Some(gamma), value, t, seed);
    Proof { root, zero, opened, bits: bp, table }
}

/// `publics`: words 1..=public.
pub fn verify(c: &Circuit, shape: &Shape, publics: &[K], t: &mut Transcript, p: &Proof) -> Result<(), Refused> {
    if !c.fits(shape) || publics.len() != c.glue.public || p.table.root != p.root {
        return Err(Refused::Shape);
    }
    t.absorb(b'R', &p.root);
    let rho = front::zero_verify(&c.glue, t, &p.zero, &p.opened).map_err(Refused::Glue)?;
    let alpha = t.challenge_f();
    let bc = bits::verify(c.triple, c.log_blocks, t, &p.bits).map_err(Refused::Bits)?;
    let mu = t.challenge_f();
    let lambda = t.challenge_f();
    let [a, b, cc] = p.opened;
    let lin = a + alpha * b + alpha * alpha * cc;
    let all: Vec<K> = std::iter::once(K::ONE).chain(publics.iter().copied()).collect();
    let (value, terms) = combine(lin, bc, mu, lambda, &all, c.log_len());
    let extra = |pt: &[F]| front::gamma_at(&c.glue, &rho, alpha, pt);
    pcs::check(shape, &terms, &extra, value, t, &p.table).map_err(Refused::Table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::{self, IV, IVW, OUT};
    use crate::pcs::Level;

    /// Block 0 hashes 64 bytes; block 1 compresses again with block 0's output as chaining value; word 1
    /// (public) is the first 8 bytes of block 1's output. Blocks 2 and 3 are zero.
    fn chain(msg: [u32; 16]) -> (Vec<K>, Glue) {
        let b0 = block::fill(IV, msg, 0, 64, 1 | 2 | 8);
        let h: [u32; 8] = std::array::from_fn(|i| block::output(&b0)[i]);
        let b1 = block::fill(h, msg, 1, 64, 2);
        let mut z = vec![0u64; 1024];
        z[..256].copy_from_slice(&b0);
        z[256..512].copy_from_slice(&b1);
        z[0] = 1;
        z[1] = b1[OUT];
        let z: Vec<K> = z.into_iter().map(K).collect();
        let one = K::ONE;
        let mut g = Glue { log_len: 10, log_constraints: 4, public: 1, ..Default::default() };
        let mut row = 0u32;
        let mut linear = |g: &mut Glue, terms: &[(u32, K)]| {
            for &(w, k) in terms {
                g.a.push((row, w, k));
            }
            g.b.push((row, 0, one));
            row += 1;
        };
        let iv = |k: usize| K(IV[2 * k] as u64 | (IV[2 * k + 1] as u64) << 32);
        for blk in [0u32, 256] {
            for k in 0..2 {
                linear(&mut g, &[(blk + (IVW + k) as u32, one), (0, iv(k))]);
            }
        }
        // block 0's chaining value is IV, block 1's is block 0's output
        for k in 0..4 {
            linear(&mut g, &[((block::CV + k) as u32, one), (0, iv(k))]);
            linear(&mut g, &[(256 + (block::CV + k) as u32, one), ((OUT + k) as u32, one)]);
        }
        linear(&mut g, &[(1, one), (256 + OUT as u32, one)]);
        assert!(row <= 16);
        (z, g)
    }
    fn shape() -> Shape {
        Shape {
            log_len: 10,
            levels: vec![
                Level { kappa: 3, log_inv_rate: 2, queries: 24, grind: 2 },
                Level { kappa: 2, log_inv_rate: 2, queries: 20, grind: 2 },
            ],
        }
    }

    #[test]
    fn two_chained_compressions_are_proved_and_lies_are_refused() {
        let msg: [u32; 16] = std::array::from_fn(|i| 0x1111_1111u32.wrapping_mul(i as u32 + 3));
        let (z, glue) = chain(msg);
        let c = Circuit { log_blocks: 2, log_len: 10, triple: block::triple(), glue };
        assert!(c.satisfied(&z));
        let pubs = [z[1]];
        let p = prove(&c, &shape(), z.clone(), &mut Transcript::new("chain", b""), &[3; 32]);
        assert_eq!(verify(&c, &shape(), &pubs, &mut Transcript::new("chain", b""), &p), Ok(()));
        assert!(verify(&c, &shape(), &[z[1] + K::ONE], &mut Transcript::new("chain", b""), &p).is_err());
        let mut d = p.clone();
        d.bits.sums[5] += F::ONE;
        assert!(verify(&c, &shape(), &pubs, &mut Transcript::new("chain", b""), &d).is_err());
        let mut d = p;
        d.bits.quotient[0] += F::ONE;
        assert!(verify(&c, &shape(), &pubs, &mut Transcript::new("chain", b""), &d).is_err());
    }

    #[test]
    fn a_wrong_witness_is_not_satisfied() {
        let msg = [7u32; 16];
        let (mut z, glue) = chain(msg);
        let c = Circuit { log_blocks: 2, log_len: 10, triple: block::triple(), glue };
        z[256 + 100].0 ^= 1;
        assert!(!c.satisfied(&z));
        let (mut z, glue) = chain(msg);
        let c = Circuit { log_blocks: 2, log_len: 10, triple: block::triple(), glue };
        z[1].0 ^= 1;
        assert!(!c.satisfied(&z));
    }
}
