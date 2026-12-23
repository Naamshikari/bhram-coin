//! Section 12: every vector of docs/private-vectors/halves, every
//! truncation, damaged bytes and other public values.

#[path = "support/halves.rs"]
mod support;

use bhram_verify2::hashes::key2;
use bhram_verify2::{verify_halves, Half, HalvesStatement, Reason};
use support::*;

#[test]
fn keys() {
    let v = json("vectors.json");
    assert_eq!(key2("tag"), h32(&v["keys"]["tag"]));
    assert_eq!(key2("tap"), h32(&v["keys"]["tap"]));
}

#[test]
fn vectors() {
    let all = cases();
    let mut bad = Vec::new();
    for c in &all {
        let got = name(c.check(&c.statement, &c.bytes));
        if got != c.expect {
            bad.push(format!("{}: expected {}, got {got}", c.file, c.expect));
        }
    }
    let v = json("vectors.json");
    let mut n = 0;
    for half in ["spend", "tap"] {
        for d in v["damage"][half].as_array().expect("damage") {
            let c = case(&all, text(&d["file"]));
            assert_eq!(c.spend, half == "spend");
            let (at, xor) = (d["at"].as_u64().expect("at"), d["xor"].as_u64().expect("xor"));
            let got = c.damaged(at as usize, xor as u8);
            n += 1;
            if got != text(&d["expect"]) {
                bad.push(format!("{d}: got {got}"));
            }
        }
    }
    assert_eq!((all.len(), n), (8, 164));
    assert!(bad.is_empty(), "{} disagree:\n{}", bad.len(), bad.join("\n"));
}

/// This crate's own answers on damaged bytes spread over the four valid
/// proofs. Another verifier can be held against the same file.
#[test]
fn damage() {
    let all = cases();
    let v = json("verify2-damage.json");
    let mut n = 0;
    for (file, list) in v.as_object().expect("files") {
        let c = case(&all, file);
        for d in list.as_array().expect("list") {
            let (at, xor) = (d[0].as_u64().expect("at"), d[1].as_u64().expect("xor"));
            assert_eq!(c.damaged(at as usize, xor as u8), text(&d[2]), "{file} {d}");
            assert_ne!(text(&d[2]), "ACCEPT");
            n += 1;
        }
    }
    assert!(n > 2000, "{n}");
}

#[test]
fn every_truncation_is_an_encoding_fault() {
    let all = cases();
    std::thread::scope(|s| {
        for c in all.iter().filter(|c| c.expect == "ACCEPT") {
            s.spawn(move || {
                for len in 0..c.bytes.len() {
                    assert_eq!(c.check(&c.statement, &c.bytes[..len]), Err(Reason::Encoding), "{} {len}", c.file);
                }
            });
        }
    });
}

#[test]
fn form() {
    for c in cases().iter().filter(|c| c.expect == "ACCEPT") {
        let st = &c.statement;
        let limit = if c.spend { 174_080 } else { 153_600 };
        let mut b = c.bytes.clone();
        b.push(0);
        assert_eq!(c.check(st, &b), Err(Reason::Encoding));
        b.resize(limit, 0);
        assert_eq!(c.check(st, &b), Err(Reason::Encoding));
        b.push(0);
        assert_eq!(c.check(st, &b), Err(Reason::Size));
        // Field 18 is the byte before the last four.
        let at = c.bytes.len() - 5;
        assert_eq!(c.bytes[at], if c.spend { 12 } else { 8 });
        for h in (0..128).filter(|h| *h != c.bytes[at]) {
            assert_eq!(c.damaged(at, c.bytes[at] ^ h), "HEIGHT");
        }
        // The unused witness must be 0; 1 is below p.
        assert_eq!(c.damaged(c.bytes.len() - 4, 1), "SHAPE");
        // Two trace roots: SHAPE, before the height is looked at.
        let mut two = c.bytes.clone();
        two[0] = 2;
        two.splice(1..1, [0u8; 32]);
        let at = two.len() - 5;
        two[at] = 13;
        assert_eq!(c.check(st, &two), Err(Reason::Shape));
    }
}

/// A proof of one half is never one of the other, nor a payment of kind 1.
#[test]
fn halves_do_not_pass_for_each_other() {
    let mut all = cases();
    for c in all.iter_mut() {
        c.spend = !c.spend;
        assert!(c.check(&c.statement, &c.bytes).is_err());
        let st = bhram_verify2::Statement {
            root: c.statement.root,
            tree: 0,
            nullifiers: c.statement.numbers,
            commitments: c.statement.commitments,
            value_in: c.statement.value_in,
            value_out: c.statement.value_out,
            context: c.statement.context,
        };
        assert!(bhram_verify2::verify(&st, &c.bytes).is_err());
    }
}

/// Every digest of the statement, one bit in every byte.
fn other_digests(st: &HalvesStatement) -> Vec<(&'static str, HalvesStatement)> {
    let mut out = Vec::new();
    for byte in 0..32 {
        let bit = 1 << (byte % 8);
        let mut put = |what, f: &dyn Fn(&mut HalvesStatement) -> &mut [u8; 32]| {
            let mut s = st.clone();
            f(&mut s)[byte] ^= bit;
            out.push((what, s));
        };
        put("root", &|s| &mut s.root);
        put("numbers", &|s| &mut s.numbers[0]);
        put("numbers", &|s| &mut s.numbers[1]);
        put("taps", &|s| &mut s.taps[0]);
        put("taps", &|s| &mut s.taps[1]);
        put("commitments", &|s| &mut s.commitments[0]);
        put("commitments", &|s| &mut s.commitments[1]);
        put("context", &|s| &mut s.context);
    }
    out
}

#[test]
fn wrong_public_values() {
    let all = cases();
    for c in all.iter().filter(|c| c.expect == "ACCEPT") {
        let mine: &[&str] = if c.spend { &["root", "numbers", "taps"] } else { &["taps", "commitments", "context"] };
        for (what, st) in other_digests(&c.statement) {
            // What a half does not speak of does not change its answer.
            assert_eq!(c.check(&st, &c.bytes).is_err(), mine.contains(&what), "{} {what}", c.file);
        }
        let mut st = c.statement.clone();
        st.numbers.swap(0, 1);
        st.taps.swap(0, 1);
        assert!(c.check(&st, &c.bytes).is_err());
    }
}

#[test]
fn values() {
    let all = cases();
    for c in all.iter().filter(|c| c.expect == "ACCEPT" && !c.spend) {
        let with = |value_in, value_out| HalvesStatement { value_in, value_out, ..c.statement.clone() };
        let (i, o) = (c.statement.value_in, c.statement.value_out);
        // Also the same difference, and a value that is the same mod p or
        // in the low 25 bits only.
        for (a, b) in [(i + 1, o), (i, o + 1), (i + 1, o + 1), (i + (1 << 25), o), (i, o + 0x7800_0001), (o, i)] {
            assert!(c.check(&with(a, b), &c.bytes).is_err(), "{a} {b}");
        }
        assert_ne!(c.check(&with((1 << 49) - 1, o), &c.bytes), Err(Reason::ValueRange));
        // The values come before everything else, the size included.
        for (a, b) in [(1 << 49, o), (i, 1 << 49), (u64::MAX, u64::MAX)] {
            for bytes in [&c.bytes[..], &[], &vec![0; 200_000]] {
                assert_eq!(c.check(&with(a, b), bytes), Err(Reason::ValueRange));
            }
        }
    }
}

#[test]
fn a_payment_needs_both_halves_with_the_same_taps() {
    let all = cases();
    let c = |f| case(&all, f);
    for (a, b) in [("spend-1.proof", "tap-1.proof"), ("spend-2.proof", "tap-2.proof")] {
        let (a, b) = (c(a), c(b));
        assert_eq!(a.statement, b.statement);
        assert_eq!(verify_halves(&a.statement, &a.bytes, &b.bytes), Ok(()));
        for (what, st) in other_digests(&a.statement) {
            let half = verify_halves(&st, &a.bytes, &b.bytes).expect_err(what).0;
            assert_eq!(half == Half::Tap, ["commitments", "context"].contains(&what), "{what}");
        }
        assert_eq!(verify_halves(&a.statement, &[], &[]), Err((Half::Spend, Reason::Encoding)));
        assert_eq!(verify_halves(&a.statement, &a.bytes, &[]), Err((Half::Tap, Reason::Encoding)));
    }
    // Each half true by itself, but of different payments.
    let (a, b) = (c("spend-1.proof"), c("tap-2.proof"));
    assert!(matches!(verify_halves(&a.statement, &a.bytes, &b.bytes), Err((Half::Tap, _))));
    let mixed = HalvesStatement { root: a.statement.root, numbers: a.statement.numbers, ..b.statement.clone() };
    assert!(matches!(verify_halves(&mixed, &a.bytes, &b.bytes), Err((Half::Spend, _))));
}
