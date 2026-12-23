//! The files of docs/private-vectors/halves, for the tests and the
//! `halves_damage` example.
#![allow(dead_code)]

use bhram_verify2::transcript::unhex;
use bhram_verify2::{verify_spend, verify_tap, HalvesStatement, Reason};
use serde_json::Value;
use std::path::PathBuf;

pub fn path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/private-vectors/halves").join(file)
}

pub fn json(file: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path(file)).expect("vector file")).expect("json")
}

pub fn text(v: &Value) -> &str {
    v.as_str().expect("text")
}

pub fn h32(v: &Value) -> [u8; 32] {
    unhex(text(v)).expect("hex").try_into().expect("32 bytes")
}

fn statement(v: &Value) -> HalvesStatement {
    let two = |k: &str| [h32(&v[k][0]), h32(&v[k][1])];
    let number = |k: &str| text(&v[k]).parse().expect("number");
    HalvesStatement {
        root: h32(&v["root"]),
        numbers: two("numbers"),
        taps: two("taps"),
        commitments: two("commitments"),
        value_in: number("value_in"),
        value_out: number("value_out"),
        context: h32(&v["context"]),
    }
}

pub struct Case {
    pub file: String,
    pub spend: bool,
    pub statement: HalvesStatement,
    pub expect: String,
    pub bytes: Vec<u8>,
}

impl Case {
    pub fn check(&self, st: &HalvesStatement, bytes: &[u8]) -> Result<(), Reason> {
        if self.spend {
            verify_spend(&st.root, &st.numbers, &st.taps, bytes)
        } else {
            verify_tap(&st.taps, &st.commitments, st.value_in, st.value_out, &st.context, bytes)
        }
    }

    /// The answer when the byte at `at` is changed by xor.
    pub fn damaged(&self, at: usize, xor: u8) -> &'static str {
        let mut b = self.bytes.clone();
        b[at] ^= xor;
        name(self.check(&self.statement, &b))
    }
}

pub fn name(r: Result<(), Reason>) -> &'static str {
    r.map_or_else(Reason::name, |()| "ACCEPT")
}

pub fn cases() -> Vec<Case> {
    let v = json("vectors.json");
    let proofs = v["proofs"].as_array().expect("proofs");
    proofs
        .iter()
        .map(|p| Case {
            file: text(&p["file"]).to_string(),
            spend: match text(&p["half"]) {
                "spend" => true,
                "tap" => false,
                other => panic!("half {other}"),
            },
            statement: statement(&p["statement"]),
            expect: text(&p["expect"]).to_string(),
            bytes: std::fs::read(path(text(&p["file"]))).expect("proof"),
        })
        .collect()
}

pub fn case<'a>(all: &'a [Case], file: &str) -> &'a Case {
    all.iter().find(|c| c.file == file).expect("file in vectors.json")
}
