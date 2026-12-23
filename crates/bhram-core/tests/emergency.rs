//! The emergency lock's core part: canaries, validator votes and
//! payments with the backup key. When the lock applies is the ledger's.
use bhram_core::params::*;
use bhram_core::*;

const NET: GenesisHash = GenesisHash([7; 32]);

fn wallet(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap()
}
fn amt(m: u64) -> Amount {
    Amount::from_micro(m).unwrap()
}
fn claim(canary: Canary, claimant: OwnerCommit, sig: Vec<u8>) -> Tx {
    let payload = Payload::CanaryClaim(Box::new(CanaryClaim {
        canary,
        claimant,
        sig,
    }));
    Tx::new(NET, payload, vec![], vec![], Amount::ZERO, 0)
}

#[test]
fn canary_keys_follow_the_public_rule() {
    let mut seen = Vec::new();
    for scheme in CanaryScheme::ALL {
        for index in 0..3 {
            let c = Canary { scheme, index };
            let key = c.public_key().unwrap();
            assert_eq!(key, c.public_key().unwrap());
            assert!(!seen.contains(&key));
            seen.push(key);
            assert_eq!(Canary::from_bytes(&c.to_bytes()).unwrap(), c);
        }
    }
    let ed = Canary {
        scheme: CanaryScheme::Ed25519,
        index: 0,
    };
    let bytes: [u8; 32] = ed.public_key().unwrap().try_into().unwrap();
    let ml = [7; 1952];
    // A valid point of prime order, so it could stand as a real key.
    PublicKeys::validator(&bytes, &ml, Hash32::ZERO).unwrap();
}

#[test]
fn a_claim_needs_a_real_canary_signature() {
    let (me, thief) = (wallet(1), wallet(2));
    let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
    for scheme in CanaryScheme::ALL {
        let c = Canary { scheme, index: 0 };
        // A signature by a key that is not the canary, of the right size.
        let any = k
            .sign(SigPurpose::Transaction, &c.message(&me.commit()))
            .unwrap();
        let bytes = any.to_bytes();
        let sig = match scheme {
            CanaryScheme::Ed25519 => bytes[1..65].to_vec(),
            CanaryScheme::MlDsa65 => bytes[65..].to_vec(),
            CanaryScheme::MlDsa44 => vec![1; 2420],
            CanaryScheme::MlDsa87 => vec![1; 4627],
        };
        let tx = claim(c, me.commit(), sig.clone());
        assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
        assert_eq!(tx.check(&NET), Err(CoreError::BadSignature), "{scheme:?}");
        // A signature of another length does not even decode.
        let mut short = tx.clone();
        if let Payload::CanaryClaim(cl) = &mut short.payload {
            cl.sig.pop();
        }
        assert!(Tx::from_bytes(&short.to_bytes()).is_err());
        assert_ne!(c.message(&me.commit()), c.message(&thief.commit()));
    }
    // Nothing else may ride along.
    let c = Canary {
        scheme: CanaryScheme::Ed25519,
        index: 0,
    };
    let mut tx = claim(c, me.commit(), vec![0; 64]);
    tx.fee = amt(MIN_FEE_MICRO);
    assert!(tx.check_shape(&NET).is_err());
}

#[test]
fn an_emergency_vote_comes_from_one_validator_key() {
    let v = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
    let vote = |who: &KeyPair| {
        let payload = Payload::EmergencyVote {
            validator: who.commit(),
            at_ms: 1_800_000_000_000,
        };
        let mut tx = Tx::new(NET, payload, vec![], vec![], Amount::ZERO, 0);
        tx.sign(who).unwrap();
        tx
    };
    let tx = vote(&v);
    tx.check(&NET).unwrap();
    assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
    assert!(vote(&wallet(1)).check(&NET).is_err());
    let mut changed = tx.clone();
    if let Payload::EmergencyVote { at_ms, .. } = &mut changed.payload {
        *at_ms += 1;
    }
    assert_eq!(changed.check(&NET), Err(CoreError::BadSignature));
}

#[test]
fn a_backup_payment_is_bound_to_its_backup_key() {
    let old = wallet(1);
    let backup = BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let input = TxIn {
        note: NoteId([1; 32]),
        unlock: Unlock::Key,
    };
    let to = TxOut {
        value: amt(5_000),
        owner: wallet(2).commit(),
        lock: None,
    };
    let tx = Tx::backup_transfer(
        NET,
        old.public().normal_hash(),
        &backup,
        vec![input],
        vec![to],
        amt(MIN_FEE_MICRO),
        99,
        vec![],
    )
    .unwrap();
    tx.check(&NET).unwrap();
    assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
    match &tx.payload {
        Payload::BackupTransfer(a) => assert_eq!(a.owner(), old.commit()),
        _ => unreachable!(),
    }
    let edits: Vec<fn(&mut Tx)> = vec![
        |t| t.outputs[0].owner = OwnerCommit([3; 32]),
        |t| t.outputs[0].value = amt(5_001),
        |t| t.fee = amt(MIN_FEE_MICRO + 1),
        |t| t.inputs[0].note = NoteId([2; 32]),
        |t| t.valid_until = 9,
    ];
    for (i, e) in edits.iter().enumerate() {
        let mut bad = tx.clone();
        e(&mut bad);
        assert_eq!(bad.check(&NET), Err(CoreError::BadSignature), "edit {i}");
    }
    let mut claim = tx.clone();
    claim.inputs[0].unlock = Unlock::Draw;
    assert!(claim.check_shape(&NET).is_err());
}
