//! What a peer can send to the voting part of a node, and what a damaged
//! disk can hand it. Used by `hostile_bytes.rs` and by
//! `fuzz/fuzz_targets/consensus.rs`.
use bhram_consensus::wal::{MemWal, Read, Wal};
use bhram_consensus::wire::{Here, Msg, ProbeReply, Sealed, Trace, Votes};
use bhram_consensus::*;
use bhram_core::params::HEARTBEAT_MS;
use bhram_core::*;
use bhram_hostile::Reader;
use bhram_ledger::{Genesis, GenesisValidator, Ledger, Parent, Receipt};
use std::sync::Arc;
use std::time::Duration;

pub struct NoTxs;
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
pub type Follower = Engine<LedgerApp<MemStore, NoTxs>, KeySigner, MemWal>;

/// Four validators and the first two blocks they decided.
pub struct Net {
    pub genesis: Genesis,
    pub keys: Vec<KeyPair>,
    pub blocks: Vec<(Arc<Block>, Commit)>,
}
impl Net {
    pub fn new() -> Self {
        let keys: Vec<KeyPair> = (1..=4)
            .map(|n| KeyPair::from_seed(&[n; 32], KeyRole::Validator).unwrap())
            .collect();
        let chains: Vec<ChainSecret> = keys.iter().map(|k| k.leader_chain(0, 1)).collect();
        let genesis = Genesis {
            time_ms: 1_800_000_000_000,
            epoch_ms: 10 * HEARTBEAT_MS,
            validators: keys
                .iter()
                .zip(&chains)
                .map(|(k, c)| GenesisValidator {
                    keys: k.public().clone(),
                    chain: *c.public(),
                    owner: OwnerCommit([9; 32]),
                })
                .collect(),
            modules: vec![],
            zone: None,
            outside: 0,
        };
        let mut l = Ledger::genesis(&genesis).unwrap();
        let mut n = Self { genesis, keys, blocks: vec![] };
        for h in 1..=2 {
            let kept = n.blocks.last().map(|(_, c)| c.split().0);
            let time = n.genesis.time_ms + h * HEARTBEAT_MS;
            let set = l.validators_at(h).unwrap();
            let leader = set.proposer(&l.genesis_hash(), h, 0).id;
            let at = n.keys.iter().position(|k| k.commit() == leader).unwrap();
            let reveal = chains[at].reveal(h).unwrap();
            let (b, _) = l.build_block(time, leader, reveal, None, kept, &[]).unwrap();
            let b = b.unwrap();
            l.apply_block(&b, Parent::Proven).unwrap();
            let votes: Vec<Vote> = (0..4)
                .map(|i| n.vote(i, VoteKind::Precommit, h, 0, Some(b.hash())))
                .collect();
            let c = Commit::from_votes(h, 0, b.hash(), votes).unwrap();
            n.blocks.push((Arc::new(b), c));
        }
        n
    }
    pub fn vote(&self, i: usize, kind: VoteKind, h: u64, round: u32, b: Option<BlockHash>) -> Vote {
        Vote::sign(&self.keys[i], &self.genesis.hash(), kind, h, round, b, None).unwrap()
    }
    pub fn now(&self) -> Now {
        Now {
            mono_ms: 5_000,
            wall_ms: self.genesis.time_ms + 2 * HEARTBEAT_MS,
        }
    }
    /// The second block as its leader proposed it.
    pub fn proposal(&self) -> Msg {
        let block = (*self.blocks[1].0).clone();
        let by = self.keys.iter().position(|k| k.commit() == block.header.proposer).unwrap();
        let v = self.vote(by, VoteKind::Proposal, 2, 0, Some(block.hash()));
        let sigs = Some(self.blocks[0].1.split().1);
        Msg::Proposal(v, Arc::new(Sealed { block, sigs }))
    }
    /// A node without a voice that has the first block.
    pub fn follower(&self) -> Follower {
        let app = LedgerApp::open(&self.genesis, MemStore(vec![]), NoTxs).unwrap();
        let now = self.now();
        let mut f = Engine::new(app, None, MemWal(vec![]), Config::default(), now, [5; 32]).unwrap();
        let (b, c) = self.blocks[0].clone();
        f.handle(now, [7; 32], Msg::Blocks { tip: 1, blocks: vec![(b, Some(c))] }).unwrap();
        assert_eq!(f.app.tip().height, 1);
        f
    }
    /// One message of every kind.
    pub fn messages(&self) -> Vec<Msg> {
        let g = self.genesis.hash();
        let me = &self.keys[0];
        let hash = Some(self.blocks[1].0.hash());
        let votes = |kind, round| Votes((0..3).map(|i| self.vote(i, kind, 2, round, hash)).collect());
        let here = Here {
            height: 2,
            round: 3,
            validator: me.commit(),
            sig: me.sign(SigPurpose::Handshake, &Here::digest(&g, 2, 3)).unwrap(),
        };
        let seen = Some(self.vote(1, VoteKind::Prevote, 2, 0, None));
        let digest = ProbeReply::digest(&g, &[5; 32], &self.keys[1].commit(), 1, Some(1), &seen);
        let all = self.blocks.iter().map(|(b, c)| (b.clone(), Some(c.clone())));
        let mut last_only: Vec<_> = all.clone().collect();
        last_only[0].1 = None;
        vec![
            self.proposal(),
            Msg::Vote(self.vote(1, VoteKind::Prevote, 2, 0, hash)),
            Msg::Vote(self.vote(2, VoteKind::Precommit, 2, 0, None)),
            Msg::Polka(votes(VoteKind::Prevote, 0)),
            Msg::Round { precommits: true, votes: votes(VoteKind::Precommit, 1) },
            Msg::Status { height: 7 },
            Msg::Blocks { tip: 2, blocks: all.collect() },
            Msg::Blocks { tip: 2, blocks: last_only },
            Msg::Probe { validator: me.commit(), nonce: [3; 32] },
            Msg::ProbeReply(ProbeReply {
                nonce: [5; 32],
                from: me.commit(),
                height: 1,
                round: Some(1),
                sig: me.sign(SigPurpose::Handshake, &digest).unwrap(),
                seen,
                proof: vec![
                    Trace::Here(here.clone()),
                    Trace::Vote(self.vote(3, VoteKind::Prevote, 2, 1, None)),
                ],
            }),
            Msg::Here(here),
            Msg::Yours(self.vote(3, VoteKind::Prevote, 2, 0, None)),
        ]
    }
}

pub fn readers() -> Vec<Reader> {
    let net = Net::new();
    let messages: Vec<Vec<u8>> = net.messages().iter().map(Msg::to_bytes).collect();
    let g = net.genesis.hash();
    // The log of height 2 with everything in it.
    let (mut wal, _) = Wal::open(MemWal::default(), g, 2).unwrap();
    for m in &messages {
        wal.append(m).unwrap();
    }
    let log = wal.into_store().0;
    let whole = log.clone();
    let sig = bhram_core::hash::from_hex(
        "b75c69d0b72a5d906e854e808ba7e2accb1542ac355ae486d591aa9d43765482\
         e26cd02df835d3546d23c4b13e0dfc92",
        48,
    )
    .unwrap();
    let good = sig.clone();
    vec![
        // Decoded, and then really handled by a node: no fatal error, no
        // panic, and no step forward that a quorum did not sign.
        Reader::new("message", messages, move |b| {
            let Ok(m) = Msg::from_bytes(b) else { return false };
            assert_eq!(m.to_bytes(), b, "a second encoding");
            let mut f = net.follower();
            f.handle(net.now(), [8; 32], m).expect("a peer cannot stop a node");
            let mut later = net.now();
            later.mono_ms += 60_000;
            f.tick(later).expect("nor later");
            let tip = f.app.tip();
            assert!(tip.height == 1 || tip.hash == net.blocks[1].0.hash());
            true
        })
        .room(8 << 20, 200)
        .within(Duration::from_secs(5)),
        Reader::new("vote log", vec![log], move |b| {
            let (w, read) = Wal::open(MemWal(b.to_vec()), g, 2).unwrap();
            if let Read::Records(r) = read {
                // What was read is what stays, and it reads the same again.
                let kept = w.into_store();
                assert!(b.starts_with(&kept.0));
                assert_eq!(Wal::open(kept, g, 2).unwrap().1, Read::Records(r));
            }
            b == whole
        })
        .room(1 << 20, 8),
        Reader::new("drand", vec![sig], move |b| {
            let ok = drand::value(123, b).is_some();
            assert!(!ok || b == good);
            ok
        }),
    ]
}
