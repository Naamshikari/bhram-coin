//! Proving and checking a program with Plonky3's batch STARK.

use crate::tables::{self, FoldAir, PUBLIC_VALUES};
use crate::wires::{Program, Values, E, F};
use p3_air::{Air, BaseAir};
use p3_batch_stark::security::num_batched_openings;
use p3_batch_stark::common::{GlobalPreprocessed, PreprocessedInstanceMeta};
use p3_batch_stark::{prove_batch, verify_batch, BatchProof, CommonData, ProverData, StarkInstance};
use p3_blake3::Blake3;
use p3_challenger::{HashChallenger, SerializingChallenger32};
use p3_commit::ExtensionMmcs;
use p3_dft::Radix2DitParallel;
use p3_field::PrimeCharacteristicRing;
use p3_fri::{FriParameters, TwoAdicFriPcs};
use p3_lookup::{InteractionSymbolicBuilder, Lookups};
use p3_merkle_tree::MerkleTreeMmcs;
use p3_symmetric::{CompressionFunctionFromHasher, MerkleCap, SerializingHasher};
use p3_uni_stark::{OpeningShape, StarkConfig};

type LeafHash = SerializingHasher<Blake3>;
type NodeHash = CompressionFunctionFromHasher<Blake3, 2, 32>;
type Tree = MerkleTreeMmcs<F, u8, LeafHash, NodeHash, 2, 32>;
type FoldTree = ExtensionMmcs<F, E, Tree>;
type Pcs = TwoAdicFriPcs<F, Radix2DitParallel<F>, Tree, FoldTree>;
type Challenger = SerializingChallenger32<F, HashChallenger<u8, Blake3, 32>>;
pub type Config = StarkConfig<Pcs, E, Challenger>;
pub type OuterProof = BatchProof<Config>;

/// FRI settings of the compressed proof. Not a secret and not a choice of
/// the prover: part of the proof system's version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub log_blowup: usize,
    pub queries: usize,
    pub query_grinding: usize,
    pub commit_grinding: usize,
    /// Before the challenge that batches all columns.
    pub batch_grinding: usize,
    /// Each folding divides the length by at most 2^this.
    pub log_arity: usize,
    /// Length of the final polynomial.
    pub log_final: usize,
}

impl Settings {
    pub fn fri<M>(&self, mmcs: M) -> FriParameters<M> {
        FriParameters {
            log_blowup: self.log_blowup,
            log_final_poly_len: self.log_final,
            max_log_arity: self.log_arity,
            num_queries: self.queries,
            batch_proof_of_work_bits: self.batch_grinding,
            commit_proof_of_work_bits: self.commit_grinding,
            query_proof_of_work_bits: self.query_grinding,
            mmcs,
        }
    }
    pub fn config(&self, domain: &[u8; 32]) -> Config {
        let hash = Blake3 {};
        let tree = Tree::new(LeafHash::new(hash), NodeHash::new(hash), 0);
        let pcs = Pcs::new(
            Radix2DitParallel::default(),
            tree.clone(),
            self.fri(FoldTree::new(tree)),
        );
        Config::new(pcs, Challenger::from_hasher(domain.to_vec(), hash))
    }
}

/// Bits of security by p3-security: (unique decoding, up to the Johnson
/// bound), both proven, for tables of these heights.
pub fn security(settings: &Settings, log_rows: &[usize; 6]) -> (f64, f64) {
    use p3_security::grinding::GrindingSites;
    use p3_security::logup::{self, LogUpAir};
    use p3_security::shape::{InstanceShape, StarkAirParams};
    use p3_security::stark::proven_security_report;

    let airs = FoldAir::verifier_side(log_rows);
    let mut batched = 0;
    let mut constraints = 0;
    let mut messages = 0f64;
    let top = log_rows.iter().copied().max().unwrap_or(0);
    for (air, log) in airs.iter().zip(log_rows) {
        let lookups = Lookups::<F>::from_air::<E, FoldAir>(air);
        let layout = p3_air::symbolic::AirLayout::from_air::<F>(air);
        let mut b = InteractionSymbolicBuilder::<F, E>::new(layout);
        air.eval(&mut b);
        constraints += b.base_constraints().len() + lookups.len() + 1;
        messages += lookups.len() as f64 * 2f64.powi(*log as i32 - top as i32);
        batched += num_batched_openings(
            BaseAir::<F>::width(air),
            !BaseAir::<F>::main_next_row_columns(air).is_empty(),
            BaseAir::<F>::preprocessed_width(air),
            false,
            2,
            lookups.len(),
            5,
            OpeningShape::new(),
        );
    }
    let fri = settings.fri(());
    let shape = InstanceShape {
        log_trace_length: top,
        modulus_bits: 154,
        collision_resistance: 128,
        num_batched_functions: batched,
    };
    let air = StarkAirParams {
        num_constraints: constraints,
        max_constraint_degree: 3,
        num_quotient_chunks: 2,
        max_combo: 2,
    };
    let lookups = LogUpAir {
        num_interactions: messages.ceil() as usize,
        max_message_width: 6,
    };
    let grinding = GrindingSites {
        batch_combination: settings.batch_grinding,
        ..GrindingSites::NONE
    };
    let extra: Vec<_> = logup::security_term(&lookups, &shape, &grinding).into_iter().collect();
    let r = proven_security_report(&fri.security_regime(), &air, &shape, &extra, &grinding);
    let johnson = r.ldr.as_ref().map_or(0.0, |l| l.security_bits());
    (r.udr.security_bits(), johnson)
}

/// Values the opening challenge batches, over all tables.
fn batched_openings(log_rows: &[usize; 6]) -> usize {
    FoldAir::verifier_side(log_rows)
        .iter()
        .map(|air| {
            let lookups = Lookups::<F>::from_air::<E, FoldAir>(air);
            num_batched_openings(
                BaseAir::<F>::width(air),
                !BaseAir::<F>::main_next_row_columns(air).is_empty(),
                BaseAir::<F>::preprocessed_width(air),
                false,
                2,
                lookups.len(),
                5,
                OpeningShape::new(),
            )
        })
        .sum()
}

/// Proven bits by the oldest bound for this regime, BCIKS20 (ePrint
/// 2020/654, Theorem 8.3), with the best m: batching, each folding round,
/// the queries, and all of them together. The same arithmetic as the
/// pool's `security_2020`. Left out as far below these: the LogUp and
/// out-of-domain terms (each about rows / |E|, under 2^-130).
pub fn security_2020(settings: &Settings, log_rows: &[usize; 6]) -> [f64; 4] {
    let top = log_rows.iter().copied().max().unwrap_or(0);
    let field = 5.0 * f64::from(<F as p3_field::PrimeField32>::ORDER_U32).log2();
    let rate = -(settings.log_blowup as f64);
    let domain = (top + settings.log_blowup) as f64;
    let rounds = top.saturating_sub(settings.log_final).div_ceil(settings.log_arity) as f64;
    let arity = 2f64.powi(settings.log_arity as i32);
    let batched = batched_openings(log_rows).saturating_sub(1).max(1) as f64;
    let mut best = [0.0; 4];
    for m in 1..64 {
        let m = f64::from(m);
        let gap = field - (7.0 * (m + 0.5).log2() - 3f64.log2() - 1.5 * rate + 2.0 * domain);
        let batch = gap - batched.log2() + settings.batch_grinding as f64;
        let fold = gap - (arity - 1.0).log2() + settings.commit_grinding as f64;
        let agree = (1.0 + 1.0 / (2.0 * m)).log2() + rate / 2.0;
        let query = settings.queries as f64 * -agree + settings.query_grinding as f64;
        let sum = -(2f64.powf(-batch) + rounds * 2f64.powf(-fold) + 2f64.powf(-query)).log2();
        if sum > best[3] {
            best = [batch, fold, query, sum];
        }
    }
    best
}

/// Tables with fixed columns committed: everything a prover needs that is
/// the same for every witness.
pub struct Prover {
    settings: Settings,
    domain: [u8; 32],
    program: Program,
    airs: Vec<FoldAir>,
    data: ProverData<Config>,
}

/// What a verifier needs instead: a digest and six heights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub fixed: [u8; 32],
    pub log_rows: [usize; 6],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemError {
    Prove,
    Refused,
}

impl Prover {
    pub fn new(
        settings: Settings,
        domain: [u8; 32],
        program: Program,
    ) -> Result<Self, SystemError> {
        let airs = tables::prover_side(&program);
        let logs = tables::log_heights(&program);
        let data = ProverData::from_airs_and_degrees(&settings.config(&domain), &airs, &logs)
            .map_err(|_| SystemError::Prove)?;
        Ok(Self { settings, domain, program, airs, data })
    }
    pub fn program(&self) -> &Program {
        &self.program
    }
    pub fn key(&self) -> Result<Key, SystemError> {
        let fixed = self.data.common.preprocessed.as_ref().ok_or(SystemError::Prove)?;
        match fixed.commitment.roots() {
            [root] => Ok(Key {
                fixed: *root,
                log_rows: tables::log_heights(&self.program),
            }),
            _ => Err(SystemError::Prove),
        }
    }
    /// The caller has checked that `values` belong to this program.
    pub fn prove(&self, values: &Values) -> Result<Vec<u8>, SystemError> {
        let traces = tables::traces(&self.program, values);
        let public = public_values(&self.program.public.iter().map(|p| match p {
            crate::wires::Pin::Make(w) | crate::wires::Pin::Read(w) => values.words[*w as usize],
            crate::wires::Pin::None => 0,
        }).collect::<Vec<_>>());
        self.prove_traces(&traces, &public)
    }
    /// Prove whatever is given, right or wrong. The tests use it to play
    /// a dishonest compactor.
    #[doc(hidden)]
    pub fn prove_traces(
        &self,
        traces: &[tables::Matrix],
        public: &[Vec<F>],
    ) -> Result<Vec<u8>, SystemError> {
        let instances: Vec<_> = self
            .airs
            .iter()
            .zip(traces)
            .zip(public)
            .map(|((air, trace), p)| StarkInstance {
                air,
                trace,
                public_values: p.clone(),
            })
            .collect();
        let proof = prove_batch(&self.settings.config(&self.domain), &instances, &self.data)
            .map_err(|_| SystemError::Prove)?;
        postcard::to_allocvec(&proof).map_err(|_| SystemError::Prove)
    }
}

/// Public values of each table: only the last has any.
pub fn public_values(words: &[u32]) -> Vec<Vec<F>> {
    let mut v = vec![vec![]; 5];
    let mut halves: Vec<F> = words
        .iter()
        .flat_map(|w| [F::from_u32(w & 0xffff), F::from_u32(w >> 16)])
        .collect();
    halves.resize(PUBLIC_VALUES, F::ZERO);
    v.push(halves);
    v
}

/// A verifier for one key.
pub struct Verifier {
    config: Config,
    airs: Vec<FoldAir>,
    common: CommonData<Config>,
    log_rows: [usize; 6],
}

impl Verifier {
    pub fn new(settings: Settings, domain: &[u8; 32], key: &Key) -> Result<Self, SystemError> {
        // Heights come from a key in the program, never from a proof.
        if key.log_rows.iter().any(|l| *l > 24 - settings.log_blowup.min(8)) {
            return Err(SystemError::Refused);
        }
        let config = settings.config(domain);
        let airs = FoldAir::verifier_side(&key.log_rows);
        // The lookups depend on the constraints only. Build them the way
        // the prover did, then put the committed fixed columns back.
        let bare: ProverData<Config> =
            ProverData::from_airs_and_degrees(&config, &airs, &key.log_rows)
                .map_err(|_| SystemError::Refused)?;
        let fixed = GlobalPreprocessed {
            commitment: MerkleCap::from([key.fixed].to_vec()),
            instances: airs
                .iter()
                .zip(key.log_rows)
                .enumerate()
                .map(|(i, (air, log))| {
                    Some(PreprocessedInstanceMeta {
                        matrix_index: i,
                        width: BaseAir::<F>::preprocessed_width(air),
                        degree_bits: log,
                    })
                })
                .collect(),
            matrix_to_instance: (0..airs.len()).collect(),
        };
        Ok(Self {
            config,
            common: CommonData::new(Some(fixed), bare.common.lookups),
            airs,
            log_rows: key.log_rows,
        })
    }

    /// Never panics: the library says hostile proofs may, so a panic is
    /// caught and is a refusal.
    pub fn verify(&self, public: &[u32; 8], proof: &[u8]) -> Result<(), SystemError> {
        let check = || -> Result<(), SystemError> {
            let raw: OuterProof = postcard::from_bytes(proof).map_err(|_| SystemError::Refused)?;
            // One proof, one encoding; and heights are the key's.
            let again = postcard::to_allocvec(&raw).map_err(|_| SystemError::Refused)?;
            if again != proof || raw.degree_bits != self.log_rows {
                return Err(SystemError::Refused);
            }
            verify_batch(&self.config, &self.airs, &raw, &public_values(public), &self.common)
                .map_err(|_| SystemError::Refused)
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(check))
            .unwrap_or(Err(SystemError::Refused))
    }
}
