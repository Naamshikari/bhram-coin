//! Everything of the base layer that is read from outside bytes.
//! Used by `hostile_bytes.rs` and by `fuzz/fuzz_targets/core.rs`.
use bhram_core::hash::from_hex;
use bhram_core::*;
use bhram_hostile::{canonical, Reader};

pub const NET: GenesisHash = GenesisHash([7; 32]);

fn wallet(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap()
}
fn amt(n: u64) -> Amount {
    Amount::from_micro(n).unwrap()
}
fn list<T: Encode>(v: &[T]) -> Vec<Vec<u8>> {
    v.iter().map(Encode::to_bytes).collect()
}

fn locks(a: OwnerCommit, b: OwnerCommit) -> Vec<Lock> {
    let mut members = vec![a, b];
    members.sort();
    vec![
        Lock::Timelock { unlock_at_ms: 9 },
        Lock::Hashlock { hash: [4; 32], refund_to: a, refund_at_ms: 5 },
        Lock::MultiKey { threshold: 2, members: members.clone() },
        Lock::Allowance(Allowance {
            spender: b,
            limit: amt(50),
            period_ms: 86_400_000,
            start_ms: 1,
            expires_at_ms: Some(1 << 40),
            payees: members,
            revocable: true,
            period: 0,
            spent: amt(3),
        }),
    ]
}

/// One transaction of every kind that this crate can build, signed where
/// that is cheap.
fn transactions(votes: &[Vote]) -> Vec<Tx> {
    let (a, b) = (wallet(1), wallet(2));
    let (x, y) = (a.commit(), b.commit());
    let chain = LeaderChain { number: 1, first_height: 2, end: Hash32([3; 32]) };
    let mut evidence = votes[1..3].to_vec();
    evidence.sort_by_key(|v| v.block);
    let backup = BackupPublic([5; 64]);
    let slow = BackupSig::from_bytes(&[6; 29_792]).unwrap();
    let payloads = vec![
        Payload::Transfer,
        Payload::Bond { chain, validator: y, owner: x, amount: amt(600) },
        Payload::Unbond { validator: y, amount: amt(9) },
        Payload::Withdraw { id: Hash32([1; 32]) },
        Payload::Stake { owner: x, amount: amt(20_000_000) },
        Payload::Unstake { id: Hash32([2; 32]) },
        Payload::RotateKey { chain, validator: y, new_validator: x },
        Payload::DutyAnswer { stake: Hash32([1; 32]), epoch: 4, answer: vec![8; 90] },
        Payload::evidence(evidence[0].clone(), evidence[1].clone()).unwrap(),
        Payload::Module { kind: 40, body: vec![9; 120] },
        Payload::CancelRecovery { owner: x },
        Payload::RegisterChain { validator: y, chain },
        Payload::EmergencyVote { validator: y, at_ms: 77 },
        Payload::CanaryClaim(Box::new(CanaryClaim {
            canary: Canary { scheme: CanaryScheme::ALL[0], index: 3 },
            claimant: x,
            sig: vec![1; 64],
        })),
        Payload::BackupTransfer(Box::new(BackupAuth {
            normal: Hash32([1; 32]),
            backup: backup.clone(),
            sig: slow.clone(),
        })),
        Payload::Recover(Box::new(Recovery {
            normal: Hash32([1; 32]),
            backup,
            new_owner: y,
            sig: slow,
        })),
    ];
    let unlocks = [
        Unlock::Key,
        Unlock::Refund,
        Unlock::Draw,
        Unlock::Claim { preimage: vec![3; 32] },
    ];
    let inputs: Vec<TxIn> = (1u8..)
        .zip(unlocks)
        .map(|(n, unlock)| TxIn { note: NoteId([n; 32]), unlock })
        .collect();
    let mut outputs = vec![TxOut { value: amt(5_000_000), owner: x, lock: None }];
    outputs.extend(locks(x, y).into_iter().map(|l| TxOut {
        value: amt(7),
        owner: y,
        lock: Some(l),
    }));
    let mut all: Vec<Tx> = payloads
        .into_iter()
        .map(|p| Tx::new(NET, p, inputs[..1].to_vec(), outputs[..1].to_vec(), amt(1_000), 0))
        .collect();
    all[0].sign(&a).unwrap();
    all.push(Tx::new(NET, Payload::Transfer, inputs, outputs, amt(1_000), 99));
    let proved = all.iter().position(|t| t.kind() == TxKind::Module(40)).unwrap();
    for proof in [ModuleProof::Raw(vec![6; 400]), ModuleProof::Pruned(Hash32([9; 32]))] {
        let mut t = all[proved].clone();
        t.proof = proof;
        all.push(t);
    }
    all
}

fn block(txs: Vec<Tx>, commit: &Commit) -> Block {
    let kept = Some(commit.split().0);
    let header = BlockHeader {
        genesis: NET,
        height: commit.height + 1,
        parent: commit.block,
        time_ms: 1_800_000_000_000,
        proposer: OwnerCommit([1; 32]),
        body: Block::body_hash(&kept, &txs),
        tx_root: Block::tx_root(&txs),
        state_root: Hash32([2; 32]),
        next_validators: Hash32([3; 32]),
        reveal: Hash32([4; 32]),
        outside: Some(OutsideValue { source: 1, round: 8, value: Hash32([5; 32]) }),
    };
    Block { header, parent_commit: kept, txs }
}

fn read_tx(b: &[u8]) -> bool {
    let Ok(t) = Tx::from_bytes(b) else { return false };
    assert_eq!(t.to_bytes(), b, "a second encoding");
    // Whoever holds a decoded transaction asks these before any check.
    let _ = (t.kind(), t.total_out(), t.output_notes(), t.payload.required_signers());
    let _ = (t.payload.absorbs(), t.signer_commits(), t.full_hash());
    let ok = t.check_shape(&NET);
    if ok.is_err() {
        assert!(t.check(&NET).is_err(), "full check is weaker than the shape");
    } else {
        assert!(t.total_out().is_ok());
        let _ = t.check(&NET);
    }
    let mut dropped = t.clone();
    dropped.proof = t.proof.pruned();
    assert_eq!(dropped.hash(), t.hash());
    assert_eq!(dropped.committed_bytes(), t.committed_bytes());
    true
}
fn read_block(b: &[u8]) -> bool {
    let Ok(x) = Block::from_bytes(b) else { return false };
    assert_eq!(x.to_bytes(), b, "a second encoding");
    x.check_shape().unwrap();
    let small = x.pruned();
    assert_eq!(small.hash(), x.hash());
    small.check_shape().unwrap();
    for i in 0..x.txs.len().min(4) {
        let p = x.prove_tx(i as u32).unwrap();
        p.verify(&x.header.tx_root, &x.txs[i].hash()).unwrap();
    }
    true
}
/// Text goes in as people type it: any bytes, broken UTF-8 replaced.
fn text(read: impl Fn(&str) -> bool + 'static) -> impl Fn(&[u8]) -> bool {
    move |b| read(&String::from_utf8_lossy(b))
}

pub fn readers() -> Vec<Reader> {
    let v = KeyPair::from_seed(&[3; 32], KeyRole::Validator).unwrap();
    let vote = |kind, block, pol| Vote::sign(&v, &NET, kind, 5, 2, block, pol).unwrap();
    let id = |n| Some(BlockHash([n; 32]));
    let votes = vec![
        vote(VoteKind::Proposal, id(1), Some(1)),
        vote(VoteKind::Precommit, id(1), None),
        vote(VoteKind::Precommit, id(2), None),
        vote(VoteKind::Prevote, None, None),
    ];
    let commit = Commit::from_votes(5, 2, BlockHash([1; 32]), [votes[1].clone()]).unwrap();
    let (kept, sigs) = commit.split();
    let txs = transactions(&votes);
    let payloads: Vec<Vec<u8>> = txs.iter().map(|t| t.payload.to_bytes()).collect();
    let blocks = [
        block(vec![], &commit),
        block(txs[..5].to_vec(), &commit),
        block(txs.clone(), &commit),
    ];
    let b = &blocks[1];
    let body = Block::body_bytes(&b.parent_commit, &b.txs);
    let (x, y) = (wallet(1), wallet(2));
    let locks = locks(x.commit(), y.commit());
    let notes: Vec<Note> = locks
        .iter()
        .map(|l| Note {
            id: NoteId([1; 32]),
            value: amt(12),
            owner: x.commit(),
            lock: Some(l.clone()),
        })
        .collect();
    let auth = |k| {
        let t = txs.iter().find(|t| t.kind() == k).unwrap();
        t.payload.to_bytes()[1..].to_vec()
    };
    let words = Mnemonic::from_entropy(&[7; 32]).unwrap().phrase().to_string();
    let owner = x.commit();
    let keys = v.public().clone();

    vec![
        Reader::new("tx", list(&txs), read_tx),
        Reader::new("block", list(&blocks), read_block),
        Reader::new("header", vec![b.header.to_bytes()], canonical!(BlockHeader)),
        Reader::new("vote", list(&votes), move |b| {
            let Ok(x) = Vote::from_bytes(b) else { return false };
            assert_eq!(x.to_bytes(), b);
            let _ = (x.verify(&NET, &keys), x.offence_id());
            true
        }),
        Reader::new("commit", vec![commit.to_bytes()], canonical!(Commit)),
        Reader::new("parent commit", vec![kept.to_bytes()], canonical!(ParentCommit)),
        Reader::new("commit sigs", vec![sigs.to_bytes()], move |b| {
            let Ok(s) = CommitSigs::from_bytes(b) else { return false };
            assert_eq!(s.to_bytes(), b);
            if let Ok(c) = kept.join(&s) {
                assert_eq!(c.split(), (kept.clone(), s));
            }
            true
        }),
        Reader::new("note", list(&notes), canonical!(Note)),
        Reader::new("lock", list(&locks), move |b| {
            let Ok(l) = Lock::from_bytes(b) else { return false };
            assert_eq!(l.to_bytes(), b);
            let _ = l.check(&owner);
            true
        }),
        Reader::new(
            "unlock",
            list(&[Unlock::Key, Unlock::Claim { preimage: vec![1; 20] }]),
            canonical!(Unlock),
        ),
        Reader::new("payload", payloads, canonical!(Payload)),
        Reader::new("module proof", list(&[txs[txs.len() - 2].proof.clone()]), canonical!(ModuleProof)),
        Reader::new("tx proof", vec![b.prove_tx(3).unwrap().to_bytes()], |b| {
            let Ok(p) = TxProof::from_bytes(b) else { return false };
            assert_eq!(p.to_bytes(), b);
            let _ = p.verify(&Hash32::ZERO, &TxHash([1; 32]));
            true
        }),
        Reader::new(
            "body proof",
            (0..3).map(|i| BodyProof::build(&body, i).unwrap().to_bytes()).collect(),
            |b| {
                let Ok(p) = BodyProof::from_bytes(b) else { return false };
                assert_eq!(p.to_bytes(), b);
                let _ = p.verify(&Hash32::ZERO);
                true
            },
        ),
        Reader::new("public keys", list(&[x.public().clone(), v.public().clone()]), |b| {
            let Ok(k) = PublicKeys::from_bytes(b) else { return false };
            assert_eq!(k.to_bytes(), b);
            let _ = (k.commit(), k.normal_hash(), k.has_backup());
            true
        }),
        Reader::new(
            "signature",
            list(&[x.sign(SigPurpose::Transaction, &[1; 32]).unwrap(), votes[0].sig.clone()]),
            canonical!(HybridSig),
        ),
        Reader::new("backup auth", vec![auth(TxKind::BackupTransfer)], canonical!(BackupAuth)),
        Reader::new("recovery", vec![auth(TxKind::Recover)], canonical!(Recovery)),
        Reader::new("canary claim", vec![auth(TxKind::CanaryClaim)], |b| {
            let Ok(c) = CanaryClaim::from_bytes(b) else { return false };
            assert_eq!(c.to_bytes(), b);
            let _ = c.canary.verify(&c.claimant, &c.sig);
            true
        }),
        Reader::new(
            "leader chain",
            list(&[LeaderChain { number: 1, first_height: 2, end: Hash32([3; 32]) }]),
            |b| {
                let Ok(c) = LeaderChain::from_bytes(b) else { return false };
                assert_eq!(c.to_bytes(), b);
                // Any height, any numbers: at most 65,536 hashes.
                for h in [0, 1, c.first_height, c.first_height.saturating_add(9), u64::MAX] {
                    let _ = (c.position(h), c.last_height());
                    let _ = c.verify(&OwnerCommit([1; 32]), &c.start(), h, &Hash32([4; 32]));
                }
                true
            },
        ),
        Reader::new("chain point", list(&[ChainPoint { position: 3, value: Hash32([1; 32]) }]), canonical!(ChainPoint)),
        Reader::new("address", vec![x.address().to_string().into_bytes()], text(|s| {
            let Ok(a) = s.parse::<Address>() else { return false };
            // Bech32 may be written all in capitals; nothing else differs.
            assert_eq!(a.to_string(), s.to_lowercase());
            assert_eq!(a.to_string().parse::<Address>(), Ok(a));
            true
        }))
        .loose(),
        Reader::new(
            "amount",
            ["0", "1", "0.000001", "369000000", "12.5"].map(|s| s.as_bytes().to_vec()).to_vec(),
            text(|s| {
                let Ok(a) = s.parse::<Amount>() else { return false };
                assert!(a.micro() <= params::SUPPLY_CAP_MICRO);
                assert_eq!(a.to_string().parse::<Amount>(), Ok(a));
                true
            }),
        )
        .loose(),
        Reader::new("hex id", vec!["ab".repeat(32).into_bytes()], text(|s| {
            let _ = from_hex(s, 64);
            let Ok(h) = s.parse::<TxHash>() else { return false };
            assert_eq!(h.to_string().parse::<TxHash>(), Ok(h));
            true
        }))
        .loose(),
        Reader::new("24 words", vec![words.into_bytes()], text(|s| {
            let Ok(m) = Mnemonic::parse(s) else { return false };
            assert_eq!(*Mnemonic::parse(&m.phrase()).unwrap().phrase(), *m.phrase());
            true
        }))
        .loose(),
    ]
}
