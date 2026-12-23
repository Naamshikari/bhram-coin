//! What a peer without a key can change in a message it passes on: the
//! signatures of the parent and the raw module proofs stand beside what a
//! block's hash is made of.
use bhram_consensus::wal::MemWal;
use bhram_consensus::wire::{Here, Msg, Sealed};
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
    let secret = key.leader_chain(30_000_000, 1);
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
    fn now(&self) -> Now {
        Now {
            mono_ms: 5_000,
            wall_ms: self.genesis.time_ms + 2 * HEARTBEAT_MS,
        }
    }
    fn send(&self, f: &mut Follower, m: Msg) {
        let m = Msg::from_bytes(&m.to_bytes()).unwrap();
        let now = self.now();
        f.handle(now, [7; 32], m).unwrap();
    }
    /// "I stand in this round of height 2."
    fn here(&self, round: u32) -> Msg {
        let digest = Here::digest(&self.genesis.hash(), 2, round);
        Msg::Here(Here {
            height: 2,
            round,
            validator: self.key.commit(),
            sig: self.key.sign(SigPurpose::Handshake, &digest).unwrap(),
        })
    }
    /// The second block as its leader proposed it.
    fn proposal(&self, sigs: CommitSigs) -> Msg {
        let block = (*self.blocks[1].0).clone();
        let v = self.vote(VoteKind::Proposal, 2, Some(block.hash()));
        let sigs = Some(sigs);
        Msg::Proposal(v, Arc::new(Sealed { block, sigs }))
    }
    /// A follower that has the first block.
    fn follower(&self) -> Follower {
        let app = LedgerApp::open(&self.genesis, MemStore(vec![]), NoTxs).unwrap();
        let now = self.now();
        let mut f =
            Engine::new(app, None, MemWal(vec![]), Config::default(), now, [5; 32]).unwrap();
        let (b, c) = self.blocks[0].clone();
        let blocks = vec![(b, Some(c))];
        self.send(&mut f, Msg::Blocks { tip: 1, blocks });
        assert_eq!(f.app.tip().height, 1);
        f
    }
    /// Height of a follower that knows the first block, saw these
    /// proposals and then the votes for the second one.
    fn after(&self, proposals: Vec<Msg>) -> u64 {
        let mut f = self.follower();
        for p in proposals {
            self.send(&mut f, p);
        }
        self.decide(&mut f)
    }
    /// The height after the votes for the second block.
    fn decide(&self, f: &mut Follower) -> u64 {
        for kind in [VoteKind::Prevote, VoteKind::Precommit] {
            let v = self.vote(kind, 2, Some(self.blocks[1].0.hash()));
            self.send(f, Msg::Vote(v));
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

/// Whoever holds more than a third can say it stands in round four
/// billion. The node goes there step by step, and stays alive meanwhile.
#[test]
fn a_claimed_round_far_away_does_not_hang_the_node() {
    let t = two();
    let mut f = t.follower();
    t.send(&mut f, t.here(u32::MAX - 1));
    let Status::Deciding { round } = f.status() else {
        panic!("{:?}", f.status());
    };
    assert!((1..=32).contains(&round), "{round}");
    f.tick(t.now()).unwrap();
    assert_eq!(f.status(), Status::Deciding { round });
    assert!(f.next_deadline() > 5_000, "it rests before it goes on");
    t.send(&mut f, t.proposal(t.blocks[0].1.split().1));
    assert_eq!(t.decide(&mut f), 2);
}

/// Each `Here` of a new round goes to the log, a few kilobytes at a time.
/// One validator gets 32 of them in ten seconds.
#[test]
fn one_validator_cannot_fill_the_log() {
    let t = two();
    let mut f = t.follower();
    let mut now = t.now();
    let mut say = |f: &mut Follower, from: u32, ms: u64| {
        now.mono_ms += ms;
        for r in from..from + 100 {
            f.handle(now, [7; 32], t.here(r)).unwrap();
        }
    };
    say(&mut f, 1, 0);
    let one = t.here(1).to_bytes().len();
    let size = |f: Follower| f.into_parts().1 .0.len();
    let first = size(f);
    assert!(
        first > 31 * one && first < 40 * one,
        "{first} of {one} each"
    );

    // Ten seconds later the next ones count again.
    let mut f = t.follower();
    say(&mut f, 1, 0);
    say(&mut f, 200, 9_999);
    say(&mut f, 300, 1);
    let both = size(f);
    assert!(both > 62 * one && both < 80 * one, "{both} of {one} each");
}

/// Everything a block's verdict rests on is asked again when the verdict
/// of an earlier run is used. Liquid lost its reserve in 2026 because a
/// kept verdict was looked up by less than it had been given for.
#[test]
fn a_kept_verdict_is_for_the_very_same_block() {
    let t = two();
    let mut app = LedgerApp::open(&t.genesis, MemStore(vec![]), NoTxs).unwrap();
    let (first, c1) = &t.blocks[0];
    app.commit(first, Some(c1)).unwrap();
    let good = c1.split().1;
    let bad = CommitSigs(vec![t.vote(VoteKind::Precommit, 1, None).sig]);
    let block = (*t.blocks[1].0).clone();
    // The same header, so the same hash, over other contents.
    let mut forged = block.clone();
    let payload = Payload::Module { kind: 40, body: vec![1] };
    forged.txs = vec![Tx::new(t.genesis.hash(), payload, vec![], vec![], Amount::ZERO, 0)];
    assert_eq!(forged.hash(), block.hash());

    let signed = |s| Parent::Signed(Some(s));
    assert!(!app.check(&forged, signed(&good)));
    assert!(app.check(&block, signed(&good)));
    assert!(app.check(&block, signed(&good)), "from memory");
    assert!(!app.check(&forged, signed(&good)));
    assert!(!app.check(&block, signed(&bad)));
    assert!(!app.check(&block, Parent::Signed(None)));
    assert!(app.commit(&forged, Some(&t.blocks[1].1)).is_err());
    assert_eq!(app.tip().height, 1);
    app.commit(&block, Some(&t.blocks[1].1)).unwrap();
}

/// Ten minutes in which no block comes. The furthest `Here` stays, the ones
/// before it go, and the log is still good for a restart.
#[test]
fn a_long_stop_does_not_fill_the_disk() {
    let t = two();
    let mut f = t.follower();
    let mut now = t.now();
    let one = t.here(1).to_bytes().len();
    let mut round = 0;
    for _ in 0..60 {
        now.mono_ms += 10_000;
        for _ in 0..32 {
            round += 1;
            f.handle(now, [7; 32], t.here(round)).unwrap();
        }
    }
    let (app, wal) = f.into_parts();
    // 65 replaced ones at most, the last one, and the rounds gone through.
    assert!(wal.0.len() < 90 * one, "{} of {one} each", wal.0.len());
    let mut f: Follower = Engine::new(app, None, wal, Config::default(), now, [6; 32]).unwrap();
    // It goes on in the same height and can still finish it.
    t.send(&mut f, t.proposal(t.blocks[0].1.split().1));
    assert_eq!(t.decide(&mut f), 2);
}
