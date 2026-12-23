//! The test vectors of docs/SELFNAME-SPEC.md: every rule by which an arming
//! proof is refused, with the reason a second verifier must give.
//!
//! `cargo test --release -p bhram-selfname --test vectors -- --ignored`
//! writes them again (only after a change of format).
#![cfg(not(debug_assertions))]
use bhram_selfname::circuit::*;
use bhram_selfname::hash::{self, Digest, Role};
use bhram_selfname::proof::{self, Challenge, Proof, RawProof, Reason};
use bhram_selfname::trace::{generate, generate_with, Trace, Witness};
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

const V1: Shape = Shape::V1;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/selfname-vectors")
}
fn hex(b: &[u8]) -> String {
    bhram_core::hash::to_hex(b)
}
fn unhex(v: &Value) -> Vec<u8> {
    bhram_core::hash::from_hex(v.as_str().unwrap(), 1 << 20).unwrap()
}
fn digest(v: &Value) -> Digest {
    unhex(v).try_into().unwrap()
}
fn show(s: &Statement) -> Value {
    json!({
        "r": hex(&s.r), "bond_root": hex(&s.bond_root), "tag": hex(&s.tag),
        "epoch": s.epoch, "context": hex(&s.context),
    })
}
fn read(v: &Value) -> Statement {
    Statement {
        r: digest(&v["r"]),
        bond_root: digest(&v["bond_root"]),
        tag: digest(&v["tag"]),
        epoch: v["epoch"].as_u64().unwrap() as u32,
        context: digest(&v["context"]),
    }
}
fn answer(s: &Statement, p: &[u8]) -> &'static str {
    match proof::explain(V1, s, &Proof(p.to_vec())) {
        Ok(()) => "ACCEPT",
        Err(Reason::Size) => "SIZE",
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

#[test]
fn every_vector_gets_its_reason() {
    let index: Value =
        serde_json::from_slice(&std::fs::read(dir().join("vectors.json")).unwrap()).unwrap();
    let file = |v: &Value| std::fs::read(dir().join(v.as_str().unwrap())).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut check = |what: &Value, s: &Statement, p: &[u8], expect: &Value| {
        assert_eq!(answer(s, p), expect, "{what}");
        seen.insert(expect.as_str().unwrap().to_string());
    };
    for v in index["proofs"].as_array().unwrap() {
        let bytes = file(&v["file"]);
        check(&v["file"], &read(&v["statement"]), &bytes, &v["expect"]);
    }
    let first = &index["proofs"][0];
    let (s, base) = (read(&first["statement"]), file(&first["file"]));
    for v in index["changes"].as_array().unwrap() {
        let s = v.get("statement").map_or(s.clone(), read);
        let p = v.get("change").map_or(base.clone(), |c| apply(&base, c));
        check(&v["name"], &s, &p, &v["expect"]);
    }
    // All but the two that nobody knows how to cause.
    assert_eq!(seen.len(), 10, "{seen:?}");
}

/// One changed byte at a time, with the answers of the second verifier
/// (`bhram-verify2`, example `selfname_damage`): the same reason from both.
#[test]
fn both_verifiers_on_damaged_proofs() {
    let read_json = |f: &str| -> Value {
        serde_json::from_slice(&std::fs::read(dir().join(f)).unwrap()).unwrap()
    };
    let (index, damage) = (read_json("vectors.json"), read_json("verify2-damage.json"));
    let mut n = 0;
    for v in index["proofs"].as_array().unwrap() {
        let name = v["file"].as_str().unwrap();
        let Some(list) = damage[name].as_array() else {
            continue;
        };
        let (s, bytes) = (read(&v["statement"]), std::fs::read(dir().join(name)).unwrap());
        for d in list {
            let mut b = bytes.clone();
            b[d[0].as_u64().unwrap() as usize] ^= d[1].as_u64().unwrap() as u8;
            assert_eq!(answer(&s, &b), d[2], "{name} {d}");
            n += 1;
        }
    }
    println!("{n} damaged proofs, the same answers");
    assert!(n > 1000, "{n}");
}

/// Hash counts for queries that lie as far apart as they can.
#[test]
fn the_largest_proof_fits() {
    let q = V1.queries;
    let hashes = |depth: usize| -> usize {
        let mut nodes = q;
        (0..depth)
            .rev()
            .map(|level| {
                let parents = nodes.min(1 << level);
                let extra = 2 * parents - nodes;
                nodes = parents;
                extra
            })
            .sum()
    };
    let trees = 3 * hashes(18) + [15, 12, 9, 7].map(hashes).iter().sum::<usize>();
    let opened = 4 * q * (10 + col::WIDTH + 5 + 80);
    let salts = 20 * q * (1 + 1 + 8 + 4);
    let siblings = 20 * q * (7 + 7 + 7 + 3);
    let at_points = 20 * (2 * (col::WIDTH + 5) + 10 + 80 + 8);
    // Every list has a length of one or two bytes; roots and witnesses.
    let lists = q * (3 * 2 + 3 + 9 + 11 + 4 + 8) + 400;
    let most = 32 * trees + opened + salts + siblings + at_points + lists;
    println!("at most {most} bytes");
    assert!(most <= proof::MAX_PROOF_BYTES);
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
    let fri = proof::fri_parameters(V1, Fold::new(tree.clone()));
    let pcs = Pcs::new(Spoiled::default(), tree, fri, 5, r(2));
    let start = bhram_core::hash::tagged_hash("selfname-arm-proof-v1", &[]).to_vec();
    let config: StarkConfig<Pcs, Challenge, Chal> =
        StarkConfig::new(pcs, Chal::from_hasher(start, Blake3 {}));
    let p = p3_uni_stark::prove(&config, &ArmAir::new(V1), t, &s.to_field()).unwrap();
    postcard::to_allocvec(&p).unwrap()
}

fn d(tag: &str, i: usize) -> Digest {
    blake3::derive_key(tag, &i.to_le_bytes())
}
fn witness(n: usize) -> Witness {
    Witness {
        s: d("vector s", n),
        x0: (0..V1.pairs).map(|i| d("vector x", 1000 * n + i)).collect(),
        slot: n as u32 % 2,
        epoch: 80_000 + n as u32,
        path: (0..V1.depth)
            .map(|i| d("vector path", 1000 * n + i))
            .collect(),
        position: 0xA_5C31 >> n,
    }
}
fn honest(n: usize) -> (Statement, Witness, Vec<F>) {
    let w = witness(n);
    let (t, r, bond_root, tag) = generate(V1, &w).unwrap();
    let s = Statement {
        r,
        bond_root,
        tag,
        epoch: w.epoch,
        context: d("vector context", n),
    };
    (s, w, t.values)
}

#[test]
#[ignore = "writes docs/selfname-vectors"]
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
        proof::prove_trace(V1, s, RowMajorMatrix::new(t, col::WIDTH), [seed; 32])
            .unwrap()
            .0
    };
    let bad = "CONSTRAINTS";

    let (s, _, t) = honest(1);
    let base = prove(&s, t.clone(), 1);
    let about = "an honest arming, slot 1";
    save("valid-1.proof", &s, &base, "ACCEPT", about);
    let (s2, _, t2) = honest(2);
    let about = "another, slot 0";
    save("valid-2.proof", &s2, &prove(&s2, t2, 2), "ACCEPT", about);

    // Two openings would give a wrong secret at pair 40.
    let (mut s3, w3, _) = honest(3);
    let x1 = hash::add(&w3.x0[40], &d("another s", 0));
    let (t3, r, ..) = generate_with(V1, &w3, Some((40, x1))).unwrap();
    s3.r = r;
    let about = "pair 40 made with another secret";
    save("invalid-pair.proof", &s3, &prove(&s3, t3.values, 3), bad, about);

    let (mut s4, w4, t4) = honest(4);
    let mut trace = Trace {
        values: t4,
        slot: V1.tag_slot(),
    };
    s4.tag = trace.compress(Role::Tag.key(), &hash::tag_block(&w4.s, w4.epoch, 2));
    let about = "a third slot in the epoch";
    save("invalid-slot.proof", &s4, &prove(&s4, trace.values, 4), bad, about);

    let (mut s5, ..) = honest(5);
    let (_, _, t5) = honest(5);
    s5.bond_root[0] ^= 1;
    let about = "a bond that is not under this root";
    save("invalid-bond.proof", &s5, &prove(&s5, t5, 5), bad, about);

    // The tag of somebody else's secret: S changes before the TAG slot.
    let (mut s6, w6, t6) = honest(6);
    let other = d("another s", 1);
    let mut trace = Trace {
        values: t6,
        slot: V1.tag_slot(),
    };
    s6.tag = trace.compress(Role::Tag.key(), &hash::tag_block(&other, w6.epoch, 0));
    for (l, c) in other.chunks(2).enumerate() {
        for row in 32 * V1.tag_slot()..V1.rows() {
            trace.values[row * col::WIDTH + col::S + l] =
                F::from_u16(u16::from_le_bytes([c[0], c[1]]));
        }
    }
    let about = "the slot tag of another secret";
    save("invalid-tag.proof", &s6, &prove(&s6, trace.values, 6), bad, about);

    let spoiled = spoiled_proof(&s, RowMajorMatrix::new(t, col::WIDTH));
    let about = "a true statement, but a committed column is not of low degree";
    save("invalid-degree.proof", &s, &spoiled, "FINAL_POLYNOMIAL", about);
    // Twice the rows would hold every constraint too; that proof is too long
    // to be looked at. Claimed heights are among the changes below.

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
            let c = if bytes.len() > base.len() + 5000 {
                json!({ "at": base.len(), "remove": 0, "insert": "", "zeros": bytes.len() - base.len() })
            } else {
                change(&base, &bytes)
            };
            assert!(apply(&base, &c) == bytes);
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
            "three fold commitments",
            Box::new(|p| {
                p.opening_proof.1.commit_phase_commits.pop();
            }),
        ),
        (
            "three fold witnesses",
            Box::new(|p| {
                p.opening_proof.1.commit_pow_witnesses.pop();
            }),
        ),
        (
            "three rounds of fold openings",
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
            "seven siblings in the last round",
            Box::new(move |p| {
                p.opening_proof.1.commit_phase_openings[3]
                    .sibling_values
                    .iter_mut()
                    .for_each(|v| v.resize(7, zero));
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
    for h in [13usize, 15] {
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
        "the next epoch",
        Some(Statement {
            epoch: s.epoch + 1,
            ..s.clone()
        }),
        base.clone(),
        "GRINDING",
    );
    put(
        "tag and R swapped",
        Some(Statement {
            r: s.tag,
            tag: s.r,
            ..s.clone()
        }),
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

    let role = |r: Role| {
        let block: [u8; 64] = core::array::from_fn(|i| i as u8);
        json!({ "key": hex(r.key()), "hash_of_bytes_0_to_63": hex(&hash::compress(r.key(), &block)) })
    };
    let index = json!({
        "format": 1,
        "hashes": {
            "leaf": role(Role::Leaf), "chain": role(Role::Chain), "bond": role(Role::Bond),
            "node": role(Role::Node), "tag": role(Role::Tag),
        },
        "note": note_vector(),
        "proofs": proofs,
        "changes": changes,
    });
    std::fs::write(
        dir().join("vectors.json"),
        serde_json::to_vec_pretty(&index).unwrap(),
    )
    .unwrap();
}

/// From a note's record and the genesis hash to the context.
fn note_vector() -> Value {
    use bhram_core::Encode;
    let record = bhram_selfname::note::NoteRecord {
        r: [1; 32],
        value: 25_000_000,
        epoch: 80_001,
        tag: [2; 32],
        tap_key: bhram_core::OwnerCommit([3; 32]),
        refund_owner: [4; 32],
    };
    json!({
        "genesis": hex(&[5; 32]), "record": hex(&record.to_bytes()),
        "context": hex(&record.context(&[5; 32])),
    })
}
#[test]
fn the_context_of_a_note() {
    let index: Value =
        serde_json::from_slice(&std::fs::read(dir().join("vectors.json")).unwrap()).unwrap();
    assert_eq!(index["note"], note_vector());
}
