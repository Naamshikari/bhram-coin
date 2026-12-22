//! Every vector of spec/docs/private-vectors/vectors.json: same answer,
//! same reason.

use bhram_verify2::transcript::unhex;
use bhram_verify2::{hashes, verify, Statement};
use serde_json::Value;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/docs/private-vectors")
}

fn vectors() -> Value {
    let text = std::fs::read_to_string(dir().join("vectors.json")).expect("vectors.json");
    serde_json::from_str(&text).expect("json")
}

fn h32(v: &Value) -> [u8; 32] {
    let b = unhex(v.as_str().expect("hex")).expect("hex");
    b.try_into().expect("32 bytes")
}

pub fn statement(v: &Value) -> Statement {
    let num = |k: &str| -> u64 {
        match &v[k] {
            Value::String(s) => s.parse().expect("number"),
            other => other.as_u64().expect("number"),
        }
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
}

fn answer(st: &Statement, bytes: &[u8]) -> String {
    match verify(st, bytes) {
        Ok(()) => "ACCEPT".to_string(),
        Err(r) => r.name().to_string(),
    }
}

#[test]
fn hash_vectors() {
    let v = vectors();
    let msg: [u8; 64] = core::array::from_fn(|i| i as u8);
    for x in ["owner", "note", "node"] {
        let k = hashes::key(x);
        assert_eq!(k, h32(&v["hashes"][x]["key"]), "key {x}");
        assert_eq!(hashes::bk(&k, &msg), h32(&v["hashes"][x]["hash_of_bytes_0_to_63"]), "hash {x}");
    }
}

#[test]
fn proof_vectors() {
    let v = vectors();
    let proofs = v["proofs"].as_array().expect("proofs");
    let mut bad = Vec::new();
    let mut n = 0;
    for p in proofs {
        let bytes = std::fs::read(dir().join(p["file"].as_str().expect("file"))).expect("file");
        let st = statement(&p["statement"]);
        let got = answer(&st, &bytes);
        n += 1;
        if got != p["expect"].as_str().expect("expect") {
            bad.push(format!("{}: expected {}, got {}", p["file"], p["expect"], got));
        }
    }
    let base_file = proofs[0]["file"].as_str().expect("file");
    let base = std::fs::read(dir().join(base_file)).expect("base");
    let base_st = statement(&proofs[0]["statement"]);
    for c in v["changes"].as_array().expect("changes") {
        let st = if c.get("statement").is_some() { statement(&c["statement"]) } else { base_st.clone() };
        let mut bytes = base.clone();
        if let Some(ch) = c.get("change") {
            let at = ch["at"].as_u64().expect("at") as usize;
            let remove = ch["remove"].as_u64().expect("remove") as usize;
            let mut insert = unhex(ch["insert"].as_str().expect("insert")).expect("hex");
            let zeros = ch.get("zeros").and_then(|z| z.as_u64()).unwrap_or(0) as usize;
            insert.extend(std::iter::repeat_n(0u8, zeros));
            bytes.splice(at..at + remove, insert);
        }
        let got = answer(&st, &bytes);
        n += 1;
        if got != c["expect"].as_str().expect("expect") {
            bad.push(format!("{}: expected {}, got {}", c["name"], c["expect"], got));
        }
    }
    assert_eq!(n, 67);
    assert!(bad.is_empty(), "{} of {n} disagree:\n{}", bad.len(), bad.join("\n"));
}
