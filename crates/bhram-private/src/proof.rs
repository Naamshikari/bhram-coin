//! Making and checking the zero-knowledge proof.
//!
//! Plonky3 0.8, hiding FRI over BabyBear with its degree-5 extension,
//! BLAKE3 for commitments and challenges. The parameters and what they
//! are worth are explained in docs/PRIVATE-POOL.md.

use crate::circuit::*;
use crate::error::PoolError;
use crate::trace::{self, Witness};
use p3_baby_bear::BabyBear;
use p3_blake3::Blake3;
use p3_challenger::{HashChallenger, SerializingChallenger32};
use p3_commit::ExtensionMmcs;
use p3_dft::Radix2DitParallel;
use p3_field::extension::BinomialExtensionField;
use p3_fri::{FriParameters, HidingFriPcs};
use p3_matrix::dense::RowMajorMatrix;
use p3_merkle_tree::MerkleTreeHidingMmcs;
use p3_symmetric::{CompressionFunctionFromHasher, SerializingHasher};
use p3_uni_stark::{StarkConfig, StarkGenericConfig};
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
type RawProof = p3_uni_stark::Proof<Config>;

/// FRI rate is 2^-LOG_BLOWUP.
pub const LOG_BLOWUP: usize = 6;
pub const QUERIES: usize = 28;
pub const QUERY_GRINDING: usize = 20;
/// Trace rows plus the equal number of random rows.
pub const LOG_DEGREE: usize = LOG_ROWS + 1;
const RANDOM_CODEWORDS: usize = 5;

/// Hard limit, checked before anything is parsed.
pub const MAX_PROOF_BYTES: usize = 150 * 1024;

pub fn fri_parameters<M>(mmcs: M) -> FriParameters<M> {
    FriParameters {
        log_blowup: LOG_BLOWUP,
        log_final_poly_len: 3,
        max_log_arity: 3,
        num_queries: QUERIES,
        batch_proof_of_work_bits: 0,
        commit_proof_of_work_bits: 0,
        query_proof_of_work_bits: QUERY_GRINDING,
        mmcs,
    }
}

/// Public for measuring other circuits with the same parameters.
#[doc(hidden)]
pub fn config(seed: [u8; 32]) -> Config {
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
        fri_parameters(FoldTree::new(tree)),
        RANDOM_CODEWORDS,
        ChaCha20Rng::from_rng(&mut rng),
    );
    let start = bhram_core::hash::tagged_hash("pool-proof-v1", &[]);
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
    let mut h = blake3::Hasher::new_keyed(entropy);
    h.update(b"BHRAM2 pool masks v1");
    for v in &trace.values {
        h.update(&p3_field::PrimeField32::as_canonical_u32(v).to_le_bytes());
    }
    h.update(&statement.context);
    let seed = Zeroizing::new(*h.finalize().as_bytes());
    let proof = prove_trace(statement, trace, *seed)?;
    // Never hand out a proof that others would refuse: a wrong witness is
    // reported here instead of as a rejected payment.
    verify(statement, &proof)?;
    Ok(proof)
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
    let proof = p3_uni_stark::prove(&config(seed), &PoolAir::default(), trace, &public)
        .map_err(|_| PoolError::Prover)?;
    let bytes = postcard::to_allocvec(&proof).map_err(|_| PoolError::Prover)?;
    if bytes.len() > MAX_PROOF_BYTES {
        return Err(PoolError::Prover);
    }
    Ok(Proof(bytes))
}

/// Check a proof. Time and memory are bounded by [`MAX_PROOF_BYTES`] and
/// the fixed parameters. Never panics: the library documents that hostile
/// input may still make it panic, so that is caught and is a refusal.
pub fn verify(statement: &Statement, proof: &Proof) -> Result<(), PoolError> {
    if proof.0.len() > MAX_PROOF_BYTES {
        return Err(PoolError::BadProof);
    }
    let public = statement.to_field().ok_or(PoolError::ValueRange)?;
    let check = || -> Result<(), PoolError> {
        let raw: RawProof = postcard::from_bytes(&proof.0).map_err(|_| PoolError::BadProof)?;
        // One proof, one encoding.
        let again = postcard::to_allocvec(&raw).map_err(|_| PoolError::BadProof)?;
        // The height is the prover's claim. The selectors describe
        // exactly 2^LOG_ROWS rows, so no other height means anything.
        if again != proof.0 || raw.degree_bits != LOG_DEGREE {
            return Err(PoolError::BadProof);
        }
        // The verifier uses no randomness; the seed only fills the type.
        let config = config([0; 32]);
        debug_assert_eq!(config.is_zk(), 1);
        p3_uni_stark::verify(&config, &PoolAir::default(), &raw, &public)
            .map_err(|_| PoolError::BadProof)
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).unwrap_or(Err(PoolError::BadProof))
}

/// Proven bits of security (unique decoding, up to the Johnson bound),
/// from the library's own calculator and the real circuit.
#[doc(hidden)]
pub fn security() -> (usize, usize, usize) {
    use p3_air::symbolic::AirLayout;
    use p3_air::BaseAir;
    use p3_uni_stark::{
        ConjecturedSecurity, OpeningShape, ProvenSecurity, StarkSecurityParams,
    };
    let air = PoolAir::default();
    let fri = fri_parameters(());
    let config = config([0; 32]);
    let domain = <Pcs as p3_commit::Pcs<Challenge, Challenger>>::natural_domain_for_degree(
        config.pcs(),
        ROWS,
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
    let proven = ProvenSecurity::compute_from_proof(LOG_DEGREE, &params);
    let conjectured = ConjecturedSecurity::compute_from_params(&params, LOG_DEGREE);
    (
        proven.unique_decoding_bits,
        proven.list_decoding_bits,
        conjectured.security_bits,
    )
}
