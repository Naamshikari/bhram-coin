//! What a peer without a key can change in a message it passes on: the
//! signatures of the parent and the raw module proofs stand beside what a
//! block's hash is made of.
use bhram_consensus::wal::MemWal;
use bhram_consensus::wire::{Msg, Sealed};
use bhram_consensus::*;
use bhram_core::params::HEARTBEAT_MS;
use bhram_core::*;
use bhram_ledger::{Genesis, GenesisValidator, Ledger, Parent, Receipt};
use std::sync::Arc;

struct NoTxs;
impl TxSource for NoTxs {
    fn has_any(&self) -> bool {
        false
    }
    fn candidates(&self, _: usize) -> Vec<Tx> {
        vec![]
    }
    fn add(&mut self, _: Tx) {}
    fn refused(&mut self, _: &TxHash) {}
    fn on_final(&mut self, _: &Block, _: &Receipt, _: &Ledger) {}
}
type Follower = Engine<LedgerApp<MemStore, NoTxs>, KeySigner, MemWal>;

/// One validator and its first two blocks.
struct Two {
    genesis: Genesis,
    key: KeyPair,
    blocks: Vec<(Arc<Block>, Commit)>,
}
fn two() -> Two {
    let key = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
    let secret = key.leader_chain(0, 1);
    let genesis = Genesis {
        time_ms: 1_800_000_000_000,
        epoch_ms: 10 * HEARTBEAT_MS,
        validators: vec![GenesisValidator {
            keys: key.public().clone(),
            chain: *secret.public(),
            owner: OwnerCommit([9; 32]),
        }],
        modules: vec![],
        zone: None,
        outside: 0,
    };
    let mut l = Ledger::genesis(&genesis).unwrap();
    let mut t = Two {
        genesis,
        key,
        blocks: vec![],
    };
    for h in 1..=2 {
        let kept = t.blocks.last().map(|(_, c)| c.split().0);
        let time = t.genesis.time_ms + h * HEARTBEAT_MS;
        let reveal = secret.reveal(h).unwrap();
        let me = t.key.commit();
        let (b, _) = l.build_block(time, me, reveal, None, kept, &[]).unwrap();
        let b = b.unwrap();
        l.apply_block(&b, Parent::Proven).unwrap();
        let v = t.vote(VoteKind::Precommit, h, Some(b.hash()));
        let c = Commit::from_votes(h, 0, b.hash(), [v]).unwrap();
        t.blocks.push((Arc::new(b), c));
    }
    t
}
impl Two {
    fn vote(&self, kind: VoteKind, h: u64, block: Option<BlockHash>) -> Vote {
        Vote::sign(&self.key, &self.genesis.hash(), kind, h, 0, block, None).unwrap()
    }
    fn send(&self, f: &mut Follower, m: Msg) {
        let m = Msg::from_bytes(&m.to_bytes()).unwrap();
        let now = Now {
            mono_ms: 5_000,
            wall_ms: self.genesis.time_ms + 2 * HEARTBEAT_MS,
        };
        f.handle(now, [7; 32], m).unwrap();
    }
    /// The second block as its leader proposed it.
    fn proposal(&self, sigs: CommitSigs) -> Msg {
        let block = (*self.blocks[1].0).clone();
        let v = self.vote(VoteKind::Proposal, 2, Some(block.hash()));
        let sigs = Some(sigs);
        Msg::Proposal(v, Arc::new(Sealed { block, sigs }))
    }
    /// Height of a follower that knows the first block, saw these
    /// proposals and then the votes for the second one.
    fn after(&self, proposals: Vec<Msg>) -> u64 {
        let app = LedgerApp::open(&self.genesis, MemStore(vec![]), NoTxs).unwrap();
        let now = Now {
            mono_ms: 5_000,
            wall_ms: self.genesis.time_ms + 2 * HEARTBEAT_MS,
        };
        let mut f =
            Engine::new(app, None, MemWal(vec![]), Config::default(), now, [5; 32]).unwrap();
        let (b, c) = self.blocks[0].clone();
        let blocks = vec![(b, Some(c))];
        self.send(&mut f, Msg::Blocks { tip: 1, blocks });
        assert_eq!(f.app.tip().height, 1);
        for p in proposals {
            self.send(&mut f, p);
        }
        for kind in [VoteKind::Prevote, VoteKind::Precommit] {
            let v = self.vote(kind, 2, Some(self.blocks[1].0.hash()));
            self.send(&mut f, Msg::Vote(v));
        }
        f.app.tip().height
    }
}

/// The block names the hash of its parent's signatures.
#[test]
fn other_parent_signatures_do_not_pass_under_the_same_block() {
    let t = two();
    let good = t.blocks[0].1.split().1;
    // Well-formed signatures of the right validator, for something else.
    let bad = CommitSigs(vec![t.vote(VoteKind::Precommit, 1, None).sig]);
    assert!(Msg::from_bytes(&t.proposal(bad).to_bytes()).is_err());
    assert_eq!(t.after(vec![t.proposal(good)]), 2);
}

#[test]
fn a_block_without_its_raw_proofs_is_not_taken_from_others() {
    let t = two();
    let (first, c) = &t.blocks[0];
    let fee = Amount::ZERO;
    let payload = Payload::Module {
        kind: 40,
        body: vec![1],
    };
    let mut tx = Tx::new(t.genesis.hash(), payload, vec![], vec![], fee, 0);
    tx.proof = ModuleProof::Raw(vec![7; 100]);
    let mut full = (**first).clone();
    full.txs = vec![tx];
    full.header.body = Block::body_hash(&full.parent_commit, &full.txs);
    full.header.tx_root = Block::tx_root(&full.txs);
    let pruned = full.pruned();
    assert_eq!(pruned.hash(), full.hash());
    assert_ne!(pruned, full);
    let mut c = c.clone();
    c.block = full.hash();
    let final_block = |b: &Block| Msg::Blocks {
        tip: 1,
        blocks: vec![(Arc::new(b.clone()), Some(c.clone()))],
    };
    let proposal = |b: &Block| {
        let v = t.vote(VoteKind::Proposal, 1, Some(b.hash()));
        let block = b.clone();
        Msg::Proposal(v, Arc::new(Sealed { block, sigs: None }))
    };
    for (whole, without) in [
        (final_block(&full), final_block(&pruned)),
        (proposal(&full), proposal(&pruned)),
    ] {
        assert!(Msg::from_bytes(&whole.to_bytes()).is_ok());
        assert!(Msg::from_bytes(&without.to_bytes()).is_err());
    }
}
