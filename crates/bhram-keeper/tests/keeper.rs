//! A small world of nodes in one process: real blocks, real files, and
//! neighbours that lie, leave or know nothing.

#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod common;
use bhram_core::*;
use bhram_keeper::{Blocks, Keeper, Peer, Peers, Shelf};
use bhram_ledger::params::MIN_BLOCK_MS;
use common::{bhram, key, Chain};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::Mutex;

const EPOCH: u64 = 10 * 60_000;

struct Node {
    keeper: Keeper,
    dir: tempfile::TempDir,
    /// First block it still has.
    from: AtomicU64,
    /// 0 honest, 1 gone, 2 changes one byte of long answers.
    manner: AtomicU8,
}
struct World {
    chain: Chain,
    nodes: Vec<Node>,
    /// Empty: everybody knows everybody.
    links: Vec<(usize, usize)>,
    blamed: Mutex<Vec<usize>>,
}
struct Seen<'a>(&'a World, usize);

fn name(i: usize) -> Peer {
    [i as u8 + 1; 32]
}
impl Blocks for Seen<'_> {
    fn block(&self, h: u64) -> Option<Block> {
        let known = h >= self.0.nodes[self.1].from.load(Relaxed);
        let at = h.checked_sub(1).filter(|_| known)?;
        self.0.chain.blocks.get(at as usize).map(|b| b.0.clone())
    }
    fn keeps_proof(&self, tx: &Tx) -> bool {
        self.0.chain.ledger.keeps_proof(tx)
    }
}
impl Peers for Seen<'_> {
    fn list(&self) -> Vec<Peer> {
        let linked = |i: usize| {
            let all = &self.0.links;
            all.is_empty() || all.contains(&(self.1, i)) || all.contains(&(i, self.1))
        };
        let others = (0..self.0.nodes.len()).filter(|i| *i != self.1 && linked(*i));
        others.map(name).collect()
    }
    fn ask(&self, peer: &Peer, question: &[u8]) -> Option<Vec<u8>> {
        assert!(question.len() <= 4096);
        let i = usize::from(peer[0]) - 1;
        let n = &self.0.nodes[i];
        let mut a = match n.manner.load(Relaxed) {
            1 => return None,
            _ => n.keeper.answer(question, &Seen(self.0, i))?,
        };
        if n.manner.load(Relaxed) == 2 && a.len() > 40 {
            a[20] ^= 1;
        }
        Some(a)
    }
    fn blame(&self, peer: &Peer) {
        self.0.blamed.lock().unwrap().push(usize::from(peer[0]) - 1);
    }
}
impl World {
    /// `count` nodes; the first `full` of them have all blocks.
    fn new(count: usize, full: usize) -> Self {
        let mut chain = Chain::new(4, EPOCH);
        for i in 0..6 {
            chain.fund(&key(3, i), 3);
        }
        chain.until_epoch(4);
        chain.beat();
        let genesis = Hash32(chain.net().0);
        let nodes = (0..count)
            .map(|i| {
                let dir = tempfile::tempdir().unwrap();
                let shelf = Shelf::open(&dir.path().join("pieces.redb"), &genesis).unwrap();
                Node {
                    keeper: Keeper::new(shelf, &name(i), &[i as u8; 32]),
                    dir,
                    from: AtomicU64::new(if i < full { 1 } else { u64::MAX }),
                    manner: AtomicU8::new(0),
                }
            })
            .collect();
        Self {
            chain,
            nodes,
            links: vec![],
            blamed: Mutex::default(),
        }
    }
    fn step(&self, i: usize, drop_below: u64) -> bhram_keeper::Report {
        self.step_for(i, &[], drop_below)
    }
    fn step_for(&self, i: usize, stakes: &[Hash32], drop_below: u64) -> bhram_keeper::Report {
        let s = Seen(self, i);
        self.nodes[i]
            .keeper
            .step(&self.chain.ledger, stakes, &s, &s, drop_below)
            .unwrap()
    }
    fn epochs(&self) -> Vec<bhram_ledger::duty::EpochRecord> {
        let mut out = Vec::new();
        let mut h = 1;
        while let Some(e) = self.chain.ledger.epoch_of(h) {
            h = e.first_height + e.blocks;
            out.push(e);
        }
        out
    }
    fn whole(&self, i: usize) {
        for e in self.epochs() {
            let got = self.nodes[i].keeper.blocks(&e, &Seen(self, i)).unwrap();
            let first = e.first_height as usize - 1;
            let want: Vec<Block> = self.chain.blocks[first..first + e.blocks as usize]
                .iter()
                .map(|b| b.0.clone())
                .collect();
            assert_eq!(got.unwrap(), want);
        }
    }
}

#[test]
fn blocks_go_only_after_others_showed_the_pieces_and_come_back() {
    let w = World::new(40, 40);
    let epochs = w.epochs().len() as u32;
    let tip = w.chain.ledger.height();
    // Alone with its pieces, a node may drop nothing.
    let r = w.step(0, tip);
    assert_eq!((r.gained, r.missing, r.droppable), (4 * epochs, 0, 1));
    for i in 1..40 {
        w.step(i, 0);
    }
    assert_eq!(w.step(0, 0).droppable, 1, "too young to be dropped");
    let r = w.step(0, tip);
    let last = *w.epochs().last().unwrap();
    assert_eq!(r.droppable, last.first_height + last.blocks);
    assert_eq!(r.gained, 0);
    // It really has none of them any more, and gives all of them back.
    w.nodes[0].from.store(r.droppable, Relaxed);
    w.whole(0);
    // The borrowed columns go again.
    let again = w.step(0, tip);
    assert_eq!((again.gained, again.missing), (0, 0));
    assert!(w.blamed.lock().unwrap().is_empty());
}

#[test]
fn few_neighbours_or_lying_ones_free_no_block() {
    let w = World::new(40, 40);
    let tip = w.chain.ledger.height();
    for i in 0..40 {
        w.step(i, 0);
    }
    for n in &w.nodes[10..] {
        n.manner.store(1, Relaxed);
    }
    assert_eq!(w.step(0, tip).droppable, 1);
    for n in &w.nodes[10..] {
        n.manner.store(2, Relaxed);
    }
    assert_eq!(w.step(0, tip).droppable, 1);
    assert!(w.blamed.lock().unwrap().iter().all(|i| *i >= 10));
    assert!(!w.blamed.lock().unwrap().is_empty());
    for n in &w.nodes[10..] {
        n.manner.store(0, Relaxed);
    }
    assert!(w.step(0, tip).droppable > 1);
}

/// A stake moves to a new computer that has no blocks at all.
#[test]
fn a_new_node_fetches_or_rebuilds_its_share_and_does_its_duty() {
    let mut w = World::new(41, 40);
    let owner = key(3, 0);
    let p = Payload::Stake {
        owner: owner.commit(),
        amount: bhram(100),
    };
    let tx = w.chain.act(&owner, p, &[], &[]);
    let stake = Hash32(tx.hash().0);
    w.chain.block(MIN_BLOCK_MS, &[tx]);
    let duty = key(7, 0);
    w.chain.bind(&owner, stake, &duty);
    let now = w.chain.ledger.epoch();
    w.chain.until_epoch(now + 2);
    for i in 0..40 {
        w.step(i, 0);
        // From here on nobody has a block.
        w.nodes[i].from.store(u64::MAX, Relaxed);
    }
    // Two neighbours answer with rubbish.
    w.nodes[1].manner.store(2, Relaxed);
    w.nodes[2].manner.store(2, Relaxed);
    let new = &w.nodes[40];
    let r = w.step_for(40, &[stake], 0);
    // It is the only stake, so it keeps 32 columns of every epoch; 40
    // volunteers with 4 each do not hold all 96.
    assert_eq!(r.gained, 32 * w.epochs().len() as u32);
    assert_eq!(r.missing, 0);
    let s = Seen(&w, 40);
    let ask = w.chain.ledger.challenge(&stake).unwrap();
    let answer = ask.answer(|q| new.keeper.prove(q, &s, &s), None).unwrap();
    let p = Payload::DutyAnswer {
        stake,
        epoch: w.chain.ledger.epoch(),
        answer,
    };
    let tx = w.chain.signed(p, vec![], vec![], 0, &[&duty]);
    w.chain.ledger.check_tx(&tx).unwrap();
    assert!(r.bytes > 0);
    // Without the stake it keeps a volunteer's few again.
    let after = w.step(40, 0);
    assert_eq!(after.needed, 4 * w.epochs().len() as u32);
}

/// 1 - 0 - 2: what 1 lacks and 2 has comes through 0.
#[test]
fn a_neighbour_passes_a_question_on_once() {
    let mut w = World::new(4, 4);
    w.links = vec![(1, 0), (0, 2), (2, 3)];
    w.step(2, 0);
    w.step(3, 0);
    let of = |i: usize| {
        let me = bhram_core::hash::tagged_hash("keeper-volunteer", &[&name(i)]);
        w.epochs()[0].columns_of(&Hash32(me), 4)
    };
    let ask = |column: u8| {
        let e = w.epochs()[0];
        let q = bhram_ledger::duty::Question {
            lane: bhram_ledger::duty::Lane::Records,
            record: e,
            column,
            cell: e.records.seal.cells() - 1,
        };
        let s = Seen(&w, 1);
        let got = w.nodes[1].keeper.prove(&q, &s, &s);
        got.map(|p| p.verify(&e.records.seal, column, q.cell).unwrap())
    };
    w.nodes[1].from.store(u64::MAX, Relaxed);
    for c in of(2) {
        assert!(ask(c).is_some());
    }
    // Two steps away is too far.
    let far: Vec<u8> = of(3).into_iter().filter(|c| !of(2).contains(c)).collect();
    assert!(!far.is_empty());
    assert!(far.into_iter().all(|c| ask(c).is_none()));
}

#[test]
fn a_shelf_survives_a_restart_and_belongs_to_one_network() {
    let w = World::new(1, 1);
    let r = w.step(0, 0);
    assert!(r.gained > 0);
    let World { mut nodes, chain, .. } = w;
    let Node { keeper, dir, .. } = nodes.remove(0);
    drop(keeper);
    let file = dir.path().join("pieces.redb");
    assert!(Shelf::open(&file, &Hash32([1; 32])).is_err());
    let genesis = Hash32(chain.net().0);
    let keeper = Keeper::new(Shelf::open(&file, &genesis).unwrap(), &name(0), &[0; 32]);
    let w = World {
        nodes: vec![Node {
            keeper,
            dir,
            from: AtomicU64::new(u64::MAX),
            manner: AtomicU8::new(0),
        }],
        chain,
        links: vec![],
        blamed: Mutex::default(),
    };
    let r = w.step(0, 0);
    assert_eq!((r.gained, r.missing), (0, 0));
}

/// Questions come from strangers.
#[test]
fn rubbish_gets_no_answer() {
    let w = World::new(1, 1);
    w.step(0, 0);
    let mut r = common::Rng(3);
    for _ in 0..5_000 {
        let mut q: Vec<u8> = (0..r.below(40)).map(|_| r.next() as u8).collect();
        if let [a, b, c, ..] = q.as_mut_slice() {
            (*a, *b, *c) = (0x50, *b % 4, *c % 3);
        }
        let _ = w.nodes[0].keeper.answer(&q, &Seen(&w, 0));
    }
}
