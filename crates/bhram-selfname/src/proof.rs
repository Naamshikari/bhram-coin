//! Making and checking the arming proof. Configuration as in
//! bhram-private: Plonky3 0.8, hiding FRI over BabyBear with its degree-5
//! extension, BLAKE3 commitments and challenges, rate 1/16, 41 queries,
//! grinding as there. Circuit, rate, queries and the start tag differ.

use crate::circuit::*;
use crate::error::Error;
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
/// As in the private pool after design check P1: work against the batching
/// step, the weakest one under the older proofs.
pub const BATCH_GRINDING: usize = 12;
pub const FOLD_GRINDING: usize = 4;
const RANDOM_CODEWORDS: usize = 5;
/// Hard limit, checked before anything is parsed.
pub const MAX_PROOF_BYTES: usize = 200 * 1024;
/// It travels behind a proof of the pool, whose length takes four bytes.
const _: () = assert!(
    4 + bhram_private::proof::MAX_PROOF_BYTES + MAX_PROOF_BYTES
        <= bhram_core::params::MAX_MODULE_PROOF_BYTES
);

pub fn fri_parameters<M>(shape: Shape, mmcs: M) -> FriParameters<M> {
    FriParameters {
        log_blowup: shape.log_blowup,
        log_final_poly_len: 3,
        max_log_arity: 3,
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
    verify(shape, &statement, &proof)?;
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

/// Never panics; a panic inside the library is a refusal.
pub fn verify(shape: Shape, statement: &Statement, proof: &Proof) -> Result<(), Error> {
    if proof.0.len() > MAX_PROOF_BYTES {
        return Err(Error::BadProof);
    }
    let public = statement.to_field();
    let check = || -> Result<(), Error> {
        let raw: RawProof = postcard::from_bytes(&proof.0).map_err(|_| Error::BadProof)?;
        let again = postcard::to_allocvec(&raw).map_err(|_| Error::BadProof)?;
        if again != proof.0 || raw.degree_bits != shape.log_rows() + 1 {
            return Err(Error::BadProof);
        }
        let config = config(shape, [0; 32]);
        p3_uni_stark::verify(&config, &ArmAir::new(shape), &raw, &public)
            .map_err(|_| Error::BadProof)
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).unwrap_or(Err(Error::BadProof))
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
