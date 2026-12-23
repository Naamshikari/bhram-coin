//! The test vectors of docs/PRIVATE-SPEC.md: every rule by which a proof
//! is refused, with the reason both verifiers must give.
//!
//! `cargo test --release -p bhram-private --test vectors -- --ignored`
//! writes them again (only after a change of format).
#![cfg(not(debug_assertions))]
mod common;
use bhram_core::*;
use bhram_private::circuit::*;
use bhram_private::hash;
use bhram_private::proof::{self, Challenge, Proof, RawProof, Reason};
use bhram_private::trace::{generate, Trace, Witness};
use bhram_private::{body, shield, SpendingKey, Terms};
use common::*;
use p3_baby_bear::BabyBear;
use p3_blake3::Blake3;
use p3_challenger::{HashChallenger, SerializingChallenger32};
use p3_commit::ExtensionMmcs;
use p3_dft::{Radix2DitParallel, TwoAdicSubgroupDft};
use p3_field::PrimeCharacteristicRing;
use p3_fri::HidingFriPcs;
use p3_matrix::dense::RowMajorMatrix;
use p3_matrix::Matrix;
use p3_merkle_tree::{MerkleCap, MerkleTreeHidingMmcs};
use p3_symmetric::{CompressionFunctionFromHasher, SerializingHasher};
use p3_uni_stark::{PreprocessedOpenedValues, StarkConfig};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use serde_json::{json, Value};
use std::path::PathBuf;

const CAP: u64 = bhram_core::params::SUPPLY_CAP_MICRO;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/private-vectors")
}
fn hex(b: &[u8]) -> String {
    bhram_core::hash::to_hex(b)
}
fn unhex(v: &Value) -> Vec<u8> {
    bhram_core::hash::from_hex(v.as_str().unwrap(), 1 << 20).unwrap()
}
fn digest(v: &Value) -> [u8; 32] {
    unhex(v).try_into().unwrap()
}
fn index_of(name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(dir().join(name)).unwrap()).unwrap()
}
fn index() -> Value {
    index_of("vectors.json")
}

fn show(s: &Statement) -> Value {
    json!({
        "root": hex(&s.root), "tree": s.tree,
        "nullifiers": [hex(&s.nullifiers[0]), hex(&s.nullifiers[1])],
        "commitments": [hex(&s.commitments[0]), hex(&s.commitments[1])],
        "value_in": s.value_in.to_string(), "value_out": s.value_out.to_string(),
        "context": hex(&s.context),
    })
}
fn read(v: &Value) -> Statement {
    let value = |k: &str| v[k].as_str().unwrap().parse().unwrap();
    Statement {
        root: digest(&v["root"]),
        tree: v["tree"].as_u64().unwrap() as u32,
        nullifiers: [digest(&v["nullifiers"][0]), digest(&v["nullifiers"][1])],
        commitments: [digest(&v["commitments"][0]), digest(&v["commitments"][1])],
        value_in: value("value_in"),
        value_out: value("value_out"),
        context: digest(&v["context"]),
    }
}
/// The answer of both verifiers, reason included.
fn answer(s: &Statement, p: &[u8]) -> &'static str {
    let first = first_answer(s, p);
    let same = bhram_verify2::Statement {
        root: s.root,
        tree: s.tree,
        nullifiers: s.nullifiers,
        commitments: s.commitments,
        value_in: s.value_in,
        value_out: s.value_out,
        context: s.context,
    };
    let second = bhram_verify2::verify(&same, p).map_or_else(|r| r.name(), |()| "ACCEPT");
    assert_eq!(first, second, "the two verifiers disagree");
    first
}
fn first_answer(s: &Statement, p: &[u8]) -> &'static str {
    match proof::explain(s, &Proof(p.to_vec())) {
        Ok(()) => "ACCEPT",
        Err(Reason::Size) => "SIZE",
        Err(Reason::ValueRange) => "VALUE_RANGE",
        Err(Reason::Encoding) => "ENCODING",
        Err(Reason::Shape) => "SHAPE",
        Err(Reason::Height) => "HEIGHT",
        Err(Reason::Grinding) => "GRINDING",
        Err(Reason::InputTree) => "INPUT_TREE",
        Err(Reason::FinalPolynomial) => "FINAL_POLYNOMIAL",
        Err(Reason::FoldTree) => "FOLD_TREE",
        Err(Reason::Constraints) => "CONSTRAINTS",
        Err(Reason::BadChallenge) => "BAD_CHALLENGE",
        Err(Reason::Panic) => "PANIC",
    }
}

/// `new` as one replacement in `old`.
fn change(old: &[u8], new: &[u8]) -> Value {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let most = old.len().min(new.len()) - start;
    let end = (0..most)
        .take_while(|i| old[old.len() - 1 - i] == new[new.len() - 1 - i])
        .count();
    json!({ "at": start, "remove": old.len() - end - start, "insert": hex(&new[start..new.len() - end]) })
}
fn apply(old: &[u8], c: &Value) -> Vec<u8> {
    let at = c["at"].as_u64().unwrap() as usize;
    let remove = c["remove"].as_u64().unwrap() as usize;
    let mut out = old[..at].to_vec();
    out.extend(unhex(&c["insert"]));
    out.extend(vec![0; c["zeros"].as_u64().unwrap_or(0) as usize]);
    out.extend(&old[at + remove..]);
    out
}

/// Checks every `step`th change in the file; the reasons seen.
fn check_file(name: &str, step: usize) -> std::collections::BTreeSet<String> {
    let index = index_of(name);
    let file = |v: &Value| std::fs::read(dir().join(v.as_str().unwrap())).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut check = |what: &Value, s: &Statement, p: &[u8], expect: &Value| {
        assert_eq!(answer(s, p), expect, "{what}");
        seen.insert(expect.as_str().unwrap().to_string());
    };
    for v in index["proofs"].as_array().unwrap() {
        check(
            &v["file"],
            &read(&v["statement"]),
            &file(&v["file"]),
            &v["expect"],
        );
    }
    let first = &index["proofs"][0];
    let (s, base) = (read(&first["statement"]), file(&first["file"]));
    for v in index["changes"].as_array().unwrap().iter().step_by(step) {
        let s = v.get("statement").map_or(s.clone(), read);
        let p = v.get("change").map_or(base.clone(), |c| apply(&base, c));
        check(&v["name"], &s, &p, &v["expect"]);
    }
    seen
}

#[test]
fn every_vector_gets_its_reason() {
    let seen = check_file("vectors.json", 1);
    // All but the two that nobody knows how to cause.
    assert_eq!(seen.len(), 11, "{seen:?}");
}

/// The files made by the author of the second verifier: proofs with one
/// place damaged at random, and proofs with two faults, where the answer
/// shows which rule comes first.
#[test]
fn both_verifiers_on_the_second_ones_vectors() {
    check_file("verify2-questions.json", 1);
    check_file("verify2-damage.json", 1);
}

#[test]
#[ignore = "prints what one check costs"]
fn time_of_each_verifier() {
    let index = index();
    let first = &index["proofs"][0];
    let s = read(&first["statement"]);
    let p = std::fs::read(dir().join(first["file"].as_str().unwrap())).unwrap();
    let least = |f: &dyn Fn()| {
        let mut times: Vec<_> = (0..200)
            .map(|_| {
                let t = std::time::Instant::now();
                f();
                t.elapsed()
            })
            .collect();
        times.sort();
        (times[0], times[100])
    };
    let one = least(&|| assert_eq!(first_answer(&s, &p), "ACCEPT"));
    let both = least(&|| {
        bhram_private::second::verify(&s, &Proof(p.clone())).unwrap();
    });
    println!("(least, median) first {one:?}, both {both:?}");
}

/// The transaction vector: bytes on the wire to statement.
#[test]
fn the_transaction_vector() {
    let index = index();
    let t = &index["transaction"];
    let bytes = std::fs::read(dir().join(t["file"].as_str().unwrap())).unwrap();
    let tx = Tx::from_bytes(&bytes).unwrap();
    assert_eq!(tx.to_bytes(), bytes);
    let (b, m) = body::parse(&tx).unwrap();
    let s = body::statement(&tx, &b, &m);
    assert_eq!(show(&s), t["statement"]);
    assert_eq!(answer(&s, &body::proof(&tx).unwrap().0), "ACCEPT");
}

// ---- making them ----

/// Extends columns honestly, then spoils every second point of the trace
/// (never one the prover computes with), so the committed columns are not
/// polynomials of low degree.
#[derive(Clone, Default)]
struct Spoiled(Radix2DitParallel<BabyBear>);
impl TwoAdicSubgroupDft<BabyBear> for Spoiled {
    type Evaluations = RowMajorMatrix<BabyBear>;
    fn dft_batch(&self, mat: RowMajorMatrix<BabyBear>) -> Self::Evaluations {
        self.0.dft_batch(mat).to_row_major_matrix()
    }
    fn coset_lde_batch(
        &self,
        mat: RowMajorMatrix<BabyBear>,
        bits: usize,
        shift: BabyBear,
    ) -> Self::Evaluations {
        let width = mat.width;
        let mut m = self
            .0
            .coset_lde_batch(mat, bits, shift)
            .to_row_major_matrix();
        if width > 300 {
            for row in m.values.chunks_mut(width).skip(1).step_by(2) {
                row[0] += BabyBear::ONE;
            }
        }
        m
    }
}
fn spoiled_proof(s: &Statement, t: RowMajorMatrix<F>) -> Vec<u8> {
    type Leaf = SerializingHasher<Blake3>;
    type Node = CompressionFunctionFromHasher<Blake3, 2, 32>;
    type Tree = MerkleTreeHidingMmcs<BabyBear, u8, Leaf, Node, ChaCha20Rng, 2, 32, 5>;
    type Fold = ExtensionMmcs<BabyBear, Challenge, Tree>;
    type Pcs = HidingFriPcs<BabyBear, Spoiled, Tree, Fold, ChaCha20Rng>;
    type Chal = SerializingChallenger32<BabyBear, HashChallenger<u8, Blake3, 32>>;
    let r = ChaCha20Rng::seed_from_u64;
    let tree = Tree::new(Leaf::new(Blake3 {}), Node::new(Blake3 {}), 0, r(1));
    let fri = proof::fri_parameters(&proof::WHOLE, Fold::new(tree.clone()));
    let pcs = Pcs::new(Spoiled::default(), tree, fri, 5, r(2));
    let start = bhram_core::hash::tagged_hash("pool-proof-v1", &[]).to_vec();
    let config: StarkConfig<Pcs, Challenge, Chal> =
        StarkConfig::new(pcs, Chal::from_hasher(start, Blake3 {}));
    let p = p3_uni_stark::prove(&config, &PoolAir::default(), t, &s.to_field().unwrap()).unwrap();
    postcard::to_allocvec(&p).unwrap()
}

#[test]
#[ignore = "writes docs/private-vectors"]
fn write_vectors() {
    std::fs::create_dir_all(dir()).unwrap();
    let mut proofs = vec![];
    let mut changes = vec![];
    let mut save = |file: &str, s: &Statement, bytes: &[u8], expect: &str, about: &str| {
        assert_eq!(answer(s, bytes), expect, "{file}");
        std::fs::write(dir().join(file), bytes).unwrap();
        proofs
            .push(json!({ "file": file, "statement": show(s), "expect": expect, "about": about }));
    };
    let prove = |s: &Statement, t: Vec<F>, seed: u8| {
        proof::prove_trace(s, RowMajorMatrix::new(t, col::WIDTH), [seed; 32])
            .unwrap()
            .0
    };
    let make = |w: &Witness, s: &Statement| generate(w, s.tree, s.value_in, s.value_out).values;
    let bad = "CONSTRAINTS";

    let (s, w) = honest(
        77,
        [CAP, 12_345_678_901, CAP - 1_000, 12_345_678_901],
        0,
        1_000,
    );
    let base = prove(&s, make(&w, &s), 1);
    save(
        "valid-1.proof",
        &s,
        &base,
        "ACCEPT",
        "two notes spent, two made, 1000 leaves the pool",
    );

    let (mut s2, mut w2) = honest(78, [0, 0, 5, 0], 5, 0);
    for i in &mut w2.inputs {
        i.dummy = true;
        i.path[3] = [1; 32];
    }
    s2.root = [0xab; 32];
    let p = prove(&s2, make(&w2, &s2), 2);
    save(
        "valid-2.proof",
        &s2,
        &p,
        "ACCEPT",
        "two dummies spent, 5 enters the pool; the root plays no part",
    );

    let (sb, wb) = honest(79, [500, 0, 501, 0], 0, 0);
    save(
        "invalid-balance.proof",
        &sb,
        &prove(&sb, make(&wb, &sb), 3),
        bad,
        "one unit more made than spent",
    );
    let (sm, mut wm) = honest(80, [500, 0, 500, 0], 0, 0);
    wm.inputs[0].path[27] = [1; 32];
    save(
        "invalid-membership.proof",
        &sm,
        &prove(&sm, make(&wm, &sm), 4),
        bad,
        "a note worth 500 that is not in the tree",
    );
    let (mut sn, wn) = honest(81, [500, 0, 500, 0], 0, 0);
    let i = &wn.inputs[0];
    let mut t = Trace {
        width: col::WIDTH,
        values: make(&wn, &sn),
        slot: 2,
    };
    sn.nullifiers[0] = t.compress(
        &i.nullifier_key,
        &hash::nullifier_block(&i.commitment(), i.position | 1 << 28, sn.tree),
    );
    save(
        "invalid-nullifier.proof",
        &sn,
        &prove(&sn, t.values, 5),
        bad,
        "a second nullifier for one note, from a position above 2^28",
    );
    let spoiled = spoiled_proof(&s, RowMajorMatrix::new(make(&w, &s), col::WIDTH));
    save(
        "invalid-degree.proof",
        &s,
        &spoiled,
        "FINAL_POLYNOMIAL",
        "a true statement, but a committed column is not of low degree",
    );
    let once = make(&w, &s);
    let twice = prove(&s, [once.clone(), once].concat(), 6);
    save(
        "invalid-height.proof",
        &s,
        &twice,
        "HEIGHT",
        "the trace twice, 4096 rows; every constraint holds",
    );

    let mut put = |what: &str, statement: Option<Statement>, bytes: Vec<u8>, expect: &str| {
        assert_eq!(
            answer(statement.as_ref().unwrap_or(&s), &bytes),
            expect,
            "{what}"
        );
        let mut v = json!({ "name": what, "expect": expect });
        if let Some(s) = &statement {
            v["statement"] = show(s);
        }
        if bytes != base {
            let c = if bytes.len() > base.len() + 1000 {
                json!({ "at": base.len(), "remove": 0, "insert": "", "zeros": bytes.len() - base.len() })
            } else {
                change(&base, &bytes)
            };
            assert_eq!(apply(&base, &c), bytes);
            v["change"] = c;
        }
        changes.push(v);
    };
    let edit = |f: &dyn Fn(&mut RawProof)| {
        let mut raw: RawProof = postcard::from_bytes(&base).unwrap();
        f(&mut raw);
        postcard::to_allocvec(&raw).unwrap()
    };
    let zero = Challenge::ZERO;

    let mut b = base.clone();
    b.resize(proof::MAX_PROOF_BYTES + 1, 0);
    put("longer than allowed", None, b, "SIZE");
    let sized = |v_in, v_out| Statement {
        value_in: v_in,
        value_out: v_out,
        ..s.clone()
    };
    put(
        "value entering 2^49",
        Some(sized(1 << 49, 1_000)),
        base.clone(),
        "VALUE_RANGE",
    );
    put(
        "value leaving 2^49",
        Some(sized(0, 1 << 49)),
        base.clone(),
        "VALUE_RANGE",
    );

    put("empty", None, vec![], "ENCODING");
    put(
        "last byte missing",
        None,
        base[..base.len() - 1].to_vec(),
        "ENCODING",
    );
    put(
        "a byte too many",
        None,
        [&base[..], &[0]].concat(),
        "ENCODING",
    );
    let mut b = base.clone();
    b.splice(0..1, [0x81, 0x00]);
    put("a count written in two bytes", None, b, "ENCODING");
    let mut b = base.clone();
    b[102..106].copy_from_slice(&0x7800_0001u32.to_le_bytes());
    put("a field element equal to p", None, b, "ENCODING");
    let mut b = base.clone();
    assert_eq!(b[66], 1);
    b[66] = 2;
    put("an option tag of 2", None, b, "ENCODING");

    type Edit = Box<dyn Fn(&mut RawProof)>;
    let shapes: Vec<(&str, Edit)> = vec![
        (
            "trace commitment with two roots",
            Box::new(|p| {
                let r = p.commitments.trace.roots()[0];
                p.commitments.trace = MerkleCap::new(vec![r, [7; 32]]);
            }),
        ),
        (
            "fold commitment with two roots",
            Box::new(|p| {
                let r = p.opening_proof.1.commit_phase_commits[2].roots()[0];
                p.opening_proof.1.commit_phase_commits[2] = MerkleCap::new(vec![r, [7; 32]]);
            }),
        ),
        (
            "no masking commitment",
            Box::new(|p| p.commitments.random = None),
        ),
        (
            "trace row one short",
            Box::new(|p| {
                p.opened_values.trace_local.pop();
            }),
        ),
        (
            "no next row",
            Box::new(|p| p.opened_values.trace_next = None),
        ),
        (
            "next row one long",
            Box::new(move |p| p.opened_values.trace_next.as_mut().unwrap().push(zero)),
        ),
        (
            "a preprocessed opening",
            Box::new(move |p| {
                p.opened_values.preprocessed = Some(PreprocessedOpenedValues {
                    local: vec![zero],
                    next: None,
                });
            }),
        ),
        (
            "one quotient chunk missing",
            Box::new(|p| {
                p.opened_values.quotient_chunks.pop();
            }),
        ),
        (
            "a quotient chunk of four",
            Box::new(|p| {
                p.opened_values.quotient_chunks[1].pop();
            }),
        ),
        (
            "no masking opening",
            Box::new(|p| p.opened_values.random = None),
        ),
        (
            "masking opening of six",
            Box::new(move |p| p.opened_values.random.as_mut().unwrap().push(zero)),
        ),
        (
            "two rounds of mask columns",
            Box::new(|p| {
                p.opening_proof.0.pop();
            }),
        ),
        (
            "mask columns of one chunk missing",
            Box::new(|p| {
                p.opening_proof.0[2].pop();
            }),
        ),
        (
            "mask columns at one point only",
            Box::new(|p| {
                p.opening_proof.0[1][0].pop();
            }),
        ),
        (
            "four mask columns",
            Box::new(|p| {
                p.opening_proof.0[1][0][0].pop();
            }),
        ),
        // The whole shape comes before any challenge.
        (
            "one opened row missing and the batch witness wrong",
            Box::new(|p| {
                p.opening_proof.1.input_openings[1].opened_values.pop();
                p.opening_proof.1.batch_pow_witness += F::ONE;
            }),
        ),
        (
            "unused point witness not zero",
            Box::new(|p| p.ood_pow_witness = F::ONE),
        ),
        (
            "two fold commitments",
            Box::new(|p| {
                p.opening_proof.1.commit_phase_commits.pop();
            }),
        ),
        (
            "two fold witnesses",
            Box::new(|p| {
                p.opening_proof.1.commit_pow_witnesses.pop();
            }),
        ),
        (
            "two rounds of fold openings",
            Box::new(|p| {
                p.opening_proof.1.commit_phase_openings.pop();
            }),
        ),
        (
            "one fold opening missing",
            Box::new(|p| {
                p.opening_proof.1.commit_phase_openings[0]
                    .sibling_values
                    .pop();
            }),
        ),
        (
            "six siblings",
            Box::new(|p| {
                p.opening_proof.1.commit_phase_openings[1].sibling_values[3].pop();
            }),
        ),
        (
            "final polynomial of seven",
            Box::new(|p| {
                p.opening_proof.1.final_poly.pop();
            }),
        ),
        (
            "two input openings",
            Box::new(|p| {
                p.opening_proof.1.input_openings.pop();
            }),
        ),
        (
            "one opened row missing",
            Box::new(|p| {
                p.opening_proof.1.input_openings[1].opened_values.pop();
            }),
        ),
        (
            "one opened chunk missing",
            Box::new(|p| {
                p.opening_proof.1.input_openings[2].opened_values[5].pop();
            }),
        ),
        (
            "row and salt border moved",
            Box::new(|p| {
                let o = &mut p.opening_proof.1.input_openings[1];
                let v = o.opened_values[0][0].pop().unwrap();
                o.opening_proof.0[0][0].insert(0, v);
            }),
        ),
        (
            "salt of four",
            Box::new(|p| {
                p.opening_proof.1.input_openings[0].opening_proof.0[9][0].pop();
            }),
        ),
        (
            "one salt missing",
            Box::new(|p| {
                p.opening_proof.1.input_openings[0].opening_proof.0.pop();
            }),
        ),
        (
            "fold salt of six",
            Box::new(|p| {
                p.opening_proof.1.commit_phase_openings[0].opening_proof.0[0][0].push(F::ZERO)
            }),
        ),
        (
            "one tree hash missing",
            Box::new(|p| {
                p.opening_proof.1.input_openings[1]
                    .opening_proof
                    .1
                    .sibling_hashes
                    .pop();
            }),
        ),
        (
            "one tree hash too many",
            Box::new(|p| {
                p.opening_proof.1.input_openings[1]
                    .opening_proof
                    .1
                    .sibling_hashes
                    .push([0; 32])
            }),
        ),
        (
            "one fold hash too many",
            Box::new(|p| {
                p.opening_proof.1.commit_phase_openings[2]
                    .opening_proof
                    .1
                    .sibling_hashes
                    .push([0; 32])
            }),
        ),
    ];
    for (what, f) in &shapes {
        put(what, None, edit(f), "SHAPE");
    }
    for h in [11usize, 13] {
        put(
            &format!("height claimed 2^{h}"),
            None,
            edit(&|p| p.degree_bits = h),
            "HEIGHT",
        );
    }
    // Whatever the challenges depend on moves the next grinding check.
    put(
        "batch witness",
        None,
        edit(&|p| p.opening_proof.1.batch_pow_witness += F::ONE),
        "GRINDING",
    );
    put(
        "second fold witness",
        None,
        edit(&|p| p.opening_proof.1.commit_pow_witnesses[1] += F::ONE),
        "GRINDING",
    );
    put(
        "query witness",
        None,
        edit(&|p| p.opening_proof.1.query_pow_witness += F::ONE),
        "GRINDING",
    );
    put(
        "final polynomial changed",
        None,
        edit(&|p| p.opening_proof.1.final_poly[0] += Challenge::ONE),
        "GRINDING",
    );
    put(
        "opened trace value changed",
        None,
        edit(&|p| p.opened_values.trace_local[0] += Challenge::ONE),
        "GRINDING",
    );
    put(
        "another context",
        Some(Statement {
            context: [1; 32],
            ..s.clone()
        }),
        base.clone(),
        "GRINDING",
    );
    put(
        "another fee",
        Some(sized(0, 1_001)),
        base.clone(),
        "GRINDING",
    );
    put(
        "another tree number",
        Some(Statement {
            tree: 8,
            ..s.clone()
        }),
        base.clone(),
        "GRINDING",
    );
    let swapped = Statement {
        nullifiers: [s.nullifiers[1], s.nullifiers[0]],
        ..s.clone()
    };
    put(
        "nullifiers swapped",
        Some(swapped),
        base.clone(),
        "GRINDING",
    );

    put(
        "one value of an opened row",
        None,
        edit(&|p| p.opening_proof.1.input_openings[1].opened_values[7][0][100] += F::ONE),
        "INPUT_TREE",
    );
    put(
        "one value of an opened chunk",
        None,
        edit(&|p| p.opening_proof.1.input_openings[2].opened_values[0][3][0] += F::ONE),
        "INPUT_TREE",
    );
    put(
        "an input salt",
        None,
        edit(&|p| p.opening_proof.1.input_openings[0].opening_proof.0[27][0][4] += F::ONE),
        "INPUT_TREE",
    );
    put(
        "an input tree hash",
        None,
        edit(&|p| {
            p.opening_proof.1.input_openings[0]
                .opening_proof
                .1
                .sibling_hashes[0][0] ^= 1
        }),
        "INPUT_TREE",
    );
    put(
        "a sibling value",
        None,
        edit(&|p| {
            p.opening_proof.1.commit_phase_openings[0].sibling_values[0][0] += Challenge::ONE
        }),
        "FINAL_POLYNOMIAL",
    );
    put(
        "a fold salt",
        None,
        edit(&|p| p.opening_proof.1.commit_phase_openings[1].opening_proof.0[11][0][0] += F::ONE),
        "FOLD_TREE",
    );
    put(
        "a fold tree hash",
        None,
        edit(&|p| {
            let h = &mut p.opening_proof.1.commit_phase_openings[2]
                .opening_proof
                .1
                .sibling_hashes;
            if let Some(last) = h.last_mut() {
                last[31] ^= 128;
            }
        }),
        "FOLD_TREE",
    );

    // A whole transaction, as it travels.
    let me = SpendingKey::from_mnemonic(&Mnemonic::from_entropy(&[1; 32]).unwrap(), "", 0);
    let amount = |v| Amount::from_micro(v).unwrap();
    let terms = Terms {
        network: GenesisHash([5; 32]),
        fee: amount(10_000),
        valid_until_ms: 500,
    };
    let input = TxIn {
        note: NoteId([1; 32]),
        unlock: Unlock::Key,
    };
    let out = TxOut {
        value: amount(123),
        owner: OwnerCommit([9; 32]),
        lock: None,
    };
    let tx = shield(
        &me,
        &terms,
        vec![input],
        vec![out],
        &me.address(),
        amount(5_000_000),
        &[1; 32],
    )
    .unwrap();
    let (b, m) = body::parse(&tx).unwrap();
    std::fs::write(dir().join("shield.tx"), tx.to_bytes()).unwrap();
    let role = |r: hash::Role| {
        let block: [u8; 64] = core::array::from_fn(|i| i as u8);
        json!({ "key": hex(r.key()), "hash_of_bytes_0_to_63": hex(&hash::hash(r, &block)) })
    };
    let index = json!({
        "format": 1,
        "hashes": { "owner": role(hash::Role::Owner), "note": role(hash::Role::Note), "node": role(hash::Role::Node) },
        "proofs": proofs,
        "changes": changes,
        "transaction": {
            "file": "shield.tx", "statement": show(&body::statement(&tx, &b, &m)), "expect": "ACCEPT",
            "about": "a deposit of 5000000, not signed yet; the statement follows from these bytes",
        },
    });
    std::fs::write(
        dir().join("vectors.json"),
        serde_json::to_vec_pretty(&index).unwrap(),
    )
    .unwrap();
}
