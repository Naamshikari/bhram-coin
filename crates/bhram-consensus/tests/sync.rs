//! Runs of final blocks that share one certificate.
use bhram_consensus::sync::verify_run;
use bhram_consensus::wal::MemWal;
use bhram_consensus::wire::Msg;
use bhram_consensus::*;
use bhram_core::params::HEARTBEAT_MS;
use bhram_core::*;
use bhram_ledger::{testkit, Beside, Genesis, GenesisValidator, Ledger, Parent, Receipt, RecordBody};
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

struct Chain {
    genesis: Genesis,
    blocks: Vec<(Arc<Block>, Commit, Option<Arc<RecordBody>>)>,
    /// First height decided by another set than the first one.
    change: u64,
    key: Arc<KeyPair>,
}

/// One validator, an epoch of ten heartbeats, blocks until the validator
/// set (its random seed, that is) has changed.
fn chain() -> Chain {
    let key = Arc::new(KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap());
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
    };
    let mut l = Ledger::genesis(&genesis).unwrap();
    let g = genesis.hash();
    let first = l.validators_at(1).unwrap().hash();
    let mut blocks: Vec<(Arc<Block>, Commit, Option<Arc<RecordBody>>)> = vec![];
    let mut change = 0;
    for h in 1..=16u64 {
        if change == 0 && l.validators_at(h).unwrap().hash() != first {
            change = h;
        }
        let kept = blocks.last().map(|(_, c, _)| c.split().0);
        let time = genesis.time_ms + h * HEARTBEAT_MS;
        let reveal = secret.reveal(h).unwrap();
        let mut beside = Beside::default();
        if l.time_ms() >= l.epoch_ends_ms() {
            beside = testkit::close(&l, std::slice::from_ref(&key), &[]);
            let (_, body) = l.plan_record(&beside).unwrap();
            beside.body = Some(Arc::new(body));
        }
        let (b, _) = l
            .build_block(time, key.commit(), reveal, kept, &[], &beside)
            .unwrap();
        let b = b.unwrap();
        l.apply_block(&b, Parent::Proven, &beside).unwrap();
        let v = Vote::sign(&key, &g, VoteKind::Precommit, h, 0, Some(b.hash()), None).unwrap();
        let c = Commit::from_votes(h, 0, b.hash(), [v]).unwrap();
        blocks.push((Arc::new(b), c, beside.body));
    }
    assert!((6..=14).contains(&change), "{change}");
    Chain {
        genesis,
        blocks,
        change,
        key,
    }
}
impl Chain {
    fn follower(&self) -> Follower {
        let app = LedgerApp::open(&self.genesis, MemStore(vec![]), NoTxs).unwrap();
        Engine::new(
            app,
            None,
            MemWal(vec![]),
            Config::default(),
            self.now(),
            [5; 32],
        )
        .unwrap()
    }
    fn now(&self) -> Now {
        let wall_ms = self.genesis.time_ms + 100 * HEARTBEAT_MS;
        Now {
            mono_ms: 5_000,
            wall_ms,
        }
    }
    /// Blocks `from` to `to`, with the commits of these heights only.
    fn run(&self, from: u64, to: u64, with: &[u64]) -> Vec<Stored> {
        (from..=to)
            .map(|h| {
                let (b, c, body) = &self.blocks[h as usize - 1];
                Stored {
                    block: b.clone(),
                    body: body.clone(),
                    commit: with.contains(&h).then(|| c.clone()),
                }
            })
            .collect()
    }
    /// Height of a fresh follower after this message, which travels as
    /// bytes.
    fn after(&self, f: &mut Follower, blocks: Vec<Stored>) -> u64 {
        let m = Msg::Blocks { tip: 16, blocks };
        let m = Msg::from_bytes(&m.to_bytes()).unwrap();
        f.handle(self.now(), [7; 32], m).unwrap();
        f.app.tip().height
    }
}

#[test]
fn a_run_is_all_or_nothing() {
    let c = chain();
    let last = c.change - 1;
    // One certificate, at the end of the first set, proves all before.
    let mut f = c.follower();
    assert_eq!(c.after(&mut f, c.run(1, last, &[last])), last);
    assert_eq!(
        f.app.ledger.state_root(),
        c.blocks[last as usize - 1].0.header.state_root
    );
    // The follower has the same gaps and can still serve others.
    assert!(f.app.stored(1).unwrap().commit.is_none() && f.app.stored(last).unwrap().commit.is_some());
    // It overlaps with what is known already, and goes on.
    assert_eq!(c.after(&mut f, c.run(last - 2, 16, &[last, 16])), 16);

    // Cut before its certificate: nothing is taken.
    let mut f = c.follower();
    assert_eq!(c.after(&mut f, c.run(1, last - 1, &[])), 0);
    // A complete run before the cut is.
    assert_eq!(c.after(&mut f, c.run(1, 5, &[3])), 3);
    // A gap at the front.
    assert_eq!(c.after(&mut f, c.run(5, last, &[last])), 3);
    assert_eq!(c.after(&mut f, c.run(4, last, &[last])), last);
}

#[test]
fn one_forged_block_in_the_middle_spoils_the_run() {
    let c = chain();
    let mut f = c.follower();
    let forge = |change: fn(&mut Block)| {
        let mut run = c.run(1, 5, &[5]);
        let mut b = (*run[2].block).clone();
        change(&mut b);
        run[2].block = Arc::new(b);
        run
    };
    for change in [
        (|b| b.header.time_ms += 1) as fn(&mut Block),
        |b| b.header.state_root = Hash32([1; 32]),
        |b| b.header.proposer = OwnerCommit([2; 32]),
        |b| b.header.next_validators = Hash32([3; 32]),
    ] {
        assert_eq!(c.after(&mut f, forge(change)), 0);
    }
    // Left out, or in the wrong order.
    let mut run = c.run(1, 5, &[5]);
    run.remove(2);
    assert_eq!(c.after(&mut f, run), 0);
    let mut run = c.run(1, 5, &[5]);
    run.swap(1, 2);
    assert_eq!(c.after(&mut f, run), 0);
    assert_eq!(c.after(&mut f, c.run(1, 5, &[5])), 5, "nothing stuck");
}

/// Signed by the validators all the same: the old set must not decide
/// anything after it was replaced.
#[test]
fn a_run_across_a_change_of_validators_is_refused() {
    let c = chain();
    let mut f = c.follower();
    assert_eq!(c.after(&mut f, c.run(1, c.change, &[c.change])), 0);
    assert_eq!(c.after(&mut f, c.run(1, 16, &[16])), 0);
    // The rule itself, without the engine around it.
    let g = c.genesis.hash();
    let set = Ledger::genesis(&c.genesis)
        .unwrap()
        .validators_at(1)
        .unwrap();
    let headers = |to: u64| -> Vec<_> {
        c.blocks[..to as usize]
            .iter()
            .map(|b| b.0.header.clone())
            .collect()
    };
    let commit = |h: u64| &c.blocks[h as usize - 1].1;
    verify_run(&g, &set, commit(c.change - 1), &headers(c.change - 1)).unwrap();
    assert!(verify_run(&g, &set, commit(c.change), &headers(c.change)).is_err());
    assert!(verify_run(&g, &set, commit(3), &headers(4)).is_err());
    assert!(verify_run(&g, &set, commit(3), &[]).is_err());
}

/// A stranger's signature under good headers.
#[test]
fn the_certificate_is_checked() {
    let c = chain();
    let g = c.genesis.hash();
    let other = KeyPair::from_seed(&[2; 32], KeyRole::Validator).unwrap();
    let mut f = c.follower();
    let hash = c.blocks[4].0.hash();
    for (key, height, round) in [(&other, 5, 0), (&*c.key, 5, 1)] {
        let v = Vote::sign(
            key,
            &g,
            VoteKind::Precommit,
            height,
            round,
            Some(hash),
            None,
        )
        .unwrap();
        let mut bad = Commit::from_votes(height, round, hash, [v]).unwrap();
        bad.round = 0;
        let mut run = c.run(1, 5, &[]);
        run[4].commit = Some(bad);
        assert_eq!(c.after(&mut f, run), 0);
    }
    // For another block: does not even decode.
    let mut run = c.run(1, 5, &[]);
    run[4].commit = Some(c.blocks[3].1.clone());
    let m = Msg::Blocks {
        tip: 16,
        blocks: run,
    };
    assert!(Msg::from_bytes(&m.to_bytes()).is_err());
}
