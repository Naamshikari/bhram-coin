//! Leader chains: the lottery's own randomness, from hashes alone.
use bhram_core::chain::{CHAIN_CHECKPOINT, CHAIN_LEN};
use bhram_core::*;
use std::sync::OnceLock;
use std::time::Instant;

fn val(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Validator).unwrap()
}
/// One chain from height 100, made once for all tests here.
fn chain() -> &'static (KeyPair, ChainSecret) {
    static C: OnceLock<(KeyPair, ChainSecret)> = OnceLock::new();
    C.get_or_init(|| {
        let k = val(1);
        let s = k.leader_chain(3, 100);
        (k, s)
    })
}

#[test]
fn reveals_check_in_order_and_only_once() {
    let (k, secret) = chain();
    let public = *secret.public();
    let who = k.commit();
    let last = public.last_height();
    assert_eq!(last, 100 + u64::from(CHAIN_LEN) - 1);
    let mut known = public.start();
    // Heights shown by this leader: some with gaps, around checkpoints,
    // and the very last one.
    let c = u64::from(CHAIN_CHECKPOINT);
    for h in [
        100,
        101,
        105,
        99 + c,
        100 + c,
        101 + c,
        100 + 7 * c + 3,
        last - 1,
        last,
    ] {
        let x = secret.reveal(h).unwrap();
        // Another value, a height already passed, a height not reached.
        let mut other = x;
        other.0[0] ^= 1;
        assert!(public.verify(&who, &known, h, &other).is_err(), "{h}");
        assert!(public.verify(&who, &known, h + 1, &x).is_err() || h == last);
        known = public.verify(&who, &known, h, &x).unwrap();
        assert_eq!(known.position, public.position(h).unwrap());
        assert!(public.verify(&who, &known, h, &x).is_err(), "shown twice");
    }
    assert!(secret.reveal(99).is_err());
    assert!(secret.reveal(last + 1).is_err());
    assert_eq!(public.position(last + 1), None);
}

#[test]
fn an_element_belongs_to_one_validator_chain_and_height() {
    let (k, secret) = chain();
    let public = *secret.public();
    let x = secret.reveal(200).unwrap();
    let start = public.start();
    public.verify(&k.commit(), &start, 200, &x).unwrap();
    assert!(public.verify(&val(2).commit(), &start, 200, &x).is_err());
    for other in [
        LeaderChain {
            number: 4,
            ..public
        },
        LeaderChain {
            first_height: 101,
            ..public
        },
    ] {
        assert!(other.verify(&k.commit(), &start, 200, &x).is_err());
    }
}

#[test]
fn the_same_words_give_the_same_values_after_a_restore() {
    let (_, secret) = chain();
    let again = val(1).leader_chain(3, 100);
    assert_eq!(again.public(), secret.public());
    for h in [100, 5_000, 1_000_000] {
        assert_eq!(again.reveal(h).unwrap(), secret.reveal(h).unwrap());
    }
    assert_ne!(
        val(1).leader_chain(4, 100).public().end,
        secret.public().end
    );
    assert_ne!(
        val(2).leader_chain(3, 100).public().end,
        secret.public().end
    );
}

/// The longest check there is: the last height straight from the end.
/// Run with --release to see the real cost; the number is printed.
#[test]
fn worst_case_check() {
    let (k, secret) = chain();
    let public = *secret.public();
    let last = public.last_height();
    let x = secret.reveal(last).unwrap();
    let t = Instant::now();
    public
        .verify(&k.commit(), &public.start(), last, &x)
        .unwrap();
    println!("worst case, {CHAIN_LEN} hashes: {:?}", t.elapsed());
    let t = Instant::now();
    secret
        .reveal(last - u64::from(CHAIN_CHECKPOINT) + 1)
        .unwrap();
    println!("slowest reveal: {:?}", t.elapsed());
}

#[test]
fn registering_a_chain_is_signed_by_the_validator_alone() {
    let (k, secret) = chain();
    let payload = Payload::RegisterChain {
        validator: k.commit(),
        chain: *secret.public(),
    };
    let net = GenesisHash([7; 32]);
    let mut tx = Tx::new(net, payload.clone(), vec![], vec![], Amount::ZERO, 0);
    assert!(tx.check(&net).is_err());
    tx.sign(k).unwrap();
    tx.check(&net).unwrap();
    assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
    let wallet = KeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let mut twice = tx.clone();
    twice.sign(&wallet).unwrap();
    assert!(twice.check(&net).is_err());
    let mut by_wallet = Tx::new(
        net,
        Payload::RegisterChain {
            validator: wallet.commit(),
            chain: *secret.public(),
        },
        vec![],
        vec![],
        Amount::ZERO,
        0,
    );
    by_wallet.sign(&wallet).unwrap();
    assert!(by_wallet.check(&net).is_err());
    let mut fee = tx.clone();
    fee.fee = Amount::from_micro(1).unwrap();
    assert!(fee.check_shape(&net).is_err());
}

#[test]
fn chain_points_decode_strictly() {
    let p = ChainPoint {
        position: CHAIN_LEN,
        value: Hash32([1; 32]),
    };
    assert_eq!(ChainPoint::from_bytes(&p.to_bytes()).unwrap(), p);
    let mut bad = p.to_bytes();
    bad[..4].copy_from_slice(&(CHAIN_LEN + 1).to_le_bytes());
    assert!(ChainPoint::from_bytes(&bad).is_err());
}
