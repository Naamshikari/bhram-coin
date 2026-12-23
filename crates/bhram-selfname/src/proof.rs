//! Making and checking the arming proof. Configuration as in
//! bhram-private: Plonky3 0.8, hiding FRI over BabyBear with its degree-5
//! extension, BLAKE3 commitments and challenges, rate 1/16, 44 queries.
//! Circuit, rate, queries, grinding and the start tag differ.

use crate::circuit::*;
use crate::error::Error;
use crate::trace::{self, Witness};
use p3_baby_bear::BabyBear;
use p3_blake3::Blake3;
use p3_challenger::{HashChallenger, SerializingChallenger32};
use p3_commit::ExtensionMmcs;
use p3_dft::Radix2DitParallel;
use p3_field::extension::BinomialExtensionField;
use p3_fri::verifier::FriError;
use p3_fri::{FriParameters, HidingFriPcs};
use p3_matrix::dense::RowMajorMatrix;
use p3_merkle_tree::{MerkleTreeError, MerkleTreeHidingMmcs, PrunedProofError};
use p3_symmetric::{CompressionFunctionFromHasher, SerializingHasher};
use p3_uni_stark::{PcsError, StarkConfig, StarkGenericConfig, VerificationError};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use zeroize::Zeroizing;

pub type Challenge = BinomialExtensionField<BabyBear, 5>;
type LeafHash = SerializingHasher<Blake3>;
type NodeHash = CompressionFunctionFromHasher<Blake3, 2, 32>;
type TraceTree = MerkleTreeHidingMmcs<BabyBear, u8, LeafHash, NodeHash, ChaCha20Rng, 2, 32, 5>;
type FoldTree = ExtensionMmcs<BabyBear, Challenge, TraceTree>;
type Pcs = HidingFriPcs<BabyBear, Radix2DitParallel<BabyBear>, TraceTree, FoldTree, ChaCha20Rng>;
type Challenger = SerializingChallenger32<BabyBear, HashChallenger<u8, Blake3, 32>>;
pub type Config = StarkConfig<Pcs, Challenge, Challenger>;
pub type RawProof = p3_uni_stark::Proof<Config>;

pub const QUERY_GRINDING: usize = 20;
/// Work before the batching and the folding challenges. It costs the prover
/// a few hundredths of a second and carries the proof over 101 bits by the
/// bound of 2020 with fewer queries, see [`security_2020`].
pub const BATCH_GRINDING: usize = 16;
pub const FOLD_GRINDING: usize = 12;
const RANDOM_CODEWORDS: usize = 5;
/// Hard limit, checked before anything is parsed. The largest proof of
/// the right shape, with all queries far apart, is below 220,000 bytes.
pub const MAX_PROOF_BYTES: usize = 220 * 1024;
/// It travels behind a proof of the pool, whose length takes four bytes.
const _: () = assert!(
    4 + bhram_private::proof::MAX_PROOF_BYTES + MAX_PROOF_BYTES
        <= bhram_core::params::MAX_MODULE_PROOF_BYTES
);

pub fn fri_parameters<M>(shape: Shape, mmcs: M) -> FriParameters<M> {
    FriParameters {
        log_blowup: shape.log_blowup,
        log_final_poly_len: LOG_FINAL,
        max_log_arity: LOG_ARITY,
        num_queries: shape.queries,
        batch_proof_of_work_bits: BATCH_GRINDING,
        commit_proof_of_work_bits: FOLD_GRINDING,
        query_proof_of_work_bits: QUERY_GRINDING,
        mmcs,
    }
}

#[doc(hidden)]
pub fn config(shape: Shape, seed: [u8; 32]) -> Config {
    let mut rng = ChaCha20Rng::from_seed(seed);
    let hash = Blake3 {};
    let tree = TraceTree::new(
        LeafHash::new(hash),
        NodeHash::new(hash),
        0,
        ChaCha20Rng::from_rng(&mut rng),
    );
    let pcs = Pcs::new(
        Radix2DitParallel::default(),
        tree.clone(),
        fri_parameters(shape, FoldTree::new(tree)),
        RANDOM_CODEWORDS,
        ChaCha20Rng::from_rng(&mut rng),
    );
    let start = bhram_core::hash::tagged_hash("selfname-arm-proof-v1", &[]);
    Config::new(pcs, Challenger::from_hasher(start.to_vec(), hash))
}

#[derive(Clone, PartialEq, Eq)]
pub struct Proof(pub Vec<u8>);
impl core::fmt::Debug for Proof {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Proof({} bytes)", self.0.len())
    }
}

/// Prove an arming. The statement is computed from the witness; the
/// caller supplies only the context. `entropy`: 32 fresh bytes from the
/// operating system, mixed with the whole witness for the masks.
pub fn prove(
    shape: Shape,
    witness: &Witness,
    context: [u8; 32],
    entropy: &[u8; 32],
) -> Result<(Statement, Proof), Error> {
    let (trace, r, bond_root, tag) =
        trace::generate(shape, witness).ok_or(Error::Rule("witness does not fit"))?;
    let statement = Statement {
        r,
        bond_root,
        tag,
        epoch: witness.epoch,
        context,
    };
    let mut h = blake3::Hasher::new_keyed(entropy);
    h.update(b"BHRAM2 selfname masks v1");
    for v in &trace.values {
        h.update(&p3_field::PrimeField32::as_canonical_u32(v).to_le_bytes());
    }
    h.update(&context);
    let seed = Zeroizing::new(*h.finalize().as_bytes());
    let proof = prove_trace(shape, &statement, trace, *seed)?;
    if shape == Shape::V1 {
        // Never hand out what the ledger would refuse.
        crate::second::verify(&statement, &proof)?;
    } else {
        verify(shape, &statement, &proof)?;
    }
    Ok((statement, proof))
}

/// Prove any trace, right or wrong. Tests use it as a dishonest prover.
#[doc(hidden)]
pub fn prove_trace(
    shape: Shape,
    statement: &Statement,
    trace: RowMajorMatrix<F>,
    seed: [u8; 32],
) -> Result<Proof, Error> {
    let public = statement.to_field();
    let air = ArmAir::new(shape);
    let run = || p3_uni_stark::prove(&config(shape, seed), &air, trace, &public);
    let proof = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .map_err(|_| Error::Prover)?
        .map_err(|_| Error::Prover)?;
    let bytes = postcard::to_allocvec(&proof).map_err(|_| Error::Prover)?;
    if bytes.len() > MAX_PROOF_BYTES {
        return Err(Error::Prover);
    }
    Ok(Proof(bytes))
}

/// Why a proof was refused. The names are those of docs/SELFNAME-SPEC.md,
/// so two verifiers can be compared; callers get [`Error::BadProof`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Size,
    Encoding,
    Shape,
    Height,
    Grinding,
    InputTree,
    FinalPolynomial,
    FoldTree,
    Constraints,
    /// A challenge fell on a point where the check is undefined. Chance
    /// below 2^-100; no known proof does it.
    BadChallenge,
    /// The library panicked. No known proof does it.
    Panic,
}

/// Never panics; a panic inside the library is a refusal.
pub fn verify(shape: Shape, statement: &Statement, proof: &Proof) -> Result<(), Error> {
    explain(shape, statement, proof).map_err(|_| Error::BadProof)
}

/// This verifier's answer alone, with the reason; an arming needs
/// [`crate::second::verify`]. The order of the first checks is the
/// one of bhram-private, for the reasons given there: one proof has one
/// encoding, the library never looks at a second root, and the height is
/// only the prover's claim.
pub fn explain(shape: Shape, statement: &Statement, proof: &Proof) -> Result<(), Reason> {
    if proof.0.len() > MAX_PROOF_BYTES {
        return Err(Reason::Size);
    }
    let public = statement.to_field();
    let check = || -> Result<(), Reason> {
        let raw: RawProof = postcard::from_bytes(&proof.0).map_err(|_| Reason::Encoding)?;
        let again = postcard::to_allocvec(&raw).map_err(|_| Reason::Encoding)?;
        if again != proof.0 {
            return Err(Reason::Encoding);
        }
        let c = &raw.commitments;
        if [&c.trace, &c.quotient_chunks]
            .into_iter()
            .chain(&c.random)
            .chain(&raw.opening_proof.1.commit_phase_commits)
            .any(|root| root.num_roots() != 1)
        {
            return Err(Reason::Shape);
        }
        if raw.degree_bits != shape.log_rows() + 1 {
            return Err(Reason::Height);
        }
        if !has_exact_shape(shape, &raw) {
            return Err(Reason::Shape);
        }
        let config = config(shape, [0; 32]);
        p3_uni_stark::verify(&config, &ArmAir::new(shape), &raw, &public).map_err(|e| reason(&e))
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).unwrap_or(Err(Reason::Panic))
}

/// Pieces of the quotient.
const CHUNKS: usize = 8;
const LOG_FINAL: usize = 3;
const LOG_ARITY: usize = 3;

/// Every list has the one length the parameters allow. Only the number of
/// hashes in the pruned trees depends on the challenges and is left to
/// the library.
fn has_exact_shape(shape: Shape, p: &RawProof) -> bool {
    /// Widths of the committed matrices, random codewords included, and
    /// the points each is opened at.
    const MASK: &[usize] = &[2 * RANDOM_CODEWORDS];
    const TRACE: &[usize] = &[col::WIDTH + RANDOM_CODEWORDS];
    const QUOTIENT: &[usize] = &[2 * RANDOM_CODEWORDS; CHUNKS];
    const TREES: [(&[usize], usize); 3] = [(MASK, 1), (TRACE, 2), (QUOTIENT, 1)];
    fn all<T>(list: &[T], len: usize, each: impl Fn(&T) -> bool) -> bool {
        list.len() == len && list.iter().all(each)
    }
    let of = |len: usize| move |v: &Vec<Challenge>| v.len() == len;
    let salts = |s: &Vec<Vec<Vec<F>>>, matrices: usize| {
        all(s, shape.queries, |q| all(q, matrices, |m| m.len() == 5))
    };
    // How much each round folds, by powers of two; the last does the rest.
    let bits = (shape.log_rows() + 1).saturating_sub(LOG_FINAL);
    let folds = bits.div_ceil(LOG_ARITY);
    let siblings = |round: usize| (1 << LOG_ARITY.min(bits - LOG_ARITY * round)) - 1;

    let o = &p.opened_values;
    let (codewords, fri) = &p.opening_proof;
    p.commitments.random.is_some()
        && o.trace_local.len() == col::WIDTH
        && o.trace_next.as_ref().is_some_and(of(col::WIDTH))
        && o.preprocessed.is_none()
        && all(&o.quotient_chunks, CHUNKS, of(5))
        && o.random.as_ref().is_some_and(of(5))
        && codewords.len() == TREES.len()
        && codewords.iter().zip(TREES).all(|(tree, (widths, points))| {
            all(tree, widths.len(), |matrix| {
                all(matrix, points, of(RANDOM_CODEWORDS))
            })
        })
        && fri.commit_phase_commits.len() == folds
        && fri.commit_pow_witnesses.len() == folds
        && fri.input_openings.len() == TREES.len()
        && fri
            .input_openings
            .iter()
            .zip(TREES)
            .all(|(tree, (widths, _))| {
                all(&tree.opened_values, shape.queries, |row| {
                    row.len() == widths.len() && row.iter().zip(widths).all(|(m, w)| m.len() == *w)
                }) && salts(&tree.opening_proof.0, widths.len())
            })
        && fri.commit_phase_openings.len() == folds
        && fri.commit_phase_openings.iter().enumerate().all(|(r, fold)| {
            all(&fold.sibling_values, shape.queries, of(siblings(r)))
                && salts(&fold.opening_proof.0, 1)
        })
        && fri.final_poly.len() == 1 << LOG_FINAL
        && p.ood_pow_witness == p3_field::PrimeCharacteristicRing::ZERO
}

fn reason(e: &VerificationError<PcsError<Config>>) -> Reason {
    let tree = |e: &MerkleTreeError, wrong: Reason| match e {
        MerkleTreeError::CapMismatch
        | MerkleTreeError::MalformedPrunedProof(
            PrunedProofError::InconsistentDuplicateOpenings { .. }
            | PrunedProofError::InconsistentGroupOpening { .. },
        ) => wrong,
        _ => Reason::Shape,
    };
    match e {
        VerificationError::OodEvaluationMismatch { .. } => Reason::Constraints,
        VerificationError::OodPointInDomain => Reason::BadChallenge,
        VerificationError::InvalidOpeningArgument(e) => match e {
            FriError::InvalidPowWitness(_) => Reason::Grinding,
            FriError::FinalPolyMismatch => Reason::FinalPolynomial,
            FriError::OpeningPointMatchesQueryPoint { .. } => Reason::BadChallenge,
            FriError::InputError(e) => tree(e, Reason::InputTree),
            FriError::CommitPhaseMmcsError(e) => tree(e, Reason::FoldTree),
            _ => Reason::Shape,
        },
        _ => Reason::Shape,
    }
}

/// Proven bits (unique decoding, Johnson bound) and conjectured bits, from
/// Plonky3's own calculator on this circuit.
pub fn security(shape: Shape) -> (usize, usize, usize) {
    use p3_air::symbolic::AirLayout;
    use p3_air::BaseAir;
    use p3_uni_stark::{ConjecturedSecurity, OpeningShape, ProvenSecurity, StarkSecurityParams};
    let air = ArmAir::new(shape);
    let fri = fri_parameters(shape, ());
    let config = config(shape, [0; 32]);
    let domain = <Pcs as p3_commit::Pcs<Challenge, Challenger>>::natural_domain_for_degree(
        config.pcs(),
        shape.rows(),
    );
    let layout = AirLayout {
        main_width: BaseAir::<F>::width(&air),
        num_public_values: air.num_public_values(),
        num_periodic_columns: air.num_periodic_columns(),
        ..Default::default()
    };
    let params = StarkSecurityParams::from_air::<F, Challenge, _>(
        fri.security_regime(),
        &air,
        layout,
        domain,
        154,
        128,
        2,
        OpeningShape::hiding(RANDOM_CODEWORDS),
        fri.grinding_sites(),
    );
    let log_degree = shape.log_rows() + 1;
    let proven = ProvenSecurity::compute_from_proof(log_degree, &params);
    let conjectured = ConjecturedSecurity::compute_from_params(&params, log_degree);
    (
        proven.unique_decoding_bits,
        proven.list_decoding_bits,
        conjectured.security_bits,
    )
}

/// The same by the oldest bound for this regime, BCIKS20 (ePrint 2020/654,
/// Theorem 8.3), as in bhram-private: bits of the batching round, of each
/// folding round, of the queries, and of all of them together. The bound
/// holds for every slack `m` of at least 3; this takes the best.
#[doc(hidden)]
pub fn security_2020(shape: Shape) -> [f64; 4] {
    let bits = |m: f64| {
        let field = 5.0 * f64::from(<BabyBear as p3_field::PrimeField32>::ORDER_U32).log2();
        let rate = -(shape.log_blowup as f64);
        let degree = shape.log_rows() + 1;
        let domain = (degree + shape.log_blowup) as f64;
        let folds = (degree - LOG_FINAL).div_ceil(LOG_ARITY) as f64;
        // Mask 10, trace at two points, quotient chunks 8 of 10.
        let opened = 10 + 2 * (col::WIDTH + RANDOM_CODEWORDS) + 80;
        let gap = field - (7.0 * (m + 0.5).log2() - 3f64.log2() - 1.5 * rate + 2.0 * domain);
        let batch = gap - ((opened - 1) as f64).log2() + BATCH_GRINDING as f64;
        let fold = gap - 7f64.log2() + FOLD_GRINDING as f64;
        let agree = (1.0 + 1.0 / (2.0 * m)).log2() + rate / 2.0;
        let query = shape.queries as f64 * -agree + QUERY_GRINDING as f64;
        let sum = -(2f64.powf(-batch) + folds * 2f64.powf(-fold) + 2f64.powf(-query)).log2();
        [batch, fold, query, sum]
    };
    (3..30)
        .map(|m| bits(f64::from(m)))
        .fold([0.0; 4], |best, b| if b[3] > best[3] { b } else { best })
}
