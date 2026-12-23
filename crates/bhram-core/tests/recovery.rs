//! Wallet keys of category 5, and recovery with the backup key.
use bhram_core::params::*;
use bhram_core::*;

const NET: GenesisHash = GenesisHash([7; 32]);

fn key(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap()
}
fn amt(m: u64) -> Amount {
    Amount::from_micro(m).unwrap()
}
fn input(n: u8) -> TxIn {
    TxIn {
        note: NoteId([n; 32]),
        unlock: Unlock::Key,
    }
}
fn recovery(of: &KeyPair, backup: &BackupKeyPair, to: &KeyPair) -> Tx {
    let normal = of.public().normal_hash();
    let fee = amt(MIN_FEE_MICRO);
    let inputs = vec![input(1)];
    let mut tx = Tx::recover(NET, normal, backup, to.commit(), inputs, amt(50), fee, 9, vec![]).unwrap();
    tx.sign(to).unwrap();
    tx
}
fn body(tx: &mut Tx) -> &mut Recovery {
    match &mut tx.payload {
        Payload::Recover(r) => r,
        _ => panic!("not a recovery"),
    }
}

#[test]
fn an_address_commits_to_the_backup_key() {
    let (k, backup) = (
        key(1),
        BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap(),
    );
    let keys = k.public();
    assert_eq!(keys.backup(), &backup.public().hash());
    assert_eq!(keys.ml_dsa().len(), 2592);
    let with = |b| {
        let ml = keys.ml_dsa().try_into().unwrap();
        PublicKeys::wallet(keys.ed25519(), ml, b).unwrap().commit()
    };
    assert_eq!(with(backup.public().hash()), k.commit());
    assert_ne!(with(Hash32([1; 32])), k.commit());
    // From a phrase, each index has its own backup.
    let m = Mnemonic::from_entropy(&[5; 32]).unwrap();
    for i in 0..2 {
        let k = KeyPair::from_mnemonic(&m, "x", KeyRole::Wallet, i).unwrap();
        let b = BackupKeyPair::from_mnemonic(&m, "x", KeyRole::Wallet, i).unwrap();
        let other = BackupKeyPair::from_mnemonic(&m, "x", KeyRole::Wallet, i + 1).unwrap();
        assert_eq!(k.public().backup(), &b.public().hash());
        assert_ne!(k.public().backup(), &other.public().hash());
    }
}

#[test]
fn wallet_and_validator_keys_do_not_stand_in_for_each_other() {
    let wallet = key(1);
    let val = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
    assert_eq!(val.public().ml_dsa().len(), 1952);
    let vb = BackupKeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
    assert_eq!(val.public().backup(), &vb.public().hash());
    assert_ne!(wallet.public().ed25519(), val.public().ed25519());
    let d = [3; 32];
    let sig = |k: &KeyPair| k.sign(SigPurpose::Transaction, &d).unwrap();
    let check = |k: &KeyPair, s: &HybridSig| k.public().verify(SigPurpose::Transaction, &d, s);
    check(&val, &sig(&val)).unwrap();
    assert!(check(&val, &sig(&wallet)).is_err());
    assert!(check(&wallet, &sig(&val)).is_err());
    // A wallet key does not vote, nor does its signature fit in a vote.
    let vote = |k| Vote::sign(k, &NET, VoteKind::Prevote, 1, 0, None, None);
    assert!(vote(&wallet).is_err());
    let mut v = vote(&val).unwrap();
    v.sig = sig(&wallet);
    assert!(Vote::from_bytes(&v.to_bytes()).is_err());
    assert!(CommitSigs::from_bytes(&CommitSigs(vec![sig(&wallet)]).to_bytes()).is_err());

    // Each role in a bond needs the right type of key.
    let bond = |validator: &KeyPair, owner: &KeyPair| {
        let payload = Payload::Bond {
            validator: validator.commit(),
            owner: owner.commit(),
            amount: amt(5),
            chain: LeaderChain {
                number: 0,
                first_height: 1,
                end: Hash32([9; 32]),
            },
        };
        let mut tx = Tx::new(NET, payload, vec![input(1)], vec![], amt(MIN_FEE_MICRO), 0);
        tx.sign(validator).unwrap();
        tx.sign(owner).unwrap();
        tx.check(&NET)
    };
    let val2 = KeyPair::from_seed(&[2; 32], KeyRole::Validator).unwrap();
    bond(&val, &wallet).unwrap();
    let wrong = Err(CoreError::Rule("a signer has the wrong type of key"));
    assert_eq!(bond(&key(2), &wallet), wrong);
    assert_eq!(bond(&val, &val2), wrong);
}

#[test]
fn a_recovery_checks_and_round_trips() {
    let (old, new) = (key(1), key(2));
    let backup = BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let tx = recovery(&old, &backup, &new);
    tx.check(&NET).unwrap();
    assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
    assert_eq!(body(&mut tx.clone()).owner(), old.commit());
    assert_eq!(recovery(&old, &backup, &new).to_bytes(), tx.to_bytes());

    // Nothing in it can be changed without the backup key, even by the
    // new owner, who signs last.
    let edits: Vec<fn(&mut Tx)> = vec![
        |t| t.outputs[0].value = amt(51),
        |t| t.fee = amt(MIN_FEE_MICRO + 1),
        |t| t.valid_until = 5,
        |t| t.inputs[0].note = NoteId([2; 32]),
        |t| t.network = GenesisHash([8; 32]),
        |t| {
            let mut sig = body(t).sig.to_bytes();
            sig[20_000] ^= 1;
            body(t).sig = BackupSig::from_bytes(&sig).unwrap();
        },
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut bad = tx.clone();
        edit(&mut bad);
        bad.sign(&new).unwrap();
        let r = bad.check(&bad.network);
        assert_eq!(r, Err(CoreError::BadSignature), "edit {i}");
    }
    let mut stolen = tx.clone();
    body(&mut stolen).new_owner = key(3).commit();
    stolen.signers.clear();
    stolen.sign(&key(3)).unwrap();
    assert_eq!(stolen.check(&NET), Err(CoreError::BadSignature));
    // The new owner has to agree.
    let mut unsigned = tx.clone();
    unsigned.signers.clear();
    assert!(unsigned.check(&NET).is_err());
}

#[test]
fn a_recovery_cannot_name_a_wallet_it_has_no_key_for() {
    let (victim, new) = (key(3), key(2));
    let wrong = BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let mut tx = recovery(&victim, &wrong, &new);
    assert_ne!(body(&mut tx).owner(), victim.commit());
}

#[test]
fn a_recovery_moves_no_money() {
    let (old, new) = (key(1), key(2));
    let tx = recovery(
        &old,
        &BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap(),
        &new,
    );
    let shape = |edit: &dyn Fn(&mut Tx)| {
        let mut t = tx.clone();
        edit(&mut t);
        t.check_shape(&NET)
    };
    assert_eq!(shape(&|t| t.fee = amt(MAX_RECOVERY_FEE_MICRO)), Ok(()));
    assert!(shape(&|t| t.fee = amt(MAX_RECOVERY_FEE_MICRO + 1)).is_err());
    assert!(shape(&|t| t.fee = Amount::ZERO).is_err());
    assert!(shape(&|t| t.outputs[0].owner = new.commit()).is_err());
    assert!(shape(&|t| t.outputs.clear()).is_err());
    assert!(shape(&|t| t.inputs.clear()).is_err());
    assert!(shape(&|t| t.inputs[0].unlock = Unlock::Draw).is_err());
    assert!(shape(&|t| t.outputs[0].lock = Some(Lock::Timelock { unlock_at_ms: 1 })).is_err());
    assert!(shape(&|t| body(t).new_owner = old.commit()).is_err());
    assert!(shape(&|t| body(t).new_owner = OwnerCommit::ZERO).is_err());
}

#[test]
fn cancelling_needs_the_normal_keys() {
    let (old, thief) = (key(1), key(2));
    let payload = Payload::CancelRecovery {
        owner: old.commit(),
    };
    let mut tx = Tx::new(NET, payload, vec![input(1)], vec![], amt(MIN_FEE_MICRO), 0);
    tx.sign(&thief).unwrap();
    assert!(tx.check(&NET).is_err());
    tx.sign(&old).unwrap();
    tx.check(&NET).unwrap();
}

#[test]
fn a_device_key_signs_and_has_no_backup() {
    for role in [KeyRole::Wallet, KeyRole::Validator] {
        let k = KeyPair::device(&[1; 32], role).unwrap();
        assert_eq!(k.role(), role);
        assert_eq!(
            k.commit(),
            KeyPair::device(&[1; 32], role).unwrap().commit()
        );
        assert!(!k.public().has_backup());
        let normal = KeyPair::from_seed(&[1; 32], role).unwrap();
        assert!(normal.public().has_backup());
        assert_ne!(k.public().ed25519(), normal.public().ed25519());
        assert_ne!(k.public().ml_dsa(), normal.public().ml_dsa());
        let sig = k.sign(SigPurpose::Transaction, &[2; 32]).unwrap();
        let keys = PublicKeys::from_bytes(&k.public().to_bytes()).unwrap();
        keys.verify(SigPurpose::Transaction, &[2; 32], &sig)
            .unwrap();
    }
    // The backup key of the same seed names another wallet.
    let k = KeyPair::device(&[1; 32], KeyRole::Wallet).unwrap();
    let backup = BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let mut tx = recovery(&k, &backup, &key(2));
    assert_ne!(body(&mut tx).owner(), k.commit());
}
