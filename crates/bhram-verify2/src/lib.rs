//! A second verifier of BHRAM 2 private pool proofs, written from
//! `PRIVATE-SPEC.md` and its test vectors only, without reading the first
//! verifier or Plonky3. Test network; no value.
//!
//! `verify(statement, proof bytes)` gives `Ok(())` or the reason of the
//! first failing rule, in the order of section 7.
#![forbid(unsafe_code)]

pub mod air;
pub mod field;
pub mod fri;
pub mod halves;
pub mod hashes;
pub mod merkle;
pub mod proof;
pub mod selfname;
pub mod trace;
pub mod transcript;

use field::{g, E, F};
pub use halves::{
    verify_halves, verify_spend, verify_tap, Half, HalvesStatement, HALVES_STATEMENT_BYTES,
};
use proof::{Dims, Proof};
use trace::Log;
use transcript::{unhex, Transcript, SEED_FRI, SEED_PCS, SEED_STARK};

/// Section 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub root: [u8; 32],
    pub tree: u32,
    pub nullifiers: [[u8; 32]; 2],
    pub commitments: [[u8; 32]; 2],
    pub value_in: u64,
    pub value_out: u64,
    pub context: [u8; 32],
}

/// Section 1a.
pub const STATEMENT_BYTES: usize = 212;
impl Statement {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(STATEMENT_BYTES);
        o.extend_from_slice(&self.root);
        o.extend_from_slice(&self.tree.to_le_bytes());
        for d in self.nullifiers.iter().chain(&self.commitments) {
            o.extend_from_slice(d);
        }
        o.extend_from_slice(&self.value_in.to_le_bytes());
        o.extend_from_slice(&self.value_out.to_le_bytes());
        o.extend_from_slice(&self.context);
        o
    }
    /// `None` unless it is exactly 212 bytes.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let (root, b) = b.split_first_chunk::<32>()?;
        let (tree, b) = b.split_first_chunk::<4>()?;
        let (n0, b) = b.split_first_chunk::<32>()?;
        let (n1, b) = b.split_first_chunk::<32>()?;
        let (c0, b) = b.split_first_chunk::<32>()?;
        let (c1, b) = b.split_first_chunk::<32>()?;
        let (value_in, b) = b.split_first_chunk::<8>()?;
        let (value_out, b) = b.split_first_chunk::<8>()?;
        Some(Statement {
            root: *root,
            tree: u32::from_le_bytes(*tree),
            nullifiers: [*n0, *n1],
            commitments: [*c0, *c1],
            value_in: u64::from_le_bytes(*value_in),
            value_out: u64::from_le_bytes(*value_out),
            context: b.try_into().ok()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Size,
    ValueRange,
    Encoding,
    Shape,
    Height,
    BadChallenge,
    Grinding,
    InputTree,
    FinalPolynomial,
    FoldTree,
    Constraints,
}

impl Reason {
    pub fn name(self) -> &'static str {
        match self {
            Reason::Size => "SIZE",
            Reason::ValueRange => "VALUE_RANGE",
            Reason::Encoding => "ENCODING",
            Reason::Shape => "SHAPE",
            Reason::Height => "HEIGHT",
            Reason::BadChallenge => "BAD_CHALLENGE",
            Reason::Grinding => "GRINDING",
            Reason::InputTree => "INPUT_TREE",
            Reason::FinalPolynomial => "FINAL_POLYNOMIAL",
            Reason::FoldTree => "FOLD_TREE",
            Reason::Constraints => "CONSTRAINTS",
        }
    }
}

pub const MAX_PROOF_BYTES: usize = 174_080;
pub(crate) const VALUE_LIMIT: u64 = 1 << 49;

const PAYMENT: Dims = Dims {
    start: "pool-proof-v1",
    max_bytes: MAX_PROOF_BYTES,
    n: 11,
    cols: air::WIDTH,
    log_blowup: 5,
    folds: &[3, 3, 3],
    final_len: 8,
    queries: 36,
    query_work: 20,
    batch_work: 14,
    fold_work: 8,
    seeds: [SEED_STARK, SEED_PCS, SEED_FRI],
};

pub(crate) fn limbs(d: &[u8; 32], out: &mut Vec<F>) {
    for pair in d.chunks(2) {
        let mut v = 0u64;
        for (i, b) in pair.iter().enumerate() {
            v |= (*b as u64) << (8 * i);
        }
        out.push(F::new(v));
    }
}

/// Section 3: the 102 public values.
pub fn public_values(st: &Statement) -> Result<[F; air::PUBLICS], Reason> {
    if st.value_in >= VALUE_LIMIT || st.value_out >= VALUE_LIMIT {
        return Err(Reason::ValueRange);
    }
    let mut v = Vec::with_capacity(air::PUBLICS);
    limbs(&st.root, &mut v);
    limbs(&st.nullifiers[0], &mut v);
    limbs(&st.nullifiers[1], &mut v);
    limbs(&st.commitments[0], &mut v);
    limbs(&st.commitments[1], &mut v);
    v.push(F::new((st.tree & 0xFFFF) as u64));
    v.push(F::new((st.tree >> 16) as u64));
    v.push(F::new(st.value_in % (1 << 25)));
    v.push(F::new(st.value_in >> 25));
    v.push(F::new(st.value_out % (1 << 25)));
    v.push(F::new(st.value_out >> 25));
    limbs(&st.context, &mut v);
    v.try_into().map_err(|_| Reason::Shape)
}

pub fn verify(st: &Statement, bytes: &[u8]) -> Result<(), Reason> {
    verify_logged(st, bytes, &mut Log::off())
}

/// The same, and `log` gets the items of 7.7.
pub(crate) fn verify_logged(st: &Statement, bytes: &[u8], log: &mut Log) -> Result<(), Reason> {
    // 7.1 Form.
    if bytes.len() > MAX_PROOF_BYTES {
        return Err(Reason::Size);
    }
    let pubv = public_values(st)?;
    check(&PAYMENT, &pubv, bytes, log, &|p, zeta| {
        let cur: &[E; air::WIDTH] = p.trace_zeta.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let next: &[E; air::WIDTH] = p.trace_next.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let sel = air::sel_at(zeta).ok_or(Reason::BadChallenge)?;
        Ok(air::constraints(cur, next, &pubv, &sel))
    })
}

/// The constraints of one kind of proof at zeta, in their order.
type Constraints<'a> = dyn Fn(&Proof, E) -> Result<Vec<E>, Reason> + 'a;

/// Section 7 from the parse on, for any of the three kinds of proof. The
/// caller has checked size and values.
pub(crate) fn check(
    dims: &Dims,
    pubv: &[F],
    bytes: &[u8],
    log: &mut Log,
    constraints: &Constraints,
) -> Result<(), Reason> {
    let raw = proof::parse(bytes)?;
    let p = proof::shape(&raw, dims)?;
    drop(raw);
    log.formed();

    // 7.2 Challenges.
    let seed = |s: &str| unhex(s).unwrap_or_default();
    let [seed_stark, seed_pcs, seed_fri] = dims.seeds;
    let mut t = Transcript::new(dims.start);
    t.absorb_seed(&seed(seed_stark));
    t.absorb(&p.trace_root);
    for v in pubv.iter() {
        t.absorb_f(*v);
    }
    let alpha = t.challenge_e();
    log.e(alpha);
    t.absorb(&p.quotient_root);
    t.absorb(&p.mask_root);
    let zeta = t.challenge_e();
    log.e(zeta);
    let zeta_n = zeta.pow(1 << dims.n);
    if zeta_n == E::ONE {
        return Err(Reason::BadChallenge);
    }
    t.absorb_seed(&seed(seed_pcs));
    let claimed = p
        .mask_zeta
        .iter()
        .chain(p.extra_mask.iter())
        .chain(p.trace_zeta.iter())
        .chain(p.extra_trace_zeta.iter())
        .chain(p.trace_next.iter())
        .chain(p.extra_trace_next.iter())
        .chain(
            p.quotient_zeta
                .iter()
                .zip(p.extra_quotient.iter())
                .flat_map(|(a, b)| a.iter().chain(b.iter())),
        );
    for v in claimed {
        t.absorb_e(*v);
    }
    if !t.work(p.batch_witness, dims.batch_work) {
        return Err(Reason::Grinding);
    }
    let gamma = t.challenge_e();
    log.e(gamma);
    t.absorb_seed(&seed(seed_fri));
    let mut betas = Vec::with_capacity(dims.folds.len());
    for (root, w) in p.fold_roots.iter().zip(p.fold_witnesses.iter()) {
        t.absorb(root);
        if !t.work(*w, dims.fold_work) {
            return Err(Reason::Grinding);
        }
        let beta = t.challenge_e();
        log.e(beta);
        betas.push(beta);
    }
    for c in p.final_poly.iter() {
        t.absorb_e(*c);
    }
    if !t.work(p.query_witness, dims.query_work) {
        return Err(Reason::Grinding);
    }
    let queries: Vec<usize> = (0..dims.queries).map(|_| t.bits(dims.bits()) as usize).collect();
    for q in &queries {
        log.index(*q);
    }

    // 7.4 Input trees: mask, trace, quotient.
    let roots = [p.mask_root, p.trace_root, p.quotient_root];
    for (tree, root) in p.inputs.iter().zip(roots.iter()) {
        let mut leaves = Vec::with_capacity(dims.queries);
        for (q, leaf) in queries.iter().zip(tree.leaves.iter()) {
            let mut b = Vec::new();
            for (row, salt) in leaf.rows.iter().zip(leaf.salts.iter()) {
                for x in row.iter().chain(salt.iter()) {
                    b.extend_from_slice(&x.to_bytes());
                }
            }
            leaves.push((*q, b));
        }
        merkle::check(root, dims.bits(), &leaves, &tree.hashes, Reason::InputTree, log)?;
    }

    // 7.5 Low degree.
    fri::check(dims, &p, &fri::Challenges { zeta, gamma, betas, queries }, log)?;

    // 7.6 Constraints.
    let c = air::combine(&constraints(&p, zeta)?, alpha);
    quotient_matches(dims, &p, c, zeta, zeta_n, log)
}

/// C = Q (zeta^(2^n) - 1), with
/// Q = sum_j Q_j prod_{k != j} Z_k(zeta) / Z_k(s_j), s_j = 31 g(n + 3)^j,
/// Z_k(X) = (X / s_k)^(2^n) - 1.
fn quotient_matches(dims: &Dims, p: &Proof, c: E, zeta: E, zeta_n: E, log: &mut Log) -> Result<(), Reason> {
    let s: Vec<F> = (0..8u64).map(|j| F::new(31).mul(g(dims.n + 3).pow(j))).collect();
    let n = 1u64 << dims.n;
    let z_at_zeta = |kk: usize| -> E {
        let sk = s.get(kk).copied().unwrap_or(F::ONE);
        zeta.mul_f(sk.inv()).pow(n).sub(E::ONE)
    };
    let mut q = E::ZERO;
    for (j, chunk) in p.quotient_zeta.iter().enumerate() {
        let mut qj = E::ZERO;
        let mut xp = E::ONE;
        for v in chunk.iter() {
            qj = qj.add(v.mul(xp));
            xp = xp.mul(E::x());
        }
        let sj = s.get(j).copied().unwrap_or(F::ONE);
        let mut lj = E::ONE;
        for (kk, sk) in s.iter().enumerate() {
            if kk != j {
                let den = sj.mul(sk.inv()).pow(n).sub(F::ONE).inv();
                lj = lj.mul(z_at_zeta(kk)).mul_f(den);
            }
        }
        q = q.add(qj.mul(lj));
    }
    let right = q.mul(zeta_n.sub(E::ONE));
    log.e(c);
    log.e(right);
    if c == right {
        Ok(())
    } else {
        Err(Reason::Constraints)
    }
}
