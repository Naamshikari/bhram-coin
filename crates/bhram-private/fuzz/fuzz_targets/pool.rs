#![no_main]
//! Bodies, addresses, state records and proofs from arbitrary bytes. The
//! proof half starts from a real proof and overwrites parts of it, so
//! the fuzzer gets past the outer layers. A panic inside the verifier is
//! a finding here even though `verify` catches it, and so is a proof on
//! which the two verifiers differ.
use bhram_core::*;
use bhram_private::body::{self, Body};
use bhram_private::second;
use bhram_private::state::Meta;
use bhram_private::*;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

fn sample() -> &'static Tx {
    static TX: OnceLock<Tx> = OnceLock::new();
    TX.get_or_init(|| {
        let words = Mnemonic::from_entropy(&[1; 32]).unwrap();
        let key = SpendingKey::from_mnemonic(&words, "", 0);
        let to = key.address();
        let terms = Terms {
            network: GenesisHash([1; 32]),
            fee: Amount::from_micro(10_000).unwrap(),
            valid_until: 0, last_epoch: 99,
        };
        let input = TxIn { note: NoteId([1; 32]), unlock: Unlock::Key };
        shield(&key,&terms, vec![input], vec![], vec![], &to, Amount::from_micro(5).unwrap(), &[1; 32]).unwrap()
    })
}

fuzz_target!(|data: &[u8]| {
    let Some((which, bytes)) = data.split_first() else { return };
    if which % 4 == 0 {
        if let Ok(b) = Body::from_bytes(bytes) {
            assert_eq!(b.to_bytes(), bytes);
        }
        if let Ok(m) = Meta::from_bytes(bytes) {
            assert_eq!(m.to_bytes(), bytes);
        }
        if let Ok(a) = PoolAddress::from_bytes(bytes) {
            assert_eq!(a.to_bytes(), bytes);
        }
        let _ = String::from_utf8_lossy(bytes).parse::<PoolAddress>();
        return;
    }
    let tx = sample();
    let (b, moves) = body::parse(tx).unwrap();
    let mut p = body::proof(tx).unwrap();
    let real = p.0.clone();
    // Patches: 3 bytes of place, 1 of length, the bytes. A length of 255
    // cuts the proof there.
    let mut rest = bytes;
    while let Some(([a0, a1, a2, len], tail)) = rest.split_first_chunk::<4>() {
        let at = u32::from_le_bytes([*a0, *a1, *a2, 0]) as usize % real.len();
        if *len == 255 {
            p.0.truncate(at);
            rest = tail;
            continue;
        }
        let n = (*len as usize % 16).min(tail.len());
        let (new, tail) = tail.split_at(n);
        for (x, y) in p.0.iter_mut().skip(at).zip(new) {
            *x = *y;
        }
        rest = tail;
    }
    let answer = second::verify(&body::statement(tx, &b, &moves), &p);
    assert!(!matches!(answer, Err(PoolError::Disagreement(_))));
    assert_eq!(answer.is_ok(), p.0 == real);
});
