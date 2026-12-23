//! Fixed test vectors. `vectors.json` pins every byte layout and hash
//! other implementations and later versions must reproduce. To change it
//! on purpose: `UPDATE_VECTORS=1 cargo test -p bhram-core --test vectors`,
//! and say in the commit why the protocol changed.
#![cfg(feature = "testnet")]

use bhram_core::hash::{sha3_256, tagged_hash, to_hex};
use bhram_core::merkle::{body_root, merkle_root};
use bhram_core::params::*;
use bhram_core::*;
use serde_json::{json, Value};

const HERE: &str = env!("CARGO_MANIFEST_DIR");

fn hex(b: impl AsRef<[u8]>) -> String {
    to_hex(b.as_ref())
}

#[test]
fn bip39_official() {
    let text = std::fs::read_to_string(format!("{HERE}/tests/bip39-official.json")).unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    let all = file["vectors"].as_array().unwrap();
    assert_eq!(all.len(), 8);
    for v in all {
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        let entropy = hash::from_hex(&s("entropy"), 32).unwrap();
        let m = Mnemonic::from_entropy(&entropy.try_into().unwrap()).unwrap();
        assert_eq!(*m.phrase(), s("mnemonic"));
        assert_eq!(hex(*m.seed("TREZOR")), s("seed"));
        assert_eq!(
            *Mnemonic::parse(&s("mnemonic")).unwrap().phrase(),
            s("mnemonic")
        );
    }
}

#[test]
fn bad_phrases() {
    let good = Mnemonic::from_entropy(&[0; 32])
        .unwrap()
        .phrase()
        .to_string();
    let short = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon \
                 abandon about";
    for bad in [
        "",
        short, // valid BIP39, but 12 words
        &good.replace("art", "abandon"),
        &good.replace("art", "bhram"),
        &format!("{good} art"),
        &"abandon ".repeat(5_000),
    ] {
        assert!(Mnemonic::parse(bad).is_err());
    }
}

fn build() -> Value {
    let net = GenesisHash(tagged_hash("example-genesis", &[]));
    let phrase = Mnemonic::from_entropy(&[0; 32]).unwrap();
    let k = |role, i| KeyPair::from_mnemonic(&phrase, "", role, i).unwrap();
    let (a, b, v, v1) = (
        k(KeyRole::Wallet, 0),
        k(KeyRole::Wallet, 1),
        k(KeyRole::Validator, 0),
        k(KeyRole::Validator, 1),
    );
    let v_chain = v.leader_chain(0, 1);
    let spare = BackupKeyPair::from_mnemonic(&phrase, "", KeyRole::Wallet, 0).unwrap();
    let amt = |m| Amount::from_micro(m).unwrap();
    let id = |n| Hash32([n; 32]);
    let keys = |name: &str, k: &KeyPair| {
        json!({
            "name": name,
            "ed25519": hex(k.public().ed25519()),
            "ml_dsa_sha3": hex(sha3_256(k.public().ml_dsa())),
            "backup_hash": k.public().backup().to_string(),
            "owner_commit": k.commit().to_string(),
            "address": k.address().to_string(),
        })
    };
    let mut members = vec![a.commit(), b.commit()];
    members.sort();
    let locks = [
        (
            "timelock",
            a.commit(),
            Lock::Timelock {
                unlock_at_ms: 1_800_000_000_000,
            },
        ),
        (
            "hashlock",
            b.commit(),
            Lock::Hashlock {
                hash: sha3_256(b"open sesame, 32 bytes, no less.."),
                refund_to: a.commit(),
                refund_at_ms: 1_800_000_000_000,
            },
        ),
        (
            "multi_key",
            Lock::multi_key_owner(2, &members),
            Lock::MultiKey {
                threshold: 2,
                members,
            },
        ),
        (
            "allowance",
            a.commit(),
            Lock::Allowance(Allowance {
                spender: b.commit(),
                limit: amt(5_000_000),
                period_ms: 86_400_000,
                start_ms: 1_800_000_000_000,
                expires_at_ms: Some(1_900_000_000_000),
                payees: vec![v.commit()],
                revocable: true,
                period: 0,
                spent: Amount::ZERO,
            }),
        ),
    ];
    for (_, owner, lock) in &locks {
        lock.check(owner).unwrap();
    }
    let block = |n| Some(BlockHash([n; 32]));
    let vote = |b| Vote::sign(&v, &net, VoteKind::Precommit, 8, 0, b, None).unwrap();
    let (vote1, vote2) = (vote(block(1)), vote(block(2)));
    let old_body: Vec<u8> = (0..5_000).map(|i| (i % 251) as u8).collect();
    let proof = BodyProof::build(&old_body, 3).unwrap();
    let to_b = |lock| TxOut {
        value: amt(1_500_000),
        owner: b.commit(),
        lock,
    };
    let input = |unlock| TxIn {
        note: NoteId::genesis(0),
        unlock,
    };

    let cases: Vec<(&str, Payload, Vec<&KeyPair>)> = vec![
        ("transfer", Payload::Transfer, vec![&a]),
        (
            "faucet",
            Payload::Faucet {
                to: a.commit(),
                amount: amt(7),
                nonce: 3,
            },
            vec![&a],
        ),
        (
            "bond",
            Payload::Bond {
                validator: v.commit(),
                owner: a.commit(),
                amount: amt(9),
                chain: *v_chain.public(),
            },
            vec![&a, &v],
        ),
        (
            "unbond",
            Payload::Unbond {
                validator: v.commit(),
                amount: amt(9),
            },
            vec![&a],
        ),
        ("withdraw", Payload::Withdraw { id: id(4) }, vec![&a]),
        (
            "rotate_key",
            Payload::RotateKey {
                validator: v.commit(),
                new_validator: v1.commit(),
                chain: LeaderChain {
                    number: 0,
                    first_height: 1_000,
                    end: Hash32([7; 32]),
                },
            },
            vec![&a, &v1],
        ),
        (
            "evidence",
            Payload::evidence(vote2.clone(), vote1.clone()).unwrap(),
            vec![],
        ),
        (
            "duty_answer",
            Payload::DutyAnswer {
                stake: id(5),
                epoch: 6,
                answer: vec![7; 700],
            },
            vec![&a],
        ),
        (
            "stake",
            Payload::Stake {
                owner: a.commit(),
                amount: amt(9),
            },
            vec![&a],
        ),
        (
            "duty_key",
            Payload::DutyKey {
                stake: id(5),
                key: b.commit(),
            },
            vec![&a],
        ),
        ("unstake", Payload::Unstake { id: id(5) }, vec![&a]),
        (
            "cancel_recovery",
            Payload::CancelRecovery { owner: a.commit() },
            vec![&a],
        ),
        (
            "module",
            Payload::Module {
                kind: 32,
                body: vec![1, 2, 3],
            },
            vec![&a],
        ),
        (
            "module_unsigned",
            Payload::Module {
                kind: 63,
                body: vec![],
            },
            vec![],
        ),
    ];
    let mut txs = Vec::new();
    let mut first = None;
    for (name, payload, signers) in cases {
        let empty = matches!(payload, Payload::Faucet { .. } | Payload::Evidence(_) | Payload::DutyAnswer { .. });
        let mut tx = if empty {
            Tx::new(net, payload, vec![], vec![], Amount::ZERO, 0)
        } else {
            Tx::new(
                net,
                payload,
                vec![input(Unlock::Key)],
                vec![to_b(None)],
                amt(MIN_FEE_MICRO),
                99,
            )
        };
        let unsigned = tx.to_bytes();
        for k in signers {
            tx.sign(k).unwrap();
        }
        tx.check(&net).unwrap();
        let bytes = tx.to_bytes();
        assert_eq!(Tx::from_bytes(&bytes).unwrap(), tx);
        txs.push(json!({
            "name": name,
            "kind": tx.kind().number(),
            "unsigned": hex(unsigned),
            "id": tx.hash().to_string(),
            "bytes": bytes.len(),
            "bytes_sha3": hex(sha3_256(&bytes)),
            "full_hash": hex(tx.full_hash()),
        }));
        first.get_or_insert(tx);
    }
    let first = first.unwrap();
    let mut recovery = Tx::recover(
        net,
        a.public().normal_hash(),
        &spare,
        b.commit(),
        vec![input(Unlock::Key)],
        amt(5),
        amt(MIN_FEE_MICRO),
        99,
    )
    .unwrap();
    recovery.sign(&b).unwrap();
    recovery.check(&net).unwrap();
    let recovery_bytes = recovery.to_bytes();
    assert_eq!(Tx::from_bytes(&recovery_bytes).unwrap(), recovery);
    let commit = Commit::from_votes(1, 0, BlockHash([1; 32]), {
        [Vote::sign(&v, &net, VoteKind::Precommit, 1, 0, block(1), None).unwrap()]
    })
    .unwrap();
    let (kept, sigs) = commit.split();
    let parent_commit = Some(kept);
    let txs_in_block = vec![first.clone(), recovery.clone()];
    let header = BlockHeader {
        genesis: net,
        height: 2,
        parent: BlockHash([1; 32]),
        time_ms: 1_800_000_000_000,
        proposer: v.commit(),
        body: Block::body_hash(&parent_commit, &txs_in_block),
        tx_root: Block::tx_root(&txs_in_block),
        state_root: id(2),
        next_validators: id(3),
        reveal: v_chain.reveal(2).unwrap(),
        outside: Some(OutsideValue {
            source: 1,
            round: 7,
            value: id(4),
        }),
    };
    let whole = Block {
        header: header.clone(),
        parent_commit,
        txs: txs_in_block,
    };
    assert_eq!(Block::from_bytes(&whole.to_bytes()).unwrap(), whole);
    assert_eq!(whole.check_parent_sigs(&sigs).unwrap(), commit);
    let tx_proof = whole.prove_tx(1).unwrap();

    json!({
        "about": "Generated by tests/vectors.rs. Hex is lowercase; integers are little-endian.",
        "network_id": NETWORK_ID,
        "tagged_hash": [
            { "tag": "example", "parts": ["", "6162"],
              "hash": hex(tagged_hash("example", &[b"", b"ab"])) },
            { "tag": "example", "parts": ["61", "62"],
              "hash": hex(tagged_hash("example", &[b"a", b"b"])) },
        ],
        "keys": {
            "mnemonic": phrase.phrase().to_string(),
            "list": [keys("wallet 0", &a), keys("wallet 1", &b), keys("validator 0", &v)],
        },
        "signature": {
            "by": "wallet 0", "purpose": "transaction", "digest": hex([9; 32]),
            "type_then_ed25519_then_ml_dsa_87": hex(a.sign(SigPurpose::Transaction, &[9; 32]).unwrap().to_bytes()),
        },
        "leader_chain": {
            "by": "validator 0", "number": 0, "first_height": 1,
            "end": v_chain.public().end.to_string(),
            "height_1": v_chain.reveal(1).unwrap().to_string(),
            "height_2": v_chain.reveal(2).unwrap().to_string(),
            "height_1025": v_chain.reveal(1025).unwrap().to_string(),
        },
        "canaries": CanaryScheme::ALL.iter().map(|s| {
            let c = Canary { scheme: *s, index: 0 };
            json!({ "scheme": *s as u8, "index": 0, "public_sha3": hex(sha3_256(&c.public_key().unwrap())) })
        }).collect::<Vec<_>>(),
        "locks": locks.iter().map(|(name, owner, lock)| json!({
            "name": name, "owner": Address(*owner).to_string(), "bytes": hex(lock.to_bytes()),
        })).collect::<Vec<_>>(),
        "unlocks": [
            { "name": "key", "bytes": hex(Unlock::Key.to_bytes()) },
            { "name": "claim", "bytes": hex(Unlock::Claim { preimage: b"open sesame, 32 bytes, no less..".to_vec() }.to_bytes()) },
            { "name": "refund", "bytes": hex(Unlock::Refund.to_bytes()) },
            { "name": "draw", "bytes": hex(Unlock::Draw.to_bytes()) },
        ],
        "note_ids": {
            "genesis 0": NoteId::genesis(0).to_string(),
            "transfer output 0": first.output_notes()[0].id.to_string(),
        },
        "transactions": txs,
        "backup": {
            "of": "wallet 0", "public": hex(spare.public().to_bytes()),
            "hash": spare.public().hash().to_string(),
            "normal_hash": a.public().normal_hash().to_string(),
        },
        "recovery": {
            "of": "wallet 0", "to": "wallet 1",
            "id": recovery.hash().to_string(),
            "bytes": recovery_bytes.len(),
            "bytes_sha3": hex(sha3_256(&recovery_bytes)),
        },
        "merkle_root": (0..6u8).map(|n| {
            let leaves: Vec<[u8; 32]> = (0..n).map(|i| [i; 32]).collect();
            merkle_root("example", &leaves).to_string()
        }).collect::<Vec<_>>(),
        "body": {
            "rule": "5000 bytes, byte i is i mod 251",
            "root": body_root(&old_body).to_string(),
            "proof_of_piece_3": hex(proof.to_bytes()),
        },
        "vote": {
            "kind": "precommit", "height": 8, "round": 0, "block": hex([1; 32]),
            "bytes_sha3": hex(sha3_256(&vote1.to_bytes())),
            "offence_id": vote1.offence_id().to_string(),
        },
        "block": {
            "header": hex(header.to_bytes()),
            "parent_commit": hex(whole.parent_commit.as_ref().unwrap().to_bytes()),
            "parent_sigs_sha3": hex(sha3_256(&sigs.to_bytes())),
            "tx_root": header.tx_root.to_string(),
            "proof_of_tx_1": hex(tx_proof.to_bytes()),
            "id": header.hash().to_string(),
            "bytes_sha3": hex(sha3_256(&whole.to_bytes())),
        },
    })
}

#[test]
fn layouts_and_hashes_have_not_changed() {
    let path = format!("{HERE}/tests/vectors.json");
    let now = serde_json::to_string_pretty(&build()).unwrap() + "\n";
    if std::env::var_os("UPDATE_VECTORS").is_some() {
        std::fs::write(&path, &now).unwrap();
    }
    let pinned = std::fs::read_to_string(&path).unwrap();
    // Not assert_eq: the two texts are long.
    let differs = pinned.lines().zip(now.lines()).find(|(p, n)| p != n);
    assert_eq!(differs, None);
    assert_eq!(pinned.len(), now.len());
}
