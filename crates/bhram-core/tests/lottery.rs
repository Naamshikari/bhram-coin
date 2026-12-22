//! The verifiable random function used by the witness lottery.
use bhram_core::*;

fn key(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Validator).unwrap()
}

#[test]
fn a_value_is_fixed_by_key_and_message() {
    let (a, b) = (key(1), key(2));
    let value = |k: &KeyPair, m: u8| {
        let proof = k.lottery_prove(&[m; 32]).unwrap();
        assert_eq!(k.lottery_prove(&[m; 32]).unwrap(), proof);
        assert_eq!(LotteryProof::from_bytes(&proof.to_bytes()).unwrap(), proof);
        k.lottery_key().verify(&[m; 32], &proof).unwrap()
    };
    let all = [value(&a, 1), value(&a, 2), value(&b, 1), value(&b, 2)];
    for (i, x) in all.iter().enumerate() {
        assert!(!all[..i].contains(x));
    }
    assert_eq!(all[0], value(&a, 1));
}

#[test]
fn a_proof_is_only_for_its_key_and_message() {
    let (a, b) = (key(1), key(2));
    let proof = a.lottery_prove(&[1; 32]).unwrap();
    assert!(a.lottery_key().verify(&[2; 32], &proof).is_err());
    assert!(b.lottery_key().verify(&[1; 32], &proof).is_err());
    // The value of one message with the proof of another.
    let other = a.lottery_prove(&[2; 32]).unwrap();
    let mut mixed = *proof.as_bytes();
    mixed[..32].copy_from_slice(&other.as_bytes()[..32]);
    let mixed = LotteryProof::from_array(mixed).unwrap();
    for m in [[1; 32], [2; 32]] {
        assert!(a.lottery_key().verify(&m, &mixed).is_err());
    }
}

/// `s` plus the group order is the same scalar written differently.
fn plus_order(s: &mut [u8]) {
    let order: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
        0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];
    let mut carry = 0;
    for (b, o) in s.iter_mut().zip(order) {
        let sum = u16::from(*b) + u16::from(o) + carry;
        *b = sum as u8;
        carry = sum >> 8;
    }
}

#[test]
fn bad_points_and_second_forms_do_not_decode() {
    let good = *key(1).lottery_prove(&[1; 32]).unwrap().as_bytes();
    // Identity, a value above the field prime, a negative one, no point.
    let mut negative = [0; 32];
    negative[0] = 1;
    let mut no_point = [0; 32];
    no_point[0] = 2;
    for bad in [[0; 32], [0xff; 32], negative, no_point] {
        assert_eq!(
            LotteryKey::from_bytes(&bad),
            Err(CoreError::BadPublicKey),
            "{bad:?}"
        );
        let mut p = good;
        p[..32].copy_from_slice(&bad);
        assert_eq!(LotteryProof::from_bytes(&p), Err(CoreError::BadSignature));
    }
    for half in [32..64, 64..96] {
        let mut p = good;
        plus_order(&mut p[half]);
        assert_ne!(p, good);
        assert_eq!(LotteryProof::from_bytes(&p), Err(CoreError::BadSignature));
    }
}

#[test]
fn registering_a_lottery_key_is_signed() {
    let owner = KeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let (val, net) = (key(5), GenesisHash([7; 32]));
    let payload = Payload::Bond {
        validator: val.commit(),
        owner: owner.commit(),
        amount: Amount::from_micro(10).unwrap(),
        lottery_key: val.lottery_key(),
    };
    let input = TxIn {
        note: NoteId([1; 32]),
        unlock: Unlock::Key,
    };
    let fee = Amount::from_micro(params::MIN_FEE_MICRO).unwrap();
    let mut tx = Tx::new(net, payload, vec![input], vec![], fee, 0);
    tx.sign(&owner).unwrap();
    tx.sign(&val).unwrap();
    tx.check(&net).unwrap();
    if let Payload::Bond { lottery_key, .. } = &mut tx.payload {
        *lottery_key = owner.lottery_key();
    }
    assert!(tx.check(&net).is_err());
}
