//! The files of docs/selfname-vectors, for the tests and the
//! `selfname_damage` example.
#![allow(dead_code)]

use bhram_verify2::selfname::{verify_selfname, SelfnameStatement};
use bhram_verify2::transcript::unhex;
use bhram_verify2::Reason;
use serde_json::Value;
use std::path::PathBuf;

pub fn path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/selfname-vectors").join(file)
}

pub fn json(file: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path(file)).expect("vector file")).expect("json")
}

pub fn text(v: &Value) -> &str {
    v.as_str().expect("text")
}

pub fn hex(v: &Value) -> Vec<u8> {
    unhex(text(v)).expect("hex")
}

pub fn h32(v: &Value) -> [u8; 32] {
    hex(v).try_into().expect("32 bytes")
}

pub fn statement(v: &Value) -> SelfnameStatement {
    SelfnameStatement {
        r: h32(&v["r"]),
        bond_root: h32(&v["bond_root"]),
        tag: h32(&v["tag"]),
        epoch: v["epoch"].as_u64().and_then(|e| u32::try_from(e).ok()).expect("epoch"),
        context: h32(&v["context"]),
    }
}

pub fn name(r: Result<(), Reason>) -> &'static str {
    r.map_or_else(Reason::name, |()| "ACCEPT")
}

pub struct Case {
    pub name: String,
    pub statement: SelfnameStatement,
    pub bytes: Vec<u8>,
    pub expect: String,
}

impl Case {
    pub fn answer(&self) -> &'static str {
        name(verify_selfname(&self.statement, &self.bytes))
    }

    pub fn damaged(&self, at: usize, xor: u8) -> &'static str {
        let mut b = self.bytes.clone();
        b[at] ^= xor;
        name(verify_selfname(&self.statement, &b))
    }
}

/// The proofs, then the changes of the first one.
pub fn cases() -> Vec<Case> {
    let v = json("vectors.json");
    let mut out = Vec::new();
    for p in v["proofs"].as_array().expect("proofs") {
        out.push(Case {
            name: text(&p["file"]).to_string(),
            statement: statement(&p["statement"]),
            bytes: std::fs::read(path(text(&p["file"]))).expect("proof"),
            expect: text(&p["expect"]).to_string(),
        });
    }
    let base_st = out[0].statement.clone();
    let base = out[0].bytes.clone();
    for c in v["changes"].as_array().expect("changes") {
        let st = if c.get("statement").is_some() { statement(&c["statement"]) } else { base_st.clone() };
        let mut bytes = base.clone();
        if let Some(ch) = c.get("change") {
            let at = ch["at"].as_u64().expect("at") as usize;
            let remove = ch["remove"].as_u64().unwrap_or(0) as usize;
            let mut insert = hex(&ch["insert"]);
            let zeros = ch.get("zeros").and_then(|z| z.as_u64()).unwrap_or(0) as usize;
            insert.extend(std::iter::repeat_n(0u8, zeros));
            bytes.splice(at..at + remove, insert);
        }
        out.push(Case {
            name: text(&c["name"]).to_string(),
            statement: st,
            bytes,
            expect: text(&c["expect"]).to_string(),
        });
    }
    out
}
