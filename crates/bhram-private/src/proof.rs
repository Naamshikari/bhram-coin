//! Making and checking the zero-knowledge proof.
//!
//! Plonky3 0.8, hiding FRI over BabyBear with its degree-5 extension,
//! BLAKE3 for commitments and challenges. The parameters and what they
//! are worth are explained in docs/PRIVATE-POOL.md.

use crate::circuit::*;
use crate::error::PoolError;
use crate::trace::{self, Witness};
use p3_air::{Air, BaseAir, DebugConstraintBuilder};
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
use p3_uni_stark::{
    PcsError, QuotientAir, StarkConfig, StarkGenericConfig, SymbolicAirBuilder, VerificationError,
    VerifierConstraintFolder,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use zeroize::Zeroizing;

/// About 155 bits.
pub type Challenge = BinomialExtensionField<BabyBear, 5>;
type LeafHash = SerializingHasher<Blake3>;
type NodeHash = CompressionFunctionFromHasher<Blake3, 2, 32>;
/// Five field elements (155 bits) of salt in every Merkle leaf.
type TraceTree = MerkleTreeHidingMmcs<BabyBear, u8, LeafHash, NodeHash, ChaCha20Rng, 2, 32, 5>;
type FoldTree = ExtensionMmcs<BabyBear, Challenge, TraceTree>;
type Pcs = HidingFriPcs<BabyBear, Radix2DitParallel<BabyBear>, TraceTree, FoldTree, ChaCha20Rng>;
type Challenger = SerializingChallenger32<BabyBear, HashChallenger<u8, Blake3, 32>>;
pub type Config = StarkConfig<Pcs, Challenge, Challenger>;
pub type RawProof = p3_uni_stark::Proof<Config>;

/// FRI rate is 2^-LOG_BLOWUP.
pub const LOG_BLOWUP: usize = 5;
pub const QUERIES: usize = 36;
/// Proof-of-work bits before the queries, before the challenge that
/// batches all openings, and before each folding challenge. The last two
/// cost the prover almost nothing and carry the proof over 100 bits even
/// by the bound of 2020, see [`security_2020`].
pub const QUERY_GRINDING: usize = 20;
pub const BATCH_GRINDING: usize = 14;
pub const FOLD_GRINDING: usize = 8;
/// Trace rows plus the equal number of random rows.
pub const LOG_DEGREE: usize = LOG_ROWS + 1;
const RANDOM_CODEWORDS: usize = 5;
/// Pieces of the quotient.
const CHUNKS: usize = 8;

/// Hard limit, checked before anything is parsed. The largest proof of
/// the right shape, with all queries far apart, is below 164,000 bytes.
pub const MAX_PROOF_BYTES: usize = 170 * 1024;

/// What differs between the circuits of the pool. Everything else, the
/// rate, the salts and the work before the folds, is common to them.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Starts the transcript, so no proof passes for one of another
    /// circuit.
    pub tag: &'static str,
    pub log_rows: usize,
    pub width: usize,
    pub queries: usize,
    pub query_grinding: usize,
    /// Folding rounds by 8, and log2 of the length where they stop.
    pub folds: usize,
    pub log_final: usize,
    pub max_bytes: usize,
}

/// The whole payment in one proof, version 1.
pub const WHOLE: Params = Params {
    tag: "pool-proof-v1",
    log_rows: LOG_ROWS,
    width: col::WIDTH,
    queries: QUERIES,
    query_grinding: QUERY_GRINDING,
    folds: 3,
    log_final: 3,
    max_bytes: MAX_PROOF_BYTES,
};

/// What the library asks of a circuit to prove and to check it.
pub trait Circuit:
    Default
    + QuotientAir<Config>
    + Air<SymbolicAirBuilder<F, Challenge>>
    + for<'a> Air<VerifierConstraintFolder<'a, Config>>
    + for<'a> Air<DebugConstraintBuilder<'a, F>>
{
    const PARAMS: Params;
}
impl Circuit for PoolAir {
    const PARAMS: Params = WHOLE;
}

pub fn fri_parameters<M>(p: &Params, mmcs: M) -> FriParameters<M> {
    FriParameters {
        log_blowup: LOG_BLOWUP,
        log_final_poly_len: p.log_final,
        max_log_arity: 3,
        num_queries: p.queries,
        batch_proof_of_work_bits: BATCH_GRINDING,
        commit_proof_of_work_bits: FOLD_GRINDING,
        query_proof_of_work_bits: p.query_grinding,
        mmcs,
    }
}

fn config(p: &Params, seed: [u8; 32]) -> Config {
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
        fri_parameters(p, FoldTree::new(tree)),
        RANDOM_CODEWORDS,
        ChaCha20Rng::from_rng(&mut rng),
    );
    let start = bhram_core::hash::tagged_hash(p.tag, &[]);
    Config::new(pcs, Challenger::from_hasher(start.to_vec(), hash))
}

/// Encoded proof.
#[derive(Clone, PartialEq, Eq)]
pub struct Proof(pub Vec<u8>);

impl core::fmt::Debug for Proof {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Proof({} bytes)", self.0.len())
    }
}

/// Prove `statement`. `entropy` must be 32 fresh bytes from the operating
/// system. The masks come from a hash of it and of the whole witness and
/// statement, so even a repeated `entropy` never puts the same masks on
/// two different statements.
pub fn prove(
    statement: &Statement,
    witness: &Witness,
    entropy: &[u8; 32],
) -> Result<Proof, PoolError> {
    let trace = trace::generate(
        witness,
        statement.tree,
        statement.value_in,
        statement.value_out,
    );
    let seed = mask_seed(entropy, &trace.values, &statement.context);
    let proof = prove_trace(statement, trace, *seed)?;
    // Never hand out a proof that others would refuse: a wrong witness is
    // reported here instead of as a rejected payment.
    crate::second::verify(statement, &proof)?;
    Ok(proof)
}

pub(crate) fn mask_seed(entropy: &[u8; 32], trace: &[F], context: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut h = blake3::Hasher::new_keyed(entropy);
    h.update(b"BHRAM2 pool masks v1");
    for v in trace {
        h.update(&p3_field::PrimeField32::as_canonical_u32(v).to_le_bytes());
    }
    h.update(context);
    Zeroizing::new(*h.finalize().as_bytes())
}

/// Prove whatever trace is given, right or wrong. The tests use it to
/// play a dishonest prover.
#[doc(hidden)]
pub fn prove_trace(
    statement: &Statement,
    trace: RowMajorMatrix<F>,
    seed: [u8; 32],
) -> Result<Proof, PoolError> {
    let public = statement.to_field().ok_or(PoolError::ValueRange)?;
    prove_circuit::<PoolAir>(&public, trace, seed)
}

/// The same for any circuit of the pool.
#[doc(hidden)]
pub fn prove_circuit<A: Circuit>(
    public: &[F],
    trace: RowMajorMatrix<F>,
    seed: [u8; 32],
) -> Result<Proof, PoolError> {
    let proof = p3_uni_stark::prove(&config(&A::PARAMS, seed), &A::default(), trace, public)
        .map_err(|_| PoolError::Prover)?;
    let bytes = postcard::to_allocvec(&proof).map_err(|_| PoolError::Prover)?;
    if bytes.len() > A::PARAMS.max_bytes {
        return Err(PoolError::Prover);
    }
    Ok(Proof(bytes))
}

/// Why a proof was refused. The names are those of docs/PRIVATE-SPEC.md,
/// so two verifiers can be compared. Callers get [`PoolError::BadProof`]
/// for all of them; a refusal is a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Size,
    ValueRange,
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

impl From<Reason> for PoolError {
    fn from(why: Reason) -> Self {
        match why {
            Reason::ValueRange => Self::ValueRange,
            _ => Self::BadProof,
        }
    }
}

/// This verifier's answer alone; a payment needs [`crate::second::verify`].
/// Time and memory are bounded by [`MAX_PROOF_BYTES`] and the fixed
/// parameters. Never panics: the library documents that hostile input may
/// still make it panic, so that is caught and is a refusal.
pub fn explain(statement: &Statement, proof: &Proof) -> Result<(), Reason> {
    if proof.0.len() > MAX_PROOF_BYTES {
        return Err(Reason::Size);
    }
    let public = statement.to_field().ok_or(Reason::ValueRange)?;
    explain_circuit::<PoolAir>(&public, proof)
}

/// The same for any circuit of the pool.
pub(crate) fn explain_circuit<A: Circuit>(public: &[F], proof: &Proof) -> Result<(), Reason> {
    let params = A::PARAMS;
    if proof.0.len() > params.max_bytes {
        return Err(Reason::Size);
    }
    let check = || -> Result<(), Reason> {
        let raw: RawProof = postcard::from_bytes(&proof.0).map_err(|_| Reason::Encoding)?;
        // One proof, one encoding.
        let again = postcard::to_allocvec(&raw).map_err(|_| Reason::Encoding)?;
        if again != proof.0 {
            return Err(Reason::Encoding);
        }
        // The library takes any number of roots per commitment and only
        // ever looks at the first.
        let c = &raw.commitments;
        let folds = &raw.opening_proof.1.commit_phase_commits;
        if [&c.trace, &c.quotient_chunks]
            .into_iter()
            .chain(&c.random)
            .chain(folds)
            .any(|root| root.num_roots() != 1)
        {
            return Err(Reason::Shape);
        }
        // The height is the prover's claim. The selectors describe
        // exactly 2^log_rows rows, so no other height means anything.
        if raw.degree_bits != params.log_rows + 1 {
            return Err(Reason::Height);
        }
        // The library looks at the shape piece by piece between the other
        // checks. All of it first keeps the rules independent of that.
        if !has_exact_shape(&params, &raw) {
            return Err(Reason::Shape);
        }
        // The verifier uses no randomness; the seed only fills the type.
        let config = config(&params, [0; 32]);
        debug_assert_eq!(config.is_zk(), 1);
        p3_uni_stark::verify(&config, &A::default(), &raw, public).map_err(|e| reason(&e))
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).unwrap_or(Err(Reason::Panic))
}

/// Every list has the one length the parameters allow. Only the number of
/// hashes in the pruned trees depends on the challenges and is left to
/// the library.
fn has_exact_shape(params: &Params, p: &RawProof) -> bool {
    /// Widths of the committed matrices, random codewords included, and
    /// the points each is opened at.
    const MASK: &[usize] = &[2 * RANDOM_CODEWORDS];
    const QUOTIENT: &[usize] = &[2 * RANDOM_CODEWORDS; CHUNKS];
    fn all<T>(list: &[T], len: usize, each: impl Fn(&T) -> bool) -> bool {
        list.len() == len && list.iter().all(each)
    }
    let trace = [params.width + RANDOM_CODEWORDS];
    let trees: [(&[usize], usize); 3] = [(MASK, 1), (&trace, 2), (QUOTIENT, 1)];
    let of = |len: usize| move |v: &Vec<Challenge>| v.len() == len;
    let salts = |s: &Vec<Vec<Vec<F>>>, matrices: usize| {
        all(s, params.queries, |q| all(q, matrices, |m| m.len() == 5))
    };

    let o = &p.opened_values;
    let (codewords, fri) = &p.opening_proof;
    let widths = |tree: usize| trees[tree].0;
    p.commitments.random.is_some()
        && o.trace_local.len() == params.width
        && o.trace_next.as_ref().is_some_and(of(params.width))
        && o.preprocessed.is_none()
        && all(&o.quotient_chunks, CHUNKS, of(5))
        && o.random.as_ref().is_some_and(of(5))
        && codewords.len() == trees.len()
        && codewords.iter().zip(trees).all(|(tree, (widths, points))| {
            all(tree, widths.len(), |matrix| {
                all(matrix, points, of(RANDOM_CODEWORDS))
            })
        })
        && fri.commit_phase_commits.len() == params.folds
        && fri.commit_pow_witnesses.len() == params.folds
        && fri.input_openings.len() == trees.len()
        && fri.input_openings.iter().enumerate().all(|(t, tree)| {
            all(&tree.opened_values, params.queries, |row| {
                row.len() == widths(t).len()
                    && row.iter().zip(widths(t)).all(|(m, w)| m.len() == *w)
            }) && salts(&tree.opening_proof.0, widths(t).len())
        })
        && all(&fri.commit_phase_openings, params.folds, |fold| {
            all(&fold.sibling_values, params.queries, of(7)) && salts(&fold.opening_proof.0, 1)
        })
        && fri.final_poly.len() == 1 << params.log_final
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

/// Proven bits of security (unique decoding, up to the Johnson bound),
/// from the library's own calculator and the real circuit.
#[doc(hidden)]
pub fn security<A: Circuit>() -> (usize, usize, usize) {
    use p3_air::symbolic::AirLayout;
    use p3_uni_stark::{ConjecturedSecurity, OpeningShape, ProvenSecurity, StarkSecurityParams};
    let (p, air) = (A::PARAMS, A::default());
    let log_degree = p.log_rows + 1;
    let fri = fri_parameters(&p, ());
    let config = config(&p, [0; 32]);
    let domain = <Pcs as p3_commit::Pcs<Challenge, Challenger>>::natural_domain_for_degree(
        config.pcs(),
        1 << p.log_rows,
    );
    let layout = AirLayout {
        main_width: BaseAir::<F>::width(&air),
        num_public_values: air.num_public_values(),
        num_periodic_columns: air.num_periodic_columns(),
        ..Default::default()
    };
    // 5 * log2(p), rounded down.
    let field_bits = 154;
    let params = StarkSecurityParams::from_air::<F, Challenge, _>(
        fri.security_regime(),
        &air,
        layout,
        domain,
        field_bits,
        128,
        2,
        OpeningShape::hiding(RANDOM_CODEWORDS),
        fri.grinding_sites(),
    );
    let proven = ProvenSecurity::compute_from_proof(log_degree, &params);
    let conjectured = ConjecturedSecurity::compute_from_params(&params, log_degree);
    (
        proven.unique_decoding_bits,
        proven.list_decoding_bits,
        conjectured.security_bits,
    )
}

/// The same by the oldest bound for this regime, BCIKS20 (ePrint
/// 2020/654, Theorem 8.3 with m = 3), which is quadratic in the domain
/// and has been under review the longest: bits of the batching round, of
/// each folding round, of the queries, and of all of them together.
#[doc(hidden)]
pub fn security_2020(p: &Params) -> [f64; 4] {
    let m = 3.0f64;
    let field = 5.0 * f64::from(p3_field_order()).log2();
    let rate = -(LOG_BLOWUP as f64);
    let domain = (p.log_rows + 1 + LOG_BLOWUP) as f64;
    // (m + 1/2)^7 / (3 rho^1.5) * n^2 / |E|, for a line.
    let gap = field - (7.0 * (m + 0.5).log2() - 3f64.log2() - 1.5 * rate + 2.0 * domain);
    // A curve of degree k - 1 through k words costs k - 1 times as much.
    // Batched by one challenge: the mask, the trace at two points, the
    // pieces of the quotient, all with their random codewords.
    let opened = 10 + 2 * (p.width + RANDOM_CODEWORDS) + 10 * CHUNKS;
    let batch = gap - ((opened - 1) as f64).log2() + BATCH_GRINDING as f64;
    let fold = gap - 7f64.log2() + FOLD_GRINDING as f64;
    let agree = (1.0 + 1.0 / (2.0 * m)).log2() + rate / 2.0;
    let query = p.queries as f64 * -agree + p.query_grinding as f64;
    let sum = -(2f64.powf(-batch) + p.folds as f64 * 2f64.powf(-fold) + 2f64.powf(-query)).log2();
    [batch, fold, query, sum]
}
fn p3_field_order() -> u32 {
    <BabyBear as p3_field::PrimeField32>::ORDER_U32
}
