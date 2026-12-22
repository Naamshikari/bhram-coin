//! Property tests: arithmetic laws, and hostile bytes never panic and are
//! never accepted.
#![cfg(not(target_os = "wasi"))]

use bhram_verify2::field::{E, F, P};
use bhram_verify2::transcript::unhex;
use bhram_verify2::{verify, Statement};
use proptest::prelude::*;
use std::path::PathBuf;
use std::sync::OnceLock;

fn f() -> impl Strategy<Value = F> {
    (0u32..P).prop_map(|v| F::new(v as u64))
}

fn e() -> impl Strategy<Value = E> {
    proptest::array::uniform5(f()).prop_map(E)
}

fn base() -> &'static (Statement, Vec<u8>) {
    static B: OnceLock<(Statement, Vec<u8>)> = OnceLock::new();
    B.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/docs/private-vectors");
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("vectors.json")).unwrap()).unwrap();
        let p = &v["proofs"][0];
        let s = &p["statement"];
        let h = |x: &serde_json::Value| -> [u8; 32] { unhex(x.as_str().unwrap()).unwrap().try_into().unwrap() };
        let st = Statement {
            root: h(&s["root"]),
            tree: s["tree"].as_u64().unwrap() as u32,
            nullifiers: [h(&s["nullifiers"][0]), h(&s["nullifiers"][1])],
            commitments: [h(&s["commitments"][0]), h(&s["commitments"][1])],
            value_in: s["value_in"].as_str().unwrap().parse().unwrap(),
            value_out: s["value_out"].as_str().unwrap().parse().unwrap(),
            context: h(&s["context"]),
        };
        let bytes = std::fs::read(dir.join(p["file"].as_str().unwrap())).unwrap();
        (st, bytes)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn extension_is_a_field(a in e(), b in e(), c in e()) {
        prop_assert_eq!(a.mul(b), b.mul(a));
        prop_assert_eq!(a.mul(b).mul(c), a.mul(b.mul(c)));
        prop_assert_eq!(a.mul(b.add(c)), a.mul(b).add(a.mul(c)));
        if let Some(i) = a.inv() {
            prop_assert_eq!(a.mul(i), E::ONE);
        } else {
            prop_assert!(a.is_zero());
        }
        prop_assert_eq!(a.frobenius(), a.pow(P as u64));
    }

    #[test]
    fn byte_form_reads_back(x in f()) {
        prop_assert_eq!(F::from_bytes(x.to_bytes()), Some(x));
    }

    #[test]
    fn random_bytes_are_refused(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        prop_assert!(verify(&base().0, &bytes).is_err());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any change of 1 to 8 bytes of the valid proof is refused.
    #[test]
    fn damaged_proofs_are_refused(at in 0usize..1_000_000, xs in proptest::collection::vec(1u8..=255, 1..8)) {
        let (st, good) = base();
        let mut b = good.clone();
        let at = at % b.len();
        for (i, x) in xs.iter().enumerate() {
            if let Some(byte) = b.get_mut(at + i) {
                *byte ^= x;
            }
        }
        prop_assert!(verify(st, &b).is_err());
    }

    /// Any change of the statement is refused.
    #[test]
    fn other_statements_are_refused(field in 0usize..7, byte in 0usize..32, x in 1u8..=255) {
        let (st, good) = base();
        let mut s = st.clone();
        match field {
            0 => s.root[byte] ^= x,
            1 => s.tree ^= x as u32,
            2 => s.nullifiers[byte % 2][byte] ^= x,
            3 => s.commitments[byte % 2][byte] ^= x,
            4 => s.value_in ^= x as u64,
            5 => s.value_out ^= x as u64,
            _ => s.context[byte] ^= x,
        }
        prop_assert!(verify(&s, good).is_err());
    }
}
