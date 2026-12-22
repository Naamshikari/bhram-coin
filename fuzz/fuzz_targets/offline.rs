//! Everything a stranger's phone, a node or a certificate can send to
//! offline cash. First byte picks the reader.
#![no_main]
use bhram_core::{Decode, Encode};
use bhram_offline::module::{Call, KINDS};
use bhram_offline::session::{Hello, Invite, Message};
use bhram_offline::*;
use libfuzzer_sys::fuzz_target;

fn same<T: Decode + Encode>(b: &[u8]) {
    if let Ok(v) = T::from_bytes(b) {
        assert_eq!(v.to_bytes(), b);
    }
}
fuzz_target!(|data: &[u8]| {
    let Some((which, b)) = data.split_first() else {
        return;
    };
    match which % 13 {
        0 => same::<Lot>(b),
        1 => same::<SignedHop>(b),
        2 => same::<HeldNote>(b),
        3 => same::<CopyProof>(b),
        4 => same::<Flag>(b),
        5 => same::<Message>(b),
        6 => {
            same::<Invite>(b);
            same::<Hello>(b);
        }
        7 => same::<attest::Evidence>(b),
        8 => same::<bhram_offline::ledger::Certificate>(b),
        9 => {
            let _ = attest::android::describe(b);
        }
        10 => {
            let _ = attest::x509::Cert::parse(b);
        }
        11 => {
            let app = attest::apple::AppleApp { app_id: "A.b".into(), development: true };
            let _ = app.verify(b, &[0; 32], 1_709_290_000_000);
        }
        _ => {
            for k in KINDS {
                if let Ok(c) = Call::parse(k, b) {
                    assert_eq!(c.body(), b);
                }
            }
        }
    }
});
