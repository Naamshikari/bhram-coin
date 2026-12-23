//! Prints this program's answer to every proof in a file in the format of
//! docs/private-vectors/vectors.json, for comparison with another
//! verifier: `answers path/to/vectors.json`. One line each: answer, tab,
//! name.
use bhram_private::circuit::Statement;
use bhram_private::proof::{explain, Proof};
use serde_json::Value;

fn bytes(v: &Value) -> Vec<u8> {
    bhram_core::hash::from_hex(v.as_str().unwrap_or(""), 1 << 20).expect("hex")
}
fn digest(v: &Value) -> [u8; 32] {
    bytes(v).try_into().expect("32 bytes")
}
fn statement(v: &Value) -> Statement {
    let number = |k: &str| v[k].as_str().and_then(|s| s.parse().ok()).expect("number");
    Statement {
        root: digest(&v["root"]),
        tree: v["tree"]
            .as_u64()
            .and_then(|t| t.try_into().ok())
            .expect("tree"),
        nullifiers: [0, 1].map(|i| digest(&v["nullifiers"][i])),
        commitments: [0, 1].map(|i| digest(&v["commitments"][i])),
        value_in: number("value_in"),
        value_out: number("value_out"),
        context: digest(&v["context"]),
    }
}
/// `InputTree` as `INPUT_TREE`.
fn name(r: &impl core::fmt::Debug) -> String {
    let mut out = String::new();
    for c in format!("{r:?}").chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

fn main() {
    let path = std::path::PathBuf::from(std::env::args().nth(1).expect("path to vectors.json"));
    let index: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("readable")).expect("JSON");
    let file = |v: &Value| {
        std::fs::read(path.with_file_name(v.as_str().unwrap_or(""))).expect("proof file")
    };
    let list = |k: &str| index[k].as_array().cloned().unwrap_or_default();
    let show = |what: &Value, s: &Statement, p: Vec<u8>| {
        let answer = explain(s, &Proof(p)).map_or_else(|r| name(&r), |()| "ACCEPT".into());
        println!("{answer}\t{}", what.as_str().unwrap_or(""));
    };
    for v in list("proofs") {
        show(&v["file"], &statement(&v["statement"]), file(&v["file"]));
    }
    let first = &index["proofs"][0];
    let base = file(&first["file"]);
    for v in list("changes") {
        let s = statement(v.get("statement").unwrap_or(&first["statement"]));
        let mut p = base.clone();
        if let Some(c) = v.get("change") {
            let n = |k: &str| c[k].as_u64().unwrap_or(0) as usize;
            let mut new = bytes(&c["insert"]);
            new.resize(new.len() + n("zeros"), 0);
            p.splice(n("at")..n("at") + n("remove"), new);
        }
        show(&v["name"], &s, p);
    }
}
