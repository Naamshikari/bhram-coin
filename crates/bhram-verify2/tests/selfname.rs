//! docs/SELFNAME-SPEC.md: every vector, every truncation, damaged bytes,
//! other statements.

#[path = "support/selfname.rs"]
mod support;

use bhram_verify2::hashes::{bk, selfname_key};
use bhram_verify2::selfname::{context, verify_selfname, SelfnameStatement, MAX_PROOF_BYTES};
use bhram_verify2::Reason;
use support::*;

#[test]
fn hashes_and_context() {
    let v = json("vectors.json");
    let msg: [u8; 64] = core::array::from_fn(|i| i as u8);
    for x in ["leaf", "chain", "bond", "node", "tag"] {
        let k = selfname_key(x);
        assert_eq!(k, h32(&v["hashes"][x]["key"]), "{x}");
        assert_eq!(bk(&k, &msg), h32(&v["hashes"][x]["hash_of_bytes_0_to_63"]), "{x}");
    }
    let n = &v["note"];
    assert_eq!(context(&h32(&n["genesis"]), &hex(&n["record"])), h32(&n["context"]));
}

#[test]
fn vectors() {
    let all = cases();
    let bad: Vec<String> = all
        .iter()
        .filter_map(|c| {
            let got = c.answer();
            (got != c.expect).then(|| format!("{}: expected {}, got {got}", c.name, c.expect))
        })
        .collect();
    assert_eq!(all.len(), 65);
    assert!(bad.is_empty(), "{} of 65 disagree:\n{}", bad.len(), bad.join("\n"));
}

/// This crate's answers to single changed bytes; written by the example
/// `selfname_damage`, for the first program to be held against.
#[test]
fn damage() {
    let all = cases();
    let v = json("verify2-damage.json");
    let mut n = 0;
    for (file, list) in v.as_object().expect("files") {
        let c = all.iter().find(|c| &c.name == file).expect("file");
        for d in list.as_array().expect("list") {
            let (at, xor) = (d[0].as_u64().expect("at"), d[1].as_u64().expect("xor"));
            assert_eq!(c.damaged(at as usize, xor as u8), text(&d[2]), "{file} {d}");
            assert_ne!(text(&d[2]), "ACCEPT");
            n += 1;
        }
    }
    assert!(n > 1000, "{n}");
}

#[test]
fn every_truncation_is_an_encoding_fault() {
    let all = cases();
    std::thread::scope(|s| {
        for c in all.iter().filter(|c| c.expect == "ACCEPT") {
            for part in 0..4 {
                s.spawn(move || {
                    for len in (part..c.bytes.len()).step_by(4) {
                        let got = verify_selfname(&c.statement, &c.bytes[..len]);
                        assert_eq!(got, Err(Reason::Encoding), "{} {len}", c.name);
                    }
                });
            }
        }
    });
}

#[test]
fn form() {
    for c in cases().iter().filter(|c| c.expect == "ACCEPT") {
        let mut b = c.bytes.clone();
        b.resize(MAX_PROOF_BYTES, 0);
        assert_eq!(verify_selfname(&c.statement, &b), Err(Reason::Encoding));
        b.push(0);
        assert_eq!(verify_selfname(&c.statement, &b), Err(Reason::Size));
        let at = c.bytes.len() - 5;
        assert_eq!(c.bytes[at], 14);
        for h in (0..128u8).filter(|h| *h != 14) {
            assert_eq!(c.damaged(at, 14 ^ h), "HEIGHT");
        }
        assert_eq!(c.damaged(c.bytes.len() - 4, 1), "SHAPE");
    }
}

/// Every field of the statement, one bit in every byte, and the epoch.
#[test]
fn other_statements() {
    for c in cases().iter().filter(|c| c.expect == "ACCEPT") {
        let mut others: Vec<SelfnameStatement> = Vec::new();
        for byte in 0..32 {
            let bit = 1 << (byte % 8);
            for f in 0..4 {
                let mut s = c.statement.clone();
                [&mut s.r, &mut s.bond_root, &mut s.tag, &mut s.context][f][byte] ^= bit;
                others.push(s);
            }
        }
        for e in [1u32, 1 << 16, 1 << 31] {
            others.push(SelfnameStatement { epoch: c.statement.epoch ^ e, ..c.statement.clone() });
        }
        let mut swap = c.statement.clone();
        std::mem::swap(&mut swap.r, &mut swap.tag);
        others.push(swap);
        for s in &others {
            assert!(verify_selfname(s, &c.bytes).is_err());
        }
    }
}

/// A self-naming proof is no pool proof, and the other way round.
#[test]
fn kinds_do_not_mix() {
    let all = cases();
    let c = &all[0];
    let st = bhram_verify2::Statement {
        root: c.statement.r,
        tree: c.statement.epoch,
        nullifiers: [c.statement.bond_root, c.statement.tag],
        commitments: [c.statement.r, c.statement.tag],
        value_in: 0,
        value_out: 0,
        context: c.statement.context,
    };
    assert!(bhram_verify2::verify(&st, &c.bytes).is_err());
    let z = [[0u8; 32]; 2];
    assert!(bhram_verify2::verify_spend(&z[0], &z, &z, &c.bytes).is_err());
    let pool = std::fs::read(path("../private-vectors/valid-1.proof")).expect("pool proof");
    assert!(verify_selfname(&c.statement, &pool).is_err());
}
