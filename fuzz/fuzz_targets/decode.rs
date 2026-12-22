#![no_main]
//! Any bytes: no crash, and what decodes has exactly one encoding.
use bhram_core::*;
use libfuzzer_sys::fuzz_target;

fn canonical<T: Decode + Encode>(bytes: &[u8]) -> Option<T> {
    let v = T::from_bytes(bytes).ok()?;
    assert_eq!(v.to_bytes(), bytes);
    Some(v)
}

fuzz_target!(|data: &[u8]| {
    let Some((which, bytes)) = data.split_first() else {
        return;
    };
    match which % 8 {
        0 => {
            if let Some(tx) = canonical::<Tx>(bytes) {
                let _ = tx.check(&tx.network);
            }
        }
        1 => drop(canonical::<Block>(bytes)),
        2 => drop(canonical::<Vote>(bytes)),
        3 => {
            canonical::<Commit>(bytes);
            canonical::<CommitSigs>(bytes);
            canonical::<TxProof>(bytes);
        }
        4 => {
            if let Some(p) = canonical::<BodyProof>(bytes) {
                let _ = p.verify(&Hash32::ZERO);
            }
        }
        5 => {
            if let Some(n) = canonical::<Note>(bytes) {
                let _ = n.lock.map(|l| l.check(&n.owner));
            }
        }
        6 => drop(canonical::<PublicKeys>(bytes)),
        _ => {
            let text = String::from_utf8_lossy(bytes);
            let _ = text.parse::<Address>();
            let _ = text.parse::<Amount>();
            let _ = Mnemonic::parse(&text);
        }
    }
});
