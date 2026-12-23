//! Any bytes: no panic, bounded memory and time, one encoding only.
mod hostile;
use bhram_core::*;
use bhram_hostile::{canonical, first_seed, rounds, storm, Meter, Rng};

#[global_allocator]
static METER: Meter = Meter;

#[test]
fn any_bytes() {
    storm(&hostile::readers(), rounds(400));
}

/// The integer and list readers themselves, at every border.
#[test]
fn counts_that_lie_reserve_nothing() {
    for n in [1u32, 4096, 4097, 1 << 20, u32::MAX] {
        let mut b = n.to_le_bytes().to_vec();
        b.extend([1; 64]);
        let (_, used) = bhram_hostile::peak(|| {
            assert!(Reader::new(&b).bytes(usize::MAX, "x").is_err() || n <= 64);
            assert!(Reader::new(&b).list::<Tx>(usize::MAX, "x").is_err());
        });
        assert!(used.unwrap() < 64 * 1024, "{n}: {used:?} bytes");
    }
}

/// decode(encode(x)) = x for values built from random parts.
#[test]
fn random_transactions_round_trip() {
    let mut r = Rng::new(first_seed());
    let any = |r: &mut Rng| {
        let mut b = [0; 32];
        b.copy_from_slice(&r.bytes(32));
        b
    };
    for _ in 0..rounds(2_000) {
        let inputs = (0..r.below(65))
            .map(|_| TxIn {
                note: NoteId(any(&mut r)),
                unlock: match r.below(4) {
                    0 => Unlock::Refund,
                    1 => Unlock::Draw,
                    2 => {
                        let n = 1 + r.below(64);
                        Unlock::Claim { preimage: r.bytes(n) }
                    }
                    _ => Unlock::Key,
                },
            })
            .collect();
        let outputs = (0..r.below(65))
            .map(|_| TxOut {
                value: Amount::from_micro(r.number() % (params::SUPPLY_CAP_MICRO + 1)).unwrap(),
                owner: OwnerCommit(any(&mut r)),
                lock: r.one_in(3).then(|| Lock::Timelock { unlock_at_ms: r.number() }),
            })
            .collect();
        let n = r.below(3_000);
        let kind = 32 + r.below(64) as u8;
        let p = Payload::Module { kind, body: r.bytes(n) };
        let fee = Amount::from_micro(r.number() % params::SUPPLY_CAP_MICRO).unwrap();
        let t = Tx::new(hostile::NET, p, inputs, outputs, fee, r.number());
        let b = t.to_bytes();
        assert_eq!(Tx::from_bytes(&b).as_ref(), Ok(&t));
        assert!(canonical!(Tx)(&b));
        let _ = t.check(&hostile::NET);
    }
}
