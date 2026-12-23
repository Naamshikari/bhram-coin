//! Behaviour of the public API with real signatures.
use bhram_core::hash::sha3_256;
use bhram_core::merkle::{body_root, merkle_path, merkle_root, merkle_root_from_path};
use bhram_core::params::*;
use bhram_core::*;

const NET: GenesisHash = GenesisHash([7; 32]);

fn key(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap()
}
fn val(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Validator).unwrap()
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
fn pay(to: OwnerCommit, m: u64) -> TxOut {
    TxOut {
        value: amt(m),
        owner: to,
        lock: None,
    }
}
fn transfer() -> Tx {
    let mut tx = Tx::new(
        NET,
        Payload::Transfer,
        vec![input(1)],
        vec![pay(key(2).commit(), 5)],
        amt(MIN_FEE_MICRO),
        9,
    );
    tx.sign(&key(1)).unwrap();
    tx
}
fn why(r: Result<()>) -> String {
    r.unwrap_err().to_string()
}

#[test]
fn a_signed_transfer_round_trips_and_checks() {
    let tx = transfer();
    tx.check(&NET).unwrap();
    let bytes = tx.to_bytes();
    let back = Tx::from_bytes(&bytes).unwrap();
    assert_eq!(back, tx);
    assert_eq!(back.to_bytes(), bytes);
    back.check(&NET).unwrap();
    // Signing again gives the identical bytes.
    assert_eq!(transfer().to_bytes(), bytes);
}

#[test]
fn every_signed_field_is_covered() {
    let edits: Vec<fn(&mut Tx)> = vec![
        |t| t.outputs[0].value = amt(6),
        |t| t.outputs[0].owner = key(3).commit(),
        |t| t.outputs[0].lock = Some(Lock::Timelock { unlock_at_ms: 5 }),
        |t| t.inputs[0].note = NoteId([9; 32]),
        |t| t.inputs[0].unlock = Unlock::Refund,
        |t| t.fee = amt(MIN_FEE_MICRO + 1),
        |t| t.valid_until_ms = 10,
        |t| {
            t.payload = Payload::Unstake {
                id: Hash32([1; 32]),
            }
        },
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut tx = transfer();
        let id = tx.hash();
        edit(&mut tx);
        assert_ne!(tx.hash(), id, "edit {i}");
        assert_eq!(tx.check(&NET), Err(CoreError::BadSignature), "edit {i}");
    }
    let other = GenesisHash([8; 32]);
    assert!(why(transfer().check(&other)).contains("another chain"));
    let mut moved = transfer();
    moved.network = other;
    assert_eq!(moved.check(&other), Err(CoreError::BadSignature));
}

#[test]
fn both_signature_halves_are_needed() {
    let tx = transfer();
    let len = tx.to_bytes().len();
    // The signature comes last but for the proof byte: 64 bytes, then
    // ML-DSA.
    assert_eq!(tx.to_bytes()[len - 1], 0, "no proof");
    for from_end in [HybridSig::WALLET_BYTES - 1, 4627 + 1, 4627, 1] {
        let mut bytes = tx.to_bytes();
        bytes[len - 1 - from_end] ^= 1;
        let bad = Tx::from_bytes(&bytes).unwrap();
        assert_eq!(bad.check(&NET), Err(CoreError::BadSignature));
        // The id does not depend on signatures; the block leaf does.
        assert_eq!(bad.hash(), tx.hash());
        assert_ne!(bad.full_hash(), tx.full_hash());
    }
}

#[test]
fn a_half_cannot_be_reused_with_another_partner_key() {
    let (a, b) = (key(1), key(2));
    let mixed = PublicKeys::wallet(
        a.public().ed25519(),
        b.public().ml_dsa().try_into().unwrap(),
        *a.public().backup(),
    )
    .unwrap();
    let d = [3; 32];
    let sig = a.sign(SigPurpose::Transaction, &d).unwrap();
    a.public()
        .verify(SigPurpose::Transaction, &d, &sig)
        .unwrap();
    assert!(mixed.verify(SigPurpose::Transaction, &d, &sig).is_err());
    assert!(b
        .public()
        .verify(SigPurpose::Transaction, &d, &sig)
        .is_err());
}

#[test]
fn a_signature_is_only_valid_for_its_purpose() {
    use SigPurpose::*;
    let all = [
        Transaction,
        Proposal,
        Prevote,
        Precommit,
        Handshake,
        Offline,
    ];
    let k = key(1);
    for made in all {
        let sig = k.sign(made, &[1; 32]).unwrap();
        for used in all {
            let ok = k.public().verify(used, &[1; 32], &sig).is_ok();
            assert_eq!(ok, made == used, "{made:?} as {used:?}");
        }
    }
}

#[test]
fn weak_and_non_canonical_ed25519_keys_are_refused() {
    let (ml, backup) = ([7; 2592], Hash32([1; 32]));
    let ml65 = [7; 1952];
    let mut identity = [0u8; 32];
    identity[0] = 1;
    // Order 4 point, order 2 point, y = p (0) and y = p+1 (1) written
    // non-canonically, and bytes that are not on the curve.
    let mut order2 = [0xff; 32];
    order2[0] = 0xec;
    order2[31] = 0x7f;
    let (mut p, mut p1) = ([0xff; 32], [0xff; 32]);
    (p[0], p[31]) = (0xed, 0x7f);
    (p1[0], p1[31]) = (0xee, 0x7f);
    // y = p+3 is 3, a point of large order in a second spelling.
    let mut p3 = p;
    p3[0] = 0xf0;
    let mut three = [0u8; 32];
    three[0] = 3;
    assert!(PublicKeys::wallet(&three, &ml, backup).is_ok());
    for bad in [identity, [0; 32], order2, p, p1, p3, [2; 32]] {
        assert_eq!(
            PublicKeys::wallet(&bad, &ml, backup),
            Err(CoreError::BadPublicKey),
            "{bad:02x?}"
        );
        assert!(PublicKeys::validator(&bad, &ml65, backup).is_err());
    }
}

#[test]
fn an_ed25519_signature_with_s_plus_l_is_refused() {
    // Order of the group, little-endian.
    const L: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
        0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];
    let k = key(1);
    let sig = k.sign(SigPurpose::Transaction, &[1; 32]).unwrap();
    let mut bytes = sig.to_bytes();
    let mut carry = 0u16;
    for i in 0..32 {
        let t = u16::from(bytes[33 + i]) + u16::from(L[i]) + carry;
        bytes[33 + i] = t as u8;
        carry = t >> 8;
    }
    let twin = HybridSig::from_bytes(&bytes).unwrap();
    assert!(k
        .public()
        .verify(SigPurpose::Transaction, &[1; 32], &twin)
        .is_err());
}

#[test]
fn shape_rules() {
    let base = transfer();
    let shape = |edit: &dyn Fn(&mut Tx)| {
        let mut t = base.clone();
        edit(&mut t);
        why(t.check_shape(&NET))
    };
    assert!(shape(&|t| t.inputs.push(input(1))).contains("spent twice"));
    assert!(shape(&|t| t.inputs.clear()).contains("spends no note"));
    assert!(shape(&|t| t.outputs.clear()).contains("pays nobody"));
    assert!(shape(&|t| t.outputs[0].value = Amount::ZERO).contains("no value"));
    assert!(shape(&|t| t.outputs[0].owner = OwnerCommit::ZERO).contains("no owner"));
    assert!(shape(&|t| t.fee = amt(MIN_FEE_MICRO - 1)).contains("minimum"));
    assert!(
        shape(&|t| t.outputs = vec![pay(key(2).commit(), SUPPLY_CAP_MICRO); 2])
            .contains("supply cap")
    );
    // The fee is part of the total that may not pass the cap.
    assert!(
        shape(&|t| t.outputs = vec![pay(key(2).commit(), SUPPLY_CAP_MICRO)]).contains("supply cap")
    );
    assert!(shape(&|t| t.outputs = vec![pay(key(2).commit(), 1); 65]).contains("size limit"));
}

#[test]
fn signer_list_rules() {
    let mut tx = transfer();
    tx.sign(&key(3)).unwrap();
    tx.sign(&key(3)).unwrap();
    assert_eq!(tx.signers.len(), 2);
    tx.check(&NET).unwrap();
    assert!(tx.signer_keys(&key(3).commit()).is_some());
    let mut swapped = tx.clone();
    swapped.signers.reverse();
    assert!(why(swapped.check(&NET)).contains("sorted"));
    let mut twice = tx.clone();
    twice.signers[1] = twice.signers[0].clone();
    assert!(why(twice.check(&NET)).contains("distinct"));
    tx.signers.clear();
    assert!(why(tx.check(&NET)).contains("missing"));
}

#[test]
fn payload_signers_are_required() {
    let (owner, val) = (key(1), val(5));
    let mut tx = Tx::new(
        NET,
        Payload::Bond {
            validator: val.commit(),
            owner: owner.commit(),
            amount: amt(10),
            chain: LeaderChain {
                number: 0,
                first_height: 1,
                end: Hash32([9; 32]),
            },
        },
        vec![input(1)],
        vec![],
        amt(MIN_FEE_MICRO),
        0,
    );
    tx.sign(&owner).unwrap();
    assert!(why(tx.check(&NET)).contains("missing"));
    tx.sign(&val).unwrap();
    tx.check(&NET).unwrap();
    assert_eq!(tx.total_out().unwrap(), amt(10 + MIN_FEE_MICRO));
    assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
}

#[test]
fn a_withdrawal_needs_no_notes_but_nothing_else_is_free() {
    let mut tx = transfer();
    tx.inputs.clear();
    tx.payload = Payload::Withdraw {
        id: Hash32([1; 32]),
    };
    tx.check_shape(&NET).unwrap();
    tx.payload = Payload::Unstake {
        id: Hash32([1; 32]),
    };
    assert!(tx.check_shape(&NET).is_err());
}

#[cfg(feature = "testnet")]
#[test]
fn faucet_claims_carry_nothing_and_are_signed_by_the_receiver() {
    let me = key(1);
    let mut tx = Tx::new(
        NET,
        Payload::Faucet {
            to: me.commit(),
            amount: amt(5),
            nonce: 0,
        },
        vec![],
        vec![],
        Amount::ZERO,
        0,
    );
    tx.sign(&key(2)).unwrap();
    assert!(why(tx.check(&NET)).contains("missing"));
    tx.signers.clear();
    tx.sign(&me).unwrap();
    tx.check(&NET).unwrap();
    tx.fee = amt(MIN_FEE_MICRO);
    assert!(why(tx.check_shape(&NET)).contains("faucet"));
}

#[cfg(not(feature = "testnet"))]
#[test]
fn a_mainnet_build_has_no_faucet() {
    assert_eq!(
        Payload::from_bytes(&[1; 49]),
        Err(CoreError::UnknownTxKind(1))
    );
}

#[test]
fn undefined_kinds_do_not_decode() {
    for k in (20..22).chain(24..32).chain(96..=255u8) {
        assert_eq!(
            Payload::from_bytes(&[k; 100]),
            Err(CoreError::UnknownTxKind(k))
        );
    }
}

/// One form each, and nothing beside the notice itself.
#[test]
fn rules_votes_and_traps_have_one_form() {
    let (v, who) = (key(3).commit(), key(2).commit());
    let vote = |rules, ready| Payload::RulesVote {
        validator: v,
        rules,
        ready,
    };
    let trap = Payload::TrapClaim(Box::new(TrapClaim {
        module: 1,
        claimant: who,
        proof: vec![7; 40],
    }));
    let new = Payload::PublishRules(vec![5; 90]);
    for (p, n) in [(new.clone(), 17), (vote(Hash32([1; 32]), true), 18), (trap.clone(), 19)] {
        let bytes = p.to_bytes();
        assert_eq!((bytes[0], p.kind().number()), (n, n));
        assert_eq!(Payload::from_bytes(&bytes).unwrap(), p);
        assert!(Payload::from_bytes(&bytes[..bytes.len() - 1]).is_err());
    }
    let tx = |p, fee| Tx::new(NET, p, vec![], vec![], amt(fee), 0);
    tx(trap.clone(), 0).check(&NET).unwrap();
    assert!(tx(trap, MIN_FEE_MICRO).check_shape(&NET).is_err());
    assert!(tx(new, MIN_FEE_MICRO).check_shape(&NET).is_err());
    let none = tx(vote(Hash32::default(), true), 0);
    assert!(none.check_shape(&NET).is_err(), "nobody signed");
}

fn module(kind: u8, body: Vec<u8>) -> Tx {
    let payload = Payload::Module { kind, body };
    Tx::new(NET, payload, vec![], vec![], Amount::ZERO, 0)
}

#[test]
fn every_module_kind_decodes_and_needs_nothing_here() {
    for kind in params::MODULE_KINDS {
        let tx = module(kind, vec![kind; 5]);
        tx.check(&NET).unwrap();
        assert_eq!(tx.kind().number(), kind);
        assert_eq!(tx.total_out().unwrap(), Amount::ZERO);
        assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
    }
    // Built by hand with another kind's number, it goes nowhere.
    for kind in [0, 5, 31, 96, 255] {
        assert_eq!(
            module(kind, vec![]).check(&NET),
            Err(CoreError::UnknownTxKind(kind))
        );
    }
}

#[test]
fn a_module_transaction_keeps_the_other_rules() {
    let me = key(1);
    let mut tx = module(32, b"proof".to_vec());
    tx.sign(&me).unwrap();
    tx.check(&NET).unwrap();
    // Kind, body and chain are all in the id, so in every signature.
    let changes: [fn(&mut Tx); 3] = [
        |t| {
            if let Payload::Module { kind, .. } = &mut t.payload {
                *kind = 33;
            }
        },
        |t| {
            if let Payload::Module { body, .. } = &mut t.payload {
                body[0] ^= 1;
            }
        },
        |t| t.network = GenesisHash([9; 32]),
    ];
    for change in changes {
        let mut bad = tx.clone();
        change(&mut bad);
        assert_ne!(bad.hash(), tx.hash());
        assert!(bad.check(&bad.network).is_err());
    }
    // What it does carry is still checked.
    let mut bad = module(32, vec![]);
    bad.outputs = vec![TxOut {
        value: Amount::ZERO,
        owner: me.commit(),
        lock: None,
    }];
    assert!(bad.check(&NET).is_err());
}

#[test]
fn a_module_body_is_bounded_by_the_transaction() {
    let empty = module(32, vec![]).to_bytes().len();
    let full = module(32, vec![7; params::MAX_TX_BYTES - empty]);
    full.check(&NET).unwrap();
    assert_eq!(full.to_bytes().len(), params::MAX_TX_BYTES);
    assert_eq!(Tx::from_bytes(&full.to_bytes()).unwrap(), full);
    let over = module(32, vec![7; params::MAX_TX_BYTES - empty + 1]);
    assert!(matches!(over.check(&NET), Err(CoreError::TooLarge(_))));
    assert!(Tx::from_bytes(&over.to_bytes()).is_err());
}

#[test]
fn decoding_is_strict() {
    let good = transfer().to_bytes();
    let mut long = good.clone();
    long.push(0);
    assert_eq!(Tx::from_bytes(&long), Err(CoreError::TrailingBytes));
    for cut in [0, 1, 34, 35, 100, good.len() - 1] {
        assert!(Tx::from_bytes(&good[..cut]).is_err());
    }
    assert!(Tx::from_bytes(&vec![0; MAX_TX_BYTES + 1]).is_err());
    let mut version = good.clone();
    version[0] ^= 1;
    assert!(Tx::from_bytes(&version).is_err());
    assert!(Amount::from_bytes(&(SUPPLY_CAP_MICRO + 1).to_le_bytes()).is_err());
    // An enormous count with no data behind it is an error, not memory.
    let mut r = Reader::new(&[0xff, 0xff, 0, 0, 1]);
    assert_eq!(r.list::<NoteId>(1 << 20, "x"), Err(CoreError::Truncated));
}

#[test]
fn locks_nobody_could_spend_are_refused() {
    let me = key(1).commit();
    let mut m = vec![key(1).commit(), key(2).commit(), key(3).commit()];
    m.sort();
    let multi = |threshold, members: &Vec<OwnerCommit>| Lock::MultiKey {
        threshold,
        members: members.clone(),
    };
    let addr = Lock::multi_key_owner(2, &m);
    multi(2, &m).check(&addr).unwrap();
    assert!(multi(2, &m).check(&me).is_err());
    assert!(multi(3, &m).check(&addr).is_err());
    assert!(multi(0, &m).check(&Lock::multi_key_owner(0, &m)).is_err());
    assert!(multi(4, &m).check(&Lock::multi_key_owner(4, &m)).is_err());
    let dup = vec![m[0], m[0]];
    assert!(multi(2, &dup)
        .check(&Lock::multi_key_owner(2, &dup))
        .is_err());
    assert!(Lock::Timelock { unlock_at_ms: 0 }.check(&me).is_err());
    // Seconds-versus-nanoseconds mistakes would lock money for ages.
    assert!(Lock::Timelock {
        unlock_at_ms: 1_700_000_000_000_000
    }
    .check(&me)
    .is_err());
    let base = Allowance {
        spender: key(2).commit(),
        limit: amt(5),
        period_ms: 60_000,
        start_ms: 1,
        expires_at_ms: None,
        payees: vec![],
        revocable: false,
        period: 0,
        spent: Amount::ZERO,
    };
    let allowance = |limit, period_ms, spent| {
        Lock::Allowance(Allowance {
            limit: amt(limit),
            period_ms,
            spent: amt(spent),
            ..base.clone()
        })
    };
    for (expires_at_ms, payees, ok) in [
        (Some(2), vec![], true),
        (Some(1), vec![], false),
        (None, m.clone(), true),
        (None, vec![m[1], m[0]], false),
        (None, vec![m[0], m[0]], false),
        (None, (0..17).map(|i| OwnerCommit([i; 32])).collect(), false),
    ] {
        let l = Lock::Allowance(Allowance {
            expires_at_ms,
            payees,
            ..base.clone()
        });
        assert_eq!(l.check(&me).is_ok(), ok, "{l:?}");
    }
    allowance(5, 60_000, 5).check(&me).unwrap();
    for bad in [
        allowance(0, 60_000, 0),
        allowance(5, 59_999, 0),
        allowance(5, 60_000, 6),
    ] {
        assert!(bad.check(&me).is_err());
    }
}

#[test]
fn votes_and_evidence() {
    let k = val(1);
    let (b1, b2) = (BlockHash([1; 32]), BlockHash([2; 32]));
    let vote = |kind, round, block, pol| Vote::sign(&k, &NET, kind, 5, round, block, pol);
    let a = vote(VoteKind::Precommit, 0, Some(b1), None).unwrap();
    a.verify(&NET, k.public()).unwrap();
    assert!(a.verify(&GenesisHash([8; 32]), k.public()).is_err());
    assert!(a.verify(&NET, key(2).public()).is_err());
    let mut relabelled = a.clone();
    relabelled.kind = VoteKind::Prevote;
    assert!(relabelled.verify(&NET, k.public()).is_err());
    assert_eq!(Vote::from_bytes(&a.to_bytes()).unwrap(), a);

    let b = vote(VoteKind::Precommit, 0, Some(b2), None).unwrap();
    let nil = vote(VoteKind::Precommit, 0, None, None).unwrap();
    Vote::check_conflict(&a, &b).unwrap();
    Vote::check_conflict(&nil, &a).unwrap();
    assert!(Vote::check_conflict(&b, &a).is_err(), "one order only");
    assert!(Vote::check_conflict(&a, &a).is_err());
    // Never evidence: another round, or another kind of message.
    let later = vote(VoteKind::Precommit, 1, Some(b2), None).unwrap();
    let prevote = vote(VoteKind::Prevote, 0, Some(b2), None).unwrap();
    assert!(Vote::check_conflict(&a, &later).is_err());
    assert!(Vote::check_conflict(&a, &prevote).is_err());

    vote(VoteKind::Proposal, 3, Some(b1), Some(2)).unwrap();
    assert!(vote(VoteKind::Proposal, 3, Some(b1), Some(3)).is_err());
    assert!(vote(VoteKind::Proposal, 3, None, None).is_err());
    assert!(vote(VoteKind::Prevote, 3, Some(b1), Some(2)).is_err());
}

#[test]
fn commits_count_each_validator_once() {
    let keys: Vec<KeyPair> = (1..=4).map(val).collect();
    let b = BlockHash([1; 32]);
    let v = |k: &KeyPair| Vote::sign(k, &NET, VoteKind::Precommit, 5, 1, Some(b), None).unwrap();
    let commit = Commit::from_votes(5, 1, b, keys.iter().map(v)).unwrap();
    let known = |c: &OwnerCommit| keys.iter().map(KeyPair::public).find(|k| k.commit() == *c);
    assert_eq!(commit.verify_signatures(&NET, known), Ok(4));
    assert_eq!(Commit::from_bytes(&commit.to_bytes()).unwrap(), commit);
    assert!(Commit::from_votes(5, 1, b, [v(&keys[0]), v(&keys[0])]).is_err());
    let mut twice = commit.clone();
    twice.sigs[1] = twice.sigs[0].clone();
    assert!(Commit::from_bytes(&twice.to_bytes()).is_err());
    assert!(twice.verify_signatures(&NET, known).is_err());
    let mut other = commit.clone();
    other.block = BlockHash([2; 32]);
    assert!(other.verify_signatures(&NET, known).is_err());
    assert!(commit.verify_signatures(&NET, |_| None).is_err());
}

#[test]
fn a_block_whose_body_was_changed_does_not_decode() {
    let txs = vec![transfer()];
    let header = BlockHeader {
        genesis: NET,
        height: 1,
        parent: BlockHash::ZERO,
        time_ms: 1,
        proposer: val(1).commit(),
        body: Block::body_hash(&None, &txs),
        tx_root: Block::tx_root(&txs),
        state_root: Hash32::ZERO,
        next_validators: Hash32::ZERO,
        reveal: Hash32([4; 32]),
        outside: None,
    };
    let block = Block {
        header,
        parent_commit: None,
        txs,
    };
    assert_eq!(Block::from_bytes(&block.to_bytes()).unwrap(), block);
    let mut dropped = block.clone();
    dropped.txs.clear();
    assert!(Block::from_bytes(&dropped.to_bytes()).is_err());
    let mut bytes = block.to_bytes();
    let last = bytes.len() - 1;
    bytes[last] ^= 1; // a signature byte, not covered by any tx id
    assert!(Block::from_bytes(&bytes).is_err());
    let mut late = block.clone();
    late.header.height = 2;
    assert!(late.check_shape().is_err());
}

#[test]
fn merkle_roots_tell_similar_lists_apart() {
    let (a, b, c) = ([1; 32], [2; 32], [3; 32]);
    let lists: Vec<Vec<[u8; 32]>> = vec![
        vec![],
        vec![[0; 32]],
        vec![a],
        vec![a, a],
        vec![a, b],
        vec![b, a],
        vec![a, b, c],
        vec![a, b, c, c],
    ];
    let mut roots: Vec<Hash32> = lists.iter().map(|l| merkle_root("t", l)).collect();
    roots.sort();
    roots.dedup();
    assert_eq!(roots.len(), lists.len());
}

#[test]
fn addresses() {
    let a = key(1).address();
    let text = a.to_string();
    assert!(text.starts_with("bhr1"));
    assert_eq!(text.parse::<Address>().unwrap(), a);
    assert_eq!(text.to_uppercase().parse::<Address>().unwrap(), a);
    for i in 4..text.len() {
        let mut t = text.clone().into_bytes();
        t[i] = if t[i] == b'q' { b'p' } else { b'q' };
        assert!(String::from_utf8(t).unwrap().parse::<Address>().is_err());
    }
    let mut mixed = text.clone();
    mixed.replace_range(0..1, "B");
    for bad in [
        "",
        "bhr1",
        "नमस्ते",
        &mixed,
        &text.replace("bhr", "bc"),
        &"q".repeat(5000),
    ] {
        assert!(bad.parse::<Address>().is_err());
    }
}

#[test]
fn amounts() {
    for (text, micro) in [
        ("0", 0),
        ("1.5", 1_500_000),
        ("0.000001", 1),
        ("369000000", SUPPLY_CAP_MICRO),
    ] {
        assert_eq!(text.parse::<Amount>().unwrap(), amt(micro));
        assert_eq!(amt(micro).to_string(), text);
    }
    assert_eq!("007.10".parse::<Amount>().unwrap().to_string(), "7.1");
    for bad in [
        "",
        ".",
        "1.",
        ".5",
        "-1",
        "+1",
        "1e3",
        "1,5",
        " 1",
        "1.0000001",
        "369000000.000001",
        "99999999999999999999",
        "१",
    ] {
        assert!(bad.parse::<Amount>().is_err(), "{bad:?}");
    }
    assert!(Amount::CAP.checked_add(amt(1)).is_err());
    assert!(Amount::ZERO.checked_sub(amt(1)).is_err());
    assert_eq!(amt(10).mul_div(1, 3).unwrap(), amt(3));
    assert!(amt(10).mul_div(1, 0).is_err());
    assert!(Amount::CAP.mul_div(u64::MAX, 1).is_err());
}

#[test]
fn hex_ids_never_panic() {
    assert!("ab".repeat(32).parse::<Hash32>().is_ok());
    for bad in [
        "",
        "+f",
        "AB",
        &"नम".repeat(16),
        &"+f".repeat(32),
        &"a".repeat(63),
    ] {
        assert!(bad.parse::<Hash32>().is_err());
    }
}

#[test]
fn secrets_do_not_print() {
    let m = Mnemonic::from_entropy(&[5; 32]).unwrap();
    let word = m.phrase().split(' ').next().unwrap().to_string();
    assert!(!format!("{m:?}").contains(&word));
    assert!(format!("{:?}", key(1)).contains("hidden"));
    let claim = Unlock::Claim {
        preimage: vec![7; 32],
    };
    assert_eq!(format!("{claim:?}"), "Claim(preimage hidden)");
    assert_eq!(sha3_256(b""), sha3_256(&[]));
}

#[test]
fn one_phrase_gives_unrelated_keys() {
    let m = Mnemonic::from_entropy(&[5; 32]).unwrap();
    let k = |p, r, i| KeyPair::from_mnemonic(&m, p, r, i).unwrap().commit();
    let all = [
        k("", KeyRole::Wallet, 0),
        k("", KeyRole::Wallet, 1),
        k("", KeyRole::Validator, 0),
        k("extra", KeyRole::Wallet, 0),
    ];
    for (i, a) in all.iter().enumerate() {
        assert!(!all[i + 1..].contains(a));
    }
    let again = Mnemonic::parse(&format!("  {}\n", m.phrase().to_uppercase())).unwrap();
    let k2 = KeyPair::from_mnemonic(&again, "", KeyRole::Wallet, 0).unwrap();
    assert_eq!(k2.commit(), all[0]);
}

#[test]
fn merkle_paths_prove_exactly_one_position() {
    for count in 1..=9usize {
        let leaves: Vec<[u8; 32]> = (0..count).map(|i| [i as u8 / 2; 32]).collect();
        let root = merkle_root("t", &leaves);
        for i in 0..count {
            let path = merkle_path(&leaves, i).unwrap();
            let from = |c: usize, i: usize, p: &[Hash32]| {
                merkle_root_from_path("t", c as u64, i as u64, &leaves[0], p)
            };
            let good =
                merkle_root_from_path("t", count as u64, i as u64, &leaves[i], &path).unwrap();
            assert_eq!(good, root);
            // Another count, a longer path or a node passed as a leaf.
            for other in (1..12).filter(|c| *c != count && i < *c) {
                assert_ne!(from(other, i, &path), Ok(root));
            }
            let mut long = path.clone();
            long.push(Hash32::ZERO);
            assert!(from(count, i, &long).is_err());
            assert!(from(count, count, &path).is_err());
        }
        assert!(merkle_path(&leaves, count).is_err());
    }
}

#[test]
fn body_pieces() {
    for len in [1usize, 1023, 1024, 1025, 5000] {
        let body: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let root = body_root(&body);
        let count = BodyProof::chunk_count(len as u64);
        for i in 0..count {
            let p = BodyProof::build(&body, i).unwrap();
            p.verify(&root).unwrap();
            assert_eq!(BodyProof::from_bytes(&p.to_bytes()).unwrap(), p);
            let bad: Vec<fn(&mut BodyProof)> = vec![
                |p| p.chunk[0] ^= 1,
                |p| p.body_len += 1,
                |p| p.body_len += 1024,
                |p| p.index += 1,
                |p| p.index = u64::MAX,
                |p| p.path.push(Hash32::ZERO),
                |p| {
                    p.chunk.pop();
                },
            ];
            for edit in bad {
                let mut q = p.clone();
                edit(&mut q);
                assert!(q.verify(&root).is_err());
            }
        }
        assert!(BodyProof::build(&body, count).is_err());
    }
    // The largest block's proof fits into a duty answer.
    let body = vec![1u8; MAX_BLOCK_BYTES];
    let p = BodyProof::build(&body, 4095).unwrap();
    assert!(p.to_bytes().len() <= MAX_DUTY_ANSWER_BYTES);
    p.verify(&body_root(&body)).unwrap();
}

#[test]
fn duty_answers_are_bounded() {
    let duty = |n| Payload::DutyAnswer {
        stake: Hash32([1; 32]),
        epoch: 1,
        answer: vec![7; n],
    };
    let full = duty(MAX_DUTY_ANSWER_BYTES);
    assert_eq!(Payload::from_bytes(&full.to_bytes()).unwrap(), full);
    assert!(Payload::from_bytes(&duty(MAX_DUTY_ANSWER_BYTES + 1).to_bytes()).is_err());
    let mut tx = transfer();
    tx.payload = duty(0);
    assert!(tx.check_shape(&NET).is_err());
}

#[test]
fn evidence_has_one_form() {
    let k = val(1);
    let vote = |b| Vote::sign(&k, &NET, VoteKind::Prevote, 5, 0, b, None).unwrap();
    let (a, b) = (
        vote(Some(BlockHash([1; 32]))),
        vote(Some(BlockHash([2; 32]))),
    );
    let tx = |p| Tx::new(NET, p, vec![], vec![], Amount::ZERO, 0);
    let one = tx(Payload::evidence(a.clone(), b.clone()).unwrap());
    let two = tx(Payload::evidence(b.clone(), a.clone()).unwrap());
    assert_eq!(one.to_bytes(), two.to_bytes());
    one.check(&NET).unwrap();
    assert_eq!(Tx::from_bytes(&one.to_bytes()).unwrap(), one);
    assert!(Payload::evidence(a.clone(), a.clone()).is_err());
    let wrong_order = tx(Payload::Evidence(Box::new((b.clone(), a.clone()))));
    assert!(wrong_order.check(&NET).is_err());

    let edits: Vec<fn(&mut Tx)> = vec![
        |t| t.inputs.push(input(1)),
        |t| t.outputs.push(pay(OwnerCommit([1; 32]), 1)),
        |t| t.fee = amt(MIN_FEE_MICRO),
        |t| t.valid_until_ms = 1,
        |t| t.sign(&key(3)).unwrap(),
    ];
    for edit in edits {
        let mut t = one.clone();
        edit(&mut t);
        assert!(t.check(&NET).is_err());
    }
    Vote::verify_conflict(&a, &b, &NET, k.public()).unwrap();
    let mut forged = b.clone();
    forged.sig = a.sig.clone();
    assert!(Vote::verify_conflict(&a, &forged, &NET, k.public()).is_err());
    assert!(Vote::verify_conflict(&a, &b, &GenesisHash::ZERO, k.public()).is_err());
    // A third conflicting vote is the same offence.
    assert_eq!(a.offence_id(), vote(None).offence_id());
    let precommit = Vote::sign(&k, &NET, VoteKind::Precommit, 5, 0, None, None).unwrap();
    assert_ne!(a.offence_id(), precommit.offence_id());
}

/// Leaf by leaf gives the same root as all at once, for every length, and
/// survives being written down in between.
#[test]
fn a_merkle_frontier_agrees_with_the_tree() {
    use bhram_core::merkle::MerkleFrontier;
    let mut f = MerkleFrontier::default();
    let mut leaves: Vec<[u8; 32]> = Vec::new();
    assert_eq!(f.root("t"), merkle_root("t", &leaves));
    for i in 0..300u64 {
        let leaf = bhram_core::hash::tagged_hash("test", &[&i.to_le_bytes()]);
        leaves.push(leaf);
        f.push(&leaf);
        assert_eq!(f.root("t"), merkle_root("t", &leaves), "{i}");
        assert_eq!(f.count(), i + 1);
        f = MerkleFrontier::from_bytes(&f.to_bytes()).unwrap();
    }
}

/// Parts of eight leaves, each hashed alone, give the same root and paths.
#[test]
fn a_tree_from_parts_is_the_same_tree() {
    use bhram_core::merkle::{merkle_path_above, merkle_root_of_parts, merkle_top};
    for count in 1..70usize {
        let leaves: Vec<[u8; 32]> = (0..count).map(|i| [i as u8; 32]).collect();
        let tops: Vec<[u8; 32]> = leaves.chunks(8).map(merkle_top).collect();
        assert_eq!(
            merkle_root_of_parts("t", count as u64, &tops),
            merkle_root("t", &leaves)
        );
        for at in 0..count {
            let part = leaves.chunks(8).nth(at / 8).unwrap();
            let mut path = merkle_path_above(vec![[0; 32]], 0).unwrap();
            path.extend(merkle_path(part, at % 8).unwrap());
            path.extend(merkle_path_above(tops.clone(), at / 8).unwrap());
            assert_eq!(path, merkle_path(&leaves, at).unwrap(), "{at} of {count}");
        }
    }
}
