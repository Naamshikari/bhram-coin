//! The transaction vector (section 9, about to change): the statement
//! follows from the bytes, and the proof inside is accepted. Only what is
//! needed for that is read here; the rules of the ledger are not checked.

use bhram_verify2::hashes::tagged;
use bhram_verify2::transcript::unhex;
use bhram_verify2::{verify, Statement};
use serde_json::Value;
use std::path::PathBuf;

const SEALED: usize = 1169;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/docs/private-vectors")
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

fn arr32(b: &[u8], at: usize) -> [u8; 32] {
    b[at..at + 32].try_into().unwrap()
}

/// unsigned(tx) of a shield -> (statement, proof bytes).
fn shield(tx: &[u8]) -> (Statement, Vec<u8>) {
    let kind = tx[34];
    assert_eq!(kind, 32, "a shield");
    let body_len = u32_at(tx, 35);
    let body = 39;
    let mut at = body;
    let root = arr32(tx, at);
    at += 32;
    let tree = u32_at(tx, at) as u32;
    at += 4;
    let n0 = arr32(tx, at);
    let n1 = arr32(tx, at + 32);
    let c0 = arr32(tx, at + 64);
    let c1 = arr32(tx, at + 96);
    at += 128 + 2 * SEALED;
    let deposit = u64::from_le_bytes(tx[at..at + 8].try_into().unwrap());
    at += 8;
    let proof_len = u32_at(tx, at);
    let proof_at = at + 4;
    assert_eq!(proof_at + proof_len, body + body_len);
    let proof = tx[proof_at..proof_at + proof_len].to_vec();

    // The same transaction with an empty proof: body shortened, length 0.
    let mut empty = Vec::new();
    empty.extend_from_slice(&tx[..35]);
    empty.extend_from_slice(&((body_len - proof_len) as u32).to_le_bytes());
    empty.extend_from_slice(&tx[body..at]);
    empty.extend_from_slice(&0u32.to_le_bytes());
    // The file is a whole transaction: unsigned(tx) and then a list of
    // signatures, here empty (u32 count 0). Section 9 does not say so;
    // found by trying (VERIFY2-QUESTIONS.md, Q9).
    let rest = &tx[body + body_len..];
    assert_eq!(&rest[rest.len() - 4..], &[0u8; 4], "no signatures yet");
    empty.extend_from_slice(&rest[..rest.len() - 4]);
    let inner = tagged(b"tx", &[&empty]);
    let context = tagged(b"pool-context", &[&inner]);
    let st = Statement {
        root,
        tree,
        nullifiers: [n0, n1],
        commitments: [c0, c1],
        value_in: deposit,
        value_out: 0,
        context,
    };
    (st, proof)
}

#[test]
fn shield_statement_follows_from_the_bytes() {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(dir().join("vectors.json")).unwrap()).unwrap();
    let t = &v["transaction"];
    let tx = std::fs::read(dir().join(t["file"].as_str().unwrap())).unwrap();
    let (st, proof) = shield(&tx);
    let h = |k: &Value| -> [u8; 32] { unhex(k.as_str().unwrap()).unwrap().try_into().unwrap() };
    let s = &t["statement"];
    assert_eq!(st.root, h(&s["root"]));
    assert_eq!(st.tree as u64, s["tree"].as_u64().unwrap());
    assert_eq!(st.nullifiers, [h(&s["nullifiers"][0]), h(&s["nullifiers"][1])]);
    assert_eq!(st.commitments, [h(&s["commitments"][0]), h(&s["commitments"][1])]);
    assert_eq!(st.value_in.to_string(), s["value_in"].as_str().unwrap());
    assert_eq!(st.value_out.to_string(), s["value_out"].as_str().unwrap());
    assert_eq!(st.context, h(&s["context"]), "context derived as in section 9");
    assert_eq!(verify(&st, &proof), Ok(()));
}
