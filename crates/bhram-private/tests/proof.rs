//! Real proofs: honest ones verify, a dishonest prover is refused, and
//! nothing about a proof can be moved to another statement.
#![cfg(not(debug_assertions))] // The library checks the trace itself in debug builds. Run with --release.
mod common;
use bhram_private::circuit::{col, row_of, *};
use bhram_private::hash;
use bhram_private::proof::{self, Config, Proof};
use bhram_private::trace::{generate, Trace, Witness};
use bhram_private::{second, PoolError};
use common::*;
use p3_field::{BasedVectorSpace, PrimeCharacteristicRing};
use p3_matrix::dense::RowMajorMatrix;
use proptest::prelude::*;
use std::sync::OnceLock;
use std::time::Instant;

type Raw = p3_uni_stark::Proof<Config>;

fn sample() -> &'static (Statement, Witness, Proof) {
    static S: OnceLock<(Statement, Witness, Proof)> = OnceLock::new();
    S.get_or_init(|| {
        let (s, w) = honest(1, [700, 300, 600, 390], 0, 10);
        let p = proof::prove(&s, &w, &[1; 32]).unwrap();
        (s, w, p)
    })
}

#[test]
fn proves_and_verifies_with_at_least_100_proven_bits() {
    let (unique, johnson, conjectured) = proof::security::<PoolAir>();
    println!("security bits: {unique} unique decoding, {johnson} Johnson (proven), {conjectured} conjectured");
    assert!(johnson >= 100);
    let [batch, fold, query, sum] = proof::security_2020(&proof::WHOLE);
    println!("by the bound of 2020: batching {batch:.1}, folding {fold:.1}, queries {query:.1}, together {sum:.1}");
    assert!(sum >= 100.0);
    let (s, w, _) = sample();
    let t = Instant::now();
    let trace = generate(w, s.tree, s.value_in, s.value_out);
    let p = proof::prove_trace(s, trace, [4; 32]).unwrap();
    println!("prove {:?}, {} bytes", t.elapsed(), p.0.len());
    for _ in 0..5 {
        let t = Instant::now();
        second::verify(s, &p).unwrap();
        println!("verify {:?}", t.elapsed());
    }
    let huge = honest(2, [1 << 48, (1 << 49) - 1, (1 << 49) - 1, 1 << 48], 0, 0);
    proof::prove(&huge.0, &huge.1, &[2; 32]).unwrap();
}

/// How many hashes a pruned tree carries depends on the queries. With all
/// of them as far apart as they can be the proof still fits, so an honest
/// prover never fails for its size.
#[test]
fn the_largest_proof_fits() {
    let raw: Raw = postcard::from_bytes(&sample().2 .0).unwrap();
    let fri = &raw.opening_proof.1;
    let hashes = fri
        .input_openings
        .iter()
        .map(|o| o.opening_proof.1.sibling_hashes.len())
        .chain(
            fri.commit_phase_openings
                .iter()
                .map(|o| o.opening_proof.1.sibling_hashes.len()),
        );
    let most = |depth: u32| -> usize {
        let nodes = |level: u32| proof::QUERIES.min(1 << level);
        (1..=depth).map(|k| 2 * nodes(k - 1) - nodes(k)).sum()
    };
    let depth = (proof::LOG_DEGREE + proof::LOG_BLOWUP) as u32;
    let most = 3 * most(depth) + most(depth - 3) + most(depth - 6) + most(depth - 9);
    let size = sample().2 .0.len() + 32 * most - 32 * hashes.sum::<usize>();
    println!("the largest possible proof has about {size} bytes");
    assert!(size + 1000 < proof::MAX_PROOF_BYTES);
}

/// One valid proof next to a statement that differs in any one limb.
#[test]
fn a_proof_fits_one_statement_only() {
    let (s, _, p) = sample();
    second::verify(s, p).unwrap();
    let flip = |d: &hash::Digest, at: usize| {
        let mut d = *d;
        d[at] ^= 1;
        d
    };
    let mut others = vec![
        Statement {
            tree: s.tree + 1,
            ..s.clone()
        },
        Statement {
            tree: s.tree | 1 << 16,
            ..s.clone()
        },
        Statement {
            value_in: 1,
            ..s.clone()
        },
        Statement {
            value_in: 1 << 25,
            ..s.clone()
        },
        Statement {
            value_out: 9,
            ..s.clone()
        },
        Statement {
            value_out: 10 + (1 << 25),
            ..s.clone()
        },
        Statement {
            value_in: 5,
            value_out: 15,
            ..s.clone()
        },
        Statement {
            nullifiers: [s.nullifiers[1], s.nullifiers[0]],
            ..s.clone()
        },
        Statement {
            commitments: [s.commitments[1], s.commitments[0]],
            ..s.clone()
        },
    ];
    for at in (0..32).step_by(2) {
        let (n, c) = (s.nullifiers, s.commitments);
        others.push(Statement {
            root: flip(&s.root, at),
            ..s.clone()
        });
        others.push(Statement {
            context: flip(&s.context, at),
            ..s.clone()
        });
        others.push(Statement {
            nullifiers: [flip(&n[0], at), n[1]],
            ..s.clone()
        });
        others.push(Statement {
            nullifiers: [n[0], flip(&n[1], at)],
            ..s.clone()
        });
        others.push(Statement {
            commitments: [flip(&c[0], at), c[1]],
            ..s.clone()
        });
        others.push(Statement {
            commitments: [c[0], flip(&c[1], at)],
            ..s.clone()
        });
    }
    for other in others {
        assert_eq!(
            second::verify(&other, p),
            Err(PoolError::BadProof),
            "{other:?}"
        );
    }
}

/// The dishonest prover runs the real prover on a false trace.
#[test]
fn false_statements_get_no_proof() {
    let refuse = |what: &str, s: &Statement, trace: Vec<F>| {
        let p = proof::prove_trace(s, RowMajorMatrix::new(trace, col::WIDTH), [5; 32]).unwrap();
        assert_eq!(second::verify(s, &p), Err(PoolError::BadProof), "{what}");
    };
    let make = |w: &Witness, s: &Statement| generate(w, s.tree, s.value_in, s.value_out).values;

    let (s, w) = honest(3, [500, 0, 501, 0], 0, 0);
    refuse("one unit from nothing", &s, make(&w, &s));

    let (s, w) = honest(3, [500, 0, u64::MAX, 501], 0, 0);
    refuse("an output of minus one", &s, make(&w, &s));

    let (s, mut w) = honest(3, [500, 0, 500, 0], 0, 0);
    w.inputs[0].path[27] = [1; 32];
    refuse("a note that is not in the tree", &s, make(&w, &s));
    w.inputs[0].dummy = true;
    refuse("a dummy worth 500", &s, make(&w, &s));

    let (s, w) = honest(3, [500, 0, 500, 0], 0, 0);
    let mut thief = w.clone();
    thief.inputs[0].spend_key = [0; 32];
    refuse("the wrong spend key", &s, make(&thief, &s));

    let (cm, pos) = (w.inputs[0].commitment(), w.inputs[0].position | 1 << 31);
    let nk = w.inputs[0].nullifier_key;
    let mut t = Trace {
        width: col::WIDTH,
        values: make(&w, &s),
        slot: 2,
    };
    let mut claim = s.clone();
    claim.nullifiers[0] = t.compress(&nk, &hash::nullifier_block(&cm, pos, s.tree));
    refuse("a second nullifier for the same note", &claim, t.values);

    let claim = Statement {
        value_out: 1,
        ..s.clone()
    };
    refuse("a fee nobody paid", &claim, make(&w, &s));

    let mut t = make(&w, &s);
    t[(row_of(9) + 11) * col::WIDTH + col::B + 5] = F::TWO;
    refuse("a bit that is two", &s, t);
}

/// The height is claimed by the prover. A trace of two copies satisfies
/// every constraint, and is refused for its height alone; so are others.
#[test]
fn only_the_one_height_is_accepted() {
    let (s, w, _) = sample();
    let t = generate(w, s.tree, s.value_in, s.value_out).values;
    let twice = [t.clone(), t].concat();
    let p = proof::prove_trace(s, RowMajorMatrix::new(twice, col::WIDTH), [6; 32])
        .expect("made, to be refused");
    let raw: Raw = postcard::from_bytes(&p.0).unwrap();
    assert_eq!(raw.degree_bits, proof::LOG_DEGREE + 1);
    assert_eq!(second::verify(s, &p), Err(PoolError::BadProof));
    let (_, _, p) = sample();
    for claimed in [0usize, 1, 11, 13, 27, 64, usize::MAX] {
        let mut raw: Raw = postcard::from_bytes(&p.0).unwrap();
        raw.degree_bits = claimed;
        let p = Proof(postcard::to_allocvec(&raw).unwrap());
        assert_eq!(second::verify(s, &p), Err(PoolError::BadProof));
    }
}

/// Plonky3 0.8 looks only at the first root of a commitment and would
/// accept a proof that carries more. A second verifier would not, and two
/// nodes must never disagree about a proof.
#[test]
fn a_commitment_has_one_root() {
    let (s, _, p) = sample();
    for which in 0..4 {
        let mut raw: Raw = postcard::from_bytes(&p.0).unwrap();
        let place = match which {
            0 => &mut raw.commitments.trace,
            1 => &mut raw.commitments.quotient_chunks,
            2 => raw.commitments.random.as_mut().unwrap(),
            _ => &mut raw.opening_proof.1.commit_phase_commits[1],
        };
        let root = place.roots()[0];
        *place = p3_merkle_tree::MerkleCap::new(vec![root, [7; 32]]);
        let q = Proof(postcard::to_allocvec(&raw).unwrap());
        assert_eq!(proof::explain(s, &q), Err(proof::Reason::Shape));
    }
}

/// Same statement, same witness: proofs share nothing that is opened.
/// And the openings look random although most of the trace is bits:
/// without masks, a column of zeros opens to zero everywhere.
#[test]
fn proofs_are_blinded() {
    use p3_commit::UnivariateStarkPcs;
    use p3_uni_stark::StarkGenericConfig;
    fn masks<C: StarkGenericConfig>() -> bool {
        <C::Pcs as UnivariateStarkPcs<C::Challenge, C::Challenger>>::ZK
    }
    assert!(masks::<Config>());
    // A transaction of dummies and zeros: the most regular trace there is.
    let (s, mut w) = honest(4, [0, 0, 0, 0], 0, 0);
    for i in &mut w.inputs {
        i.dummy = true;
        i.path = [[0; 32]; DEPTH];
        i.position = 0;
    }
    let s = Statement {
        root: [0; 32],
        ..statement(&w, s.tree, 0, 0)
    };
    let a = proof::prove(&s, &w, &[7; 32]).unwrap();
    let b = proof::prove(&s, &w, &[8; 32]).unwrap();
    assert_ne!(a, b);
    let open = |p: &Proof| -> Vec<F> {
        let raw: Raw = postcard::from_bytes(&p.0).unwrap();
        assert!(raw.commitments.random.is_some() && raw.opened_values.random.is_some());
        let mut out: Vec<F> = raw
            .opened_values
            .trace_local
            .iter()
            .chain(raw.opened_values.trace_next.iter().flatten())
            .flat_map(|e| BasedVectorSpace::<F>::as_basis_coefficients_slice(e).to_vec())
            .collect();
        for opening in &raw.opening_proof.1.input_openings {
            for query in &opening.opened_values {
                out.extend(query.iter().flatten().copied());
            }
        }
        out
    };
    let (a, b) = (open(&a), open(&b));
    assert!(a.len() > 10_000);
    let small = a
        .iter()
        .chain(&b)
        .filter(|v| **v == F::ZERO || **v == F::ONE)
        .count();
    assert!(small <= 2, "{small} openings are bits");
    let set: std::collections::HashSet<F> = a.iter().copied().collect();
    // Birthday-level coincidences only: 13,000^2 / 2^31.
    let shared = b.iter().filter(|v| set.contains(v)).count();
    assert!(shared < 5, "{shared} shared");
}

/// Reusing the entropy for another statement must not reuse the masks.
#[test]
fn masks_depend_on_the_statement_too() {
    let (s, w, p) = sample();
    let again = Statement {
        context: [1; 32],
        ..s.clone()
    };
    let q = proof::prove(&again, w, &[1; 32]).unwrap();
    let start = |p: &Proof| p.0[..33].to_vec();
    assert_ne!(start(p), start(&q));
}

#[test]
fn damaged_proofs_are_refused() {
    let (s, _, p) = sample();
    let step = p.0.len() / 60;
    for at in (0..p.0.len()).step_by(step.max(1)) {
        let mut bad = p.clone();
        bad.0[at] ^= 1 << (at % 8);
        assert_eq!(
            second::verify(s, &bad),
            Err(PoolError::BadProof),
            "byte {at}"
        );
        bad.0.truncate(at);
        assert_eq!(
            second::verify(s, &bad),
            Err(PoolError::BadProof),
            "cut at {at}"
        );
    }
    let mut long = p.clone();
    long.0.push(0);
    assert_eq!(second::verify(s, &long), Err(PoolError::BadProof));
    long.0.resize(proof::MAX_PROOF_BYTES + 1, 0);
    assert_eq!(second::verify(s, &long), Err(PoolError::BadProof));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]
    #[test]
    fn hostile_bytes_never_panic_or_pass(junk in proptest::collection::vec(any::<u8>(), 0..4000),
                                         at in 0usize..130_000, len in 0usize..64) {
        let (s, _, p) = sample();
        prop_assert!(second::verify(s, &Proof(junk.clone())).is_err());
        // Rubbish in the middle of a real proof reaches deeper.
        let mut bad = p.0.clone();
        let mut changed = false;
        for (i, b) in junk.iter().take(len).enumerate() {
            if let Some(x) = bad.get_mut(at + i) {
                changed |= *x != *b;
                *x = *b;
            }
        }
        prop_assert_eq!(second::verify(s, &Proof(bad)).is_err(), changed);
    }
}
