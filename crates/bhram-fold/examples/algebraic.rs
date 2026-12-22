//! What an algebraic hash would change, measured. Not part of BHRAM.
//!
//! `algebraic log_blowup queries [wrap]`
//! 1. the pool's circuit proven with Poseidon2 instead of BLAKE3 for its
//!    trees and challenges, same parameters otherwise;
//! 2. the hashing its verifier would need, as a table, proven;
//! 3. with `wrap`: today's BLAKE3 pool proof verified in our circuit, but
//!    the outer proof committed with Poseidon2.
#[path = "../tests/common/mod.rs"]
mod common;
use bhram_fold::inner::{self, PoolProof, Shape};
use bhram_fold::system::{public_values, Settings};
use bhram_fold::tables;
use bhram_fold::wires::{Builder, Pin, E, F};
use bhram_private::circuit::PoolAir;
use bhram_private::proof as pool;
use p3_baby_bear::*;
use p3_batch_stark::{prove_batch, verify_batch, ProverData, StarkInstance};
use p3_challenger::DuplexChallenger;
use p3_commit::ExtensionMmcs;
use p3_dft::Radix2DitParallel;
use p3_field::{Field, PrimeCharacteristicRing, PrimeField32};
use p3_fri::{HidingFriPcs, TwoAdicFriPcs};
use p3_merkle_tree::{MerkleTreeHidingMmcs, MerkleTreeMmcs};
use p3_poseidon2_air::{generate_trace_rows, Poseidon2Air, RoundConstants};
use p3_symmetric::{PaddingFreeSponge, TruncatedPermutation};
use p3_uni_stark::StarkConfig;
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use std::time::Instant;

type P = <F as Field>::Packing;
type Perm = Poseidon2BabyBear<16>;
type Leaf = PaddingFreeSponge<Perm, 16, 8, 8>;
type Node = TruncatedPermutation<Perm, 2, 8, 16>;
type Dft = Radix2DitParallel<F>;
type Challenger = DuplexChallenger<F, Perm, 16, 8>;
type Tree = MerkleTreeMmcs<P, P, Leaf, Node, 2, 8>;
type Outer = StarkConfig<TwoAdicFriPcs<F, Dft, Tree, ExtensionMmcs<F, E, Tree>>, E, Challenger>;
type Hidden = MerkleTreeHidingMmcs<P, P, Leaf, Node, ChaCha20Rng, 2, 8, 5>;
type Inner = StarkConfig<
    HidingFriPcs<F, Dft, Hidden, ExtensionMmcs<F, E, Hidden>, ChaCha20Rng>,
    E,
    Challenger,
>;

fn status(key: &str) -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let l = s.lines().find(|l| l.starts_with(key)).unwrap();
    l.split_whitespace().nth(1).unwrap().parse::<f64>().unwrap() / 1024.0
}
fn cpu() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let f: Vec<&str> = s.rsplit(')').next().unwrap().split_whitespace().collect();
    (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / 100.0
}
fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let (t, c) = (Instant::now(), cpu());
    let out = f();
    println!(
        "{what}: {:.2} s wall, {:.2} s cpu, peak {:.0} MB",
        t.elapsed().as_secs_f64(),
        cpu() - c,
        status("VmHWM")
    );
    out
}

fn main() {
    let arg = |i: usize, d: usize| std::env::args().nth(i).map_or(d, |a| a.parse().unwrap());
    let settings = Settings {
        log_blowup: arg(1, 2),
        queries: arg(2, 84),
        query_grinding: 20,
        commit_grinding: 0,
        batch_grinding: 0,
        log_arity: 3,
        log_final: 5,
    };
    let perm = default_babybear_poseidon2_16();
    let (leaf, node) = (Leaf::new(perm.clone()), Node::new(perm.clone()));
    let outer = {
        let tree = Tree::new(leaf.clone(), node.clone(), 0);
        let fri = settings.fri(ExtensionMmcs::new(tree.clone()));
        Outer::new(TwoAdicFriPcs::new(Dft::default(), tree, fri), Challenger::new(perm.clone()))
    };

    // 1.
    let (s, w) = common::honest(1, [700, 300, 600, 390], 0, 10);
    let trace = bhram_private::trace::generate(&w, s.tree, s.value_in, s.value_out);
    let public: Vec<F> = s.to_field().unwrap();
    let inner = {
        let tree = Hidden::new(leaf, node, 0, ChaCha20Rng::from_seed([1; 32]));
        let fri = pool::fri_parameters(ExtensionMmcs::new(tree.clone()));
        let pcs = HidingFriPcs::new(Dft::default(), tree, fri, 5, ChaCha20Rng::from_seed([2; 32]));
        Inner::new(pcs, Challenger::new(perm))
    };
    let air = PoolAir::default();
    let proof = timed("pool proof with Poseidon2, proving", || {
        p3_uni_stark::prove(&inner, &air, trace, &public).unwrap()
    });
    println!("  {} bytes", postcard::to_allocvec(&proof).unwrap().len());
    timed("  verifying", || p3_uni_stark::verify(&inner, &air, &proof, &public).unwrap());

    // 2. Permutations: leaves of 15, 343, 120 and 45 elements at 8 each,
    // paths of 18 (three trees), 15, 12, 9; and the transcript.
    let per_query = 2 + 43 + 15 + 3 * 18 + 3 * 6 + 15 + 12 + 9;
    let transcript = (766 * 5 + 40 + 102 + 6 * 16usize).div_ceil(8) + 20;
    let count = pool::QUERIES * per_query + transcript;
    let rows = count.next_power_of_two();
    let constants = RoundConstants::new(
        BABYBEAR_POSEIDON2_RC_16_EXTERNAL_INITIAL,
        BABYBEAR_POSEIDON2_RC_16_INTERNAL,
        BABYBEAR_POSEIDON2_RC_16_EXTERNAL_FINAL,
    );
    let air: Poseidon2Air<F, GenericPoseidon2LinearLayersBabyBear, 16, 7, 1, 4, 13> =
        Poseidon2Air::new(constants.clone());
    let inputs = (0..rows)
        .map(|i| core::array::from_fn(|j| F::from_u32((i * 16 + j) as u32)))
        .collect();
    let trace = generate_trace_rows::<F, GenericPoseidon2LinearLayersBabyBear, 16, 7, 1, 4, 13>(
        inputs,
        &constants,
        settings.log_blowup,
    );
    println!("permutations to verify it: {count}, table {rows} rows x {} columns", trace.width);
    let proof = timed("  proving that table", || {
        p3_uni_stark::prove(&outer, &air, trace, &[]).unwrap()
    });
    p3_uni_stark::verify(&outer, &air, &proof, &[]).unwrap();
    println!("  {} bytes", postcard::to_allocvec(&proof).unwrap().len());

    // 3.
    if std::env::args().nth(3).is_none() {
        return;
    }
    let shape = Shape::new().unwrap();
    let (s, p) = common::payment(1);
    let raw: inner::RawProof = postcard::from_bytes(&p.0).unwrap();
    let mut b = Builder::default();
    let words: Vec<_> =
        s.to_field().unwrap().iter().map(|v: &F| b.word(v.to_unique_u32())).collect();
    inner::verify(&mut b, &shape, &words, &PoolProof::new(&shape, &raw).unwrap()).unwrap();
    for w in b.hash(&words) {
        b.publish(w);
    }
    let (program, values) = b.finish().unwrap();
    let out: Vec<u32> = program
        .public
        .iter()
        .map(|p| match p {
            Pin::Make(w) | Pin::Read(w) => values.words[*w as usize],
            Pin::None => 0,
        })
        .collect();
    let public = public_values(&out);
    let airs = tables::prover_side(&program);
    let traces = tables::traces(&program, &values);
    let data = timed("wrap: fixed columns", || {
        ProverData::from_airs_and_degrees(&outer, &airs, &tables::log_heights(&program)).unwrap()
    });
    let instances: Vec<_> = airs
        .iter()
        .zip(&traces)
        .zip(&public)
        .map(|((air, trace), p)| StarkInstance { air, trace, public_values: p.clone() })
        .collect();
    let proof = timed("wrap: BLAKE3 pool proof inside, Poseidon2 outside, proving", || {
        prove_batch(&outer, &instances, &data).unwrap()
    });
    println!("  {} bytes", postcard::to_allocvec(&proof).unwrap().len());
    timed("  verifying", || {
        verify_batch(&outer, &airs, &proof, &public, &data.common).unwrap()
    });
}
