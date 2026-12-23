//! Decoders and checks against random and damaged bytes: refused, never a
//! panic, and what decodes encodes back to the same bytes.
mod common;
use bhram_core::encoding::{Decode, Encode};
use bhram_selfname::circuit::{Shape, Statement};
use bhram_core::GenesisHash;
use bhram_selfname::hardware::{Evidence, Hardware, Locks, Subject};
use bhram_selfname::module::{Call, KINDS};
use bhram_selfname::note::{NoteRecord, Opening, Request, Tap};
use bhram_selfname::proof::{self, Proof};
use bhram_selfname::wallet::Arming;
use common::*;
use proptest::prelude::*;

fn round<T: Decode + Encode>(bytes: &[u8]) {
    if let Ok(v) = T::from_bytes(bytes) {
        assert_eq!(v.to_bytes(), bytes);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]
    #[test]
    fn random_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..9000)) {
        round::<Opening>(&bytes);
        round::<NoteRecord>(&bytes);
        round::<Request>(&bytes);
        round::<Tap>(&bytes);
        round::<Arming>(&bytes);
        round::<Hardware>(&bytes);
        // The first byte says which device family.
        for kind in 0..3 {
            let mut e = bytes.clone();
            if let Some(b) = e.first_mut() { *b = kind }
            round::<Evidence>(&e);
            if let Ok(e) = Evidence::from_bytes(&e) {
                let about = Subject {
                    genesis: GenesisHash([1; 32]),
                    owner: who(2),
                    bond: [3; 32],
                    epoch: 4,
                    now_ms: 1_900_000_000_000,
                };
                prop_assert!(Hardware::default().check(&about, &e).is_err());
            }
        }
        for kind in KINDS {
            if let Ok(c) = Call::parse(kind, &bytes) {
                let bhram_core::Payload::Module { body, .. } = c.payload() else { panic!() };
                prop_assert_eq!(&body, &bytes);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]
    /// A real tap, damaged anywhere: either it no longer decodes, or the
    /// payee and the ledger refuse it.
    #[test]
    fn damaged_taps(at in any::<usize>(), mask in 1u8..=255, cut in any::<bool>()) {
        let mut w = World::new(at as u64 % 5);
        let mut p = w.bonded();
        let record = w.arm(&mut p, COIN, 0);
        let req = w.request(who(1));
        let tap = p.pay(&record.id(), &req).unwrap();
        let mut bytes = tap.to_bytes();
        let i = at % bytes.len();
        if cut { bytes.truncate(i) } else { bytes[i] ^= mask }
        if let Ok(t) = Tap::from_bytes(&bytes) {
            prop_assert!(t.check(&record, &req).is_err());
            prop_assert!(w.claim(who(1), &record.id(), &req, &t).is_err());
        }
        // Damaged requests do not fit the tap either.
        let mut rb = req.to_bytes();
        let j = at % rb.len();
        rb[j] ^= mask;
        if let Ok(r) = Request::from_bytes(&rb) {
            prop_assert!(tap.check(&record, &r).is_err());
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]
    #[test]
    fn random_proofs_are_refused(bytes in proptest::collection::vec(any::<u8>(), 0..4000)) {
        let st = Statement { r: [1; 32], bond_root: [2; 32], tag: [3; 32], epoch: 4, context: [5; 32] };
        prop_assert!(proof::verify(Shape::V1, &st, &Proof(bytes)).is_err());
    }
}
