//! Blocks without their parent's signatures, and proofs of one payment.
use bhram_core::*;

const NET: GenesisHash = GenesisHash([7; 32]);

fn val(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Validator).unwrap()
}
fn commit(block: BlockHash, by: &[KeyPair]) -> Commit {
    let vote = |k| Vote::sign(k, &NET, VoteKind::Precommit, 4, 1, Some(block), None).unwrap();
    Commit::from_votes(4, 1, block, by.iter().map(vote)).unwrap()
}
fn module(n: u32) -> Tx {
    let payload = Payload::Module {
        kind: 32,
        body: n.to_le_bytes().to_vec(),
    };
    Tx::new(NET, payload, vec![], vec![], Amount::ZERO, 0)
}
fn block(parent_commit: ParentCommit, txs: Vec<Tx>) -> Block {
    let parent_commit = Some(parent_commit);
    let header = BlockHeader {
        genesis: NET,
        height: 5,
        parent: BlockHash([1; 32]),
        time_ms: 1,
        proposer: val(1).commit(),
        body: Block::body_hash(&parent_commit, &None, &txs),
        tx_root: Block::tx_root(&txs),
        state_root: Hash32::ZERO,
        next_validators: Hash32::ZERO,
        reveal: Hash32([4; 32]),
    };
    Block {
        header,
        parent_commit,
        record: None,
        txs,
    }
}

#[test]
fn parent_signatures_live_beside_the_block() {
    let keys: Vec<KeyPair> = (1..=4).map(val).collect();
    let full = commit(BlockHash([1; 32]), &keys);
    let (kept, sigs) = full.split();
    let b = block(kept.clone(), vec![module(1)]);
    assert_eq!(Block::from_bytes(&b.to_bytes()).unwrap(), b);
    assert!(b.to_bytes().len() < 1_000, "signatures are in the block");
    let back = b.check_parent_sigs(&CommitSigs::from_bytes(&sigs.to_bytes()).unwrap());
    assert_eq!(back.unwrap(), full);

    // Only the exact signatures, all of them, in order.
    let mut fewer = sigs.clone();
    fewer.0.pop();
    let mut swapped = sigs.clone();
    swapped.0.swap(0, 1);
    let (_, others) = commit(BlockHash([2; 32]), &keys).split();
    for bad in [fewer.clone(), swapped, others, CommitSigs(vec![])] {
        assert!(b.check_parent_sigs(&bad).is_err());
    }
    // Even when the hash matches, the count must.
    let mut lying = kept.clone();
    lying.sigs = fewer.hash();
    assert!(block(lying, vec![]).check_parent_sigs(&fewer).is_err());

    let mut doubled = kept;
    doubled.signers[1] = doubled.signers[0];
    assert!(ParentCommit::from_bytes(&doubled.to_bytes()).is_err());
}

#[test]
fn a_payment_is_proved_from_the_header_alone() {
    let (kept, _) = commit(BlockHash([1; 32]), &[val(1)]).split();
    for n in [1u32, 2, 5, 8] {
        let b = block(kept.clone(), (0..n).map(module).collect());
        for i in 0..n {
            let p = b.prove_tx(i).unwrap();
            assert_eq!(TxProof::from_bytes(&p.to_bytes()).unwrap(), p);
            p.verify(&b.header.tx_root, &module(i).hash()).unwrap();
            assert!(p.verify(&b.header.tx_root, &module(i + 1).hash()).is_err());
            let mut moved = p.clone();
            moved.index = (i + 1) % n;
            let r = moved.verify(&b.header.tx_root, &module(i).hash());
            assert_eq!(r.is_ok(), n == 1);
        }
        assert!(b.prove_tx(n).is_err());
    }
}

#[test]
fn a_header_with_another_tx_root_does_not_decode() {
    let (kept, _) = commit(BlockHash([1; 32]), &[val(1)]).split();
    let mut b = block(kept, vec![module(1), module(2)]);
    b.header.tx_root = Block::tx_root(&[module(1)]);
    assert!(Block::from_bytes(&b.to_bytes()).is_err());
}

#[test]
fn a_record_is_part_of_the_block_id() {
    let (kept, _) = commit(BlockHash([1; 32]), &[val(1)]).split();
    let mut b = block(kept, vec![]);
    let mut ids = vec![b.hash()];
    for (epoch, who, reports, body) in [(1, 1, 0, 0), (2, 1, 0, 0), (1, 2, 0, 0), (1, 1, 1, 0), (1, 1, 0, 1)] {
        b.record = Some(RecordNote {
            epoch,
            reporters: vec![OwnerCommit([who; 32])],
            reports: Hash32([reports; 32]),
            body: Hash32([body; 32]),
        });
        assert!(Block::from_bytes(&b.to_bytes()).is_err(), "the header must name it");
        b.header.body = Block::body_hash(&b.parent_commit, &b.record, &b.txs);
        assert_eq!(Block::from_bytes(&b.to_bytes()).unwrap(), b);
        assert!(!ids.contains(&b.hash()));
        ids.push(b.hash());
    }
}

#[test]
fn a_module_proof_stands_beside_the_id_and_can_be_dropped() {
    let mut tx = module(1);
    let id = tx.hash();
    let bare = tx.full_hash();
    tx.proof = ModuleProof::Raw(vec![5; 1000]);
    tx.check(&NET).unwrap();
    assert_eq!(tx.hash(), id);
    assert_ne!(tx.full_hash(), bare);
    assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
    let mut other = tx.clone();
    other.proof = ModuleProof::Raw(vec![6; 1000]);
    assert_eq!(other.hash(), id);
    assert_ne!(other.full_hash(), tx.full_hash());

    // The block keeps its id, header and body when the proof is dropped.
    let (kept, _) = commit(BlockHash([1; 32]), &[val(1)]).split();
    let b = block(kept, vec![tx.clone(), module(2)]);
    assert_eq!(Block::from_bytes(&b.to_bytes()).unwrap(), b);
    let pruned = b.pruned();
    assert!(pruned.to_bytes().len() + 900 < b.to_bytes().len());
    let back = Block::from_bytes(&pruned.to_bytes()).unwrap();
    assert_eq!(back.hash(), b.hash());
    assert_eq!(back.txs[0].full_hash(), tx.full_hash());
    assert_eq!(
        back.txs[0].proof,
        ModuleProof::Pruned(tx.proof.commitment().unwrap())
    );
    // But a pruned transaction is never checked as new.
    assert!(back.txs[0].check(&NET).is_err());
    // A changed proof changes the body.
    let mut swapped = b.clone();
    swapped.txs[0].proof = ModuleProof::Raw(vec![6; 1000]);
    assert!(Block::from_bytes(&swapped.to_bytes()).is_err());
}

#[test]
fn a_proof_has_one_encoding_and_only_modules_carry_one() {
    let mut tx = module(1);
    tx.proof = ModuleProof::Raw(vec![]);
    assert!(Tx::from_bytes(&tx.to_bytes()).is_err());
    let most = bhram_core::params::MAX_MODULE_PROOF_BYTES;
    tx.proof = ModuleProof::Raw(vec![1; most]);
    assert_eq!(Tx::from_bytes(&tx.to_bytes()).unwrap(), tx);
    tx.proof = ModuleProof::Raw(vec![1; most + 1]);
    assert!(Tx::from_bytes(&tx.to_bytes()).is_err());
    let none = module(1).to_bytes();
    assert_eq!(*none.last().unwrap(), 0);
    let mut bad = none.clone();
    *bad.last_mut().unwrap() = 3;
    assert!(Tx::from_bytes(&bad).is_err());
    let v = val(9);
    let payload = Payload::EmergencyVote {
        validator: v.commit(),
        at_ms: 1,
    };
    let mut vote = Tx::new(NET, payload, vec![], vec![], Amount::ZERO, 0);
    vote.sign(&v).unwrap();
    vote.check(&NET).unwrap();
    vote.proof = ModuleProof::Raw(vec![1]);
    assert!(vote.check(&NET).is_err());
}
