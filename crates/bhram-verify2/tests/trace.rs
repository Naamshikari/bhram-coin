//! Section 7.7: the digest of a check, against docs/private-vectors/trace.json
//! and against what a lazy checker could know.

use bhram_verify2::trace::{run, trace, ACCEPTED};
use bhram_verify2::transcript::unhex;
use bhram_verify2::{verify, Reason, Statement, STATEMENT_BYTES};
use serde_json::{json, Value};
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/private-vectors")
}
fn read(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir().join(name)).unwrap()).unwrap()
}
fn h32(v: &Value) -> [u8; 32] {
    unhex(v.as_str().unwrap()).unwrap().try_into().unwrap()
}
fn statement(v: &Value) -> Vec<u8> {
    let num = |k: &str| match &v[k] {
        Value::String(s) => s.parse::<u64>().unwrap(),
        n => n.as_u64().unwrap(),
    };
    Statement {
        root: h32(&v["root"]),
        tree: num("tree") as u32,
        nullifiers: [h32(&v["nullifiers"][0]), h32(&v["nullifiers"][1])],
        commitments: [h32(&v["commitments"][0]), h32(&v["commitments"][1])],
        value_in: num("value_in"),
        value_out: num("value_out"),
        context: h32(&v["context"]),
    }
    .to_bytes()
}
struct Case {
    file: String,
    statement: Vec<u8>,
    proof: Vec<u8>,
    expect: String,
}
/// Every proof in `vectors.json`.
fn cases() -> Vec<Case> {
    let v = read("vectors.json");
    let one = |p: &Value| {
        let file = p["file"].as_str().unwrap().to_string();
        Case {
            proof: std::fs::read(dir().join(&file)).unwrap(),
            statement: statement(&p["statement"]),
            expect: p["expect"].as_str().unwrap().to_string(),
            file,
        }
    };
    v["proofs"].as_array().unwrap().iter().map(one).collect()
}
fn key() -> [u8; 32] {
    core::array::from_fn(|i| i as u8)
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// With `WRITE_TRACE_VECTORS` set, writes the file instead of reading it.
#[test]
fn the_vectors_hold() {
    let rows: Vec<Value> = cases()
        .iter()
        .map(|c| {
            let (result, digest, n) = run(&key(), &c.statement, &c.proof);
            let name = result.map_or_else(Reason::name, |()| "ACCEPT");
            assert_eq!(name, c.expect, "{}", c.file);
            assert_eq!(result.is_ok(), n == ACCEPTED);
            json!({ "file": c.file, "check": n, "digest": hex(&digest) })
        })
        .collect();
    let all = json!({ "key": hex(&key()), "traces": rows });
    let path = dir().join("trace.json");
    if std::env::var_os("WRITE_TRACE_VECTORS").is_some() {
        std::fs::write(path, serde_json::to_string_pretty(&all).unwrap() + "\n").unwrap();
    } else {
        assert_eq!(read("trace.json"), all);
    }
}

#[test]
fn a_trace_belongs_to_its_key_statement_and_proof() {
    let c = cases().remove(0);
    let (ok, d) = trace(&key(), &c.statement, &c.proof);
    assert!(ok);
    assert_eq!(trace(&key(), &c.statement, &c.proof), (true, d));
    let (ok, other) = trace(&[9; 32], &c.statement, &c.proof);
    assert!(ok && other != d);
    let mut wrong = c.statement.clone();
    wrong[40] ^= 1;
    let (ok, other) = trace(&key(), &wrong, &c.proof);
    assert!(!ok && other != d);
    // Not a statement or not a proof: the form fails, no item is written.
    let number = |st: &[u8], proof: &[u8]| run(&key(), st, proof).2;
    assert_eq!(number(&c.statement[1..], &c.proof), 0);
    assert_eq!(number(&[], &[]), 0);
    assert_eq!(number(&c.statement, &c.proof[1..]), 0);
}

#[test]
fn a_statement_has_one_form() {
    for c in cases() {
        assert_eq!(c.statement.len(), STATEMENT_BYTES);
        let st = Statement::from_bytes(&c.statement).unwrap();
        assert_eq!(st.to_bytes(), c.statement);
        let mut long = c.statement;
        long.push(0);
        assert!(Statement::from_bytes(&long).is_none());
    }
}

/// Damage all over the proof: always refused, as by the plain check. Past
/// the challenges each damage leaves a digest of its own; before, a spoilt
/// `work` step ends the check early and cheaply.
#[test]
fn damage_shows_in_the_trace() {
    let c = cases().remove(0);
    let st = Statement::from_bytes(&c.statement).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for at in (0..c.proof.len()).step_by(1_009) {
        let mut bad = c.proof.clone();
        bad[at] ^= 1 << (at % 8);
        let (result, digest, n) = run(&key(), &c.statement, &bad);
        assert_eq!(result, verify(&st, &bad), "byte {at}");
        assert!(result.is_err() && n != ACCEPTED, "byte {at} may change");
        if (2..7).contains(&n) {
            assert!(seen.insert(digest), "byte {at} leaves no mark");
        }
    }
    assert!(seen.len() > 80, "{}", seen.len());
}

/// Every bit of every byte. Long; for a machine with time: a bit that may
/// change would be a false alarm of paid checking.
#[test]
#[ignore = "about 1.3 million checks"]
fn no_bit_of_a_proof_is_free() {
    let c = cases().remove(0);
    let st = Statement::from_bytes(&c.statement).unwrap();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for t in 0..threads {
            let (st, proof) = (&st, &c.proof);
            s.spawn(move || {
                let mut b = proof.clone();
                for at in (t..proof.len()).step_by(threads) {
                    for bit in 0..8 {
                        b[at] ^= 1 << bit;
                        assert!(verify(st, &b).is_err(), "byte {at} bit {bit}");
                        b[at] ^= 1 << bit;
                    }
                }
            });
        }
    });
}
