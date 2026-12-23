//! Payments by votes with several nodes in one process: the real driver,
//! ledger and signatures, a simulated clock, network and disk. Blocks are
//! made by the leader and judged by all others; the rounds of the block
//! agreement itself are tested elsewhere.
use bhram_consensus::votes::{BookEntry, Gossip, Stand, Votes};
use bhram_core::params::{HEARTBEAT_MS, MIN_FEE_MICRO};
use bhram_core::*;
use bhram_ledger::testkit;
use bhram_ledger::*;
use bhram_vote::member::Disk;
use bhram_vote::types::State;
use std::collections::VecDeque;
use std::sync::Arc;

const T0: u64 = 1_800_000_000_000;
const EPOCH: u64 = 600_000;
const COIN: u64 = 1_000_000;

fn key(kind: u8, i: u8) -> Arc<KeyPair> {
    let role = if kind == 1 { KeyRole::Validator } else { KeyRole::Wallet };
    let mut s = [kind; 32];
    s[1] = i;
    Arc::new(KeyPair::from_seed(&s, role).unwrap())
}
fn amt(n: u64) -> Amount {
    Amount::from_micro(n).unwrap()
}

struct Node {
    votes: Votes,
    ledger: Ledger,
    book: Vec<BookEntry>,
    on: bool,
}
struct World {
    genesis: Genesis,
    keys: Vec<Arc<KeyPair>>,
    chains: Vec<ChainSecret>,
    nodes: Vec<Node>,
    now: u64,
    mail: VecDeque<(usize, usize, Vec<u8>)>,
    blocks: Vec<(Block, Commit, Beside)>,
    finals: Vec<(usize, TxHash)>,
    /// Messages between these halves are lost.
    cut: Option<usize>,
}
impl World {
    fn new(n: u8) -> Self {
        let keys: Vec<_> = (0..n).map(|i| key(1, i)).collect();
        let chains: Vec<_> = keys.iter().map(|k| k.leader_chain(0, 1)).collect();
        let genesis = Genesis {
            time_ms: T0,
            epoch_ms: EPOCH,
            validators: keys
                .iter()
                .zip(&chains)
                .enumerate()
                .map(|(i, (k, c))| GenesisValidator {
                    keys: k.public().clone(),
                    chain: *c.public(),
                    owner: key(2, i as u8).commit(),
                })
                .collect(),
            modules: vec![],
        };
        let ledger = Ledger::genesis(&genesis).unwrap();
        let nodes = keys
            .iter()
            .map(|k| Node {
                votes: Votes::new(Some(k.clone()), vec![], Disk::Newest, &ledger),
                ledger: ledger.clone(),
                book: vec![],
                on: true,
            })
            .collect();
        let mut w = Self {
            genesis,
            keys,
            chains,
            nodes,
            now: T0 + 1,
            mail: VecDeque::new(),
            blocks: vec![],
            finals: vec![],
            cut: None,
        };
        // Everybody asks first whether its disk is old.
        w.run(2_200);
        w
    }
    fn flush(&mut self, i: usize) {
        let n = &mut self.nodes[i];
        let out = n.votes.take(&n.ledger);
        // Disk first, through bytes.
        for e in out.write() {
            n.book.push(BookEntry::from_bytes(&e.to_bytes()).unwrap());
        }
        let done = out.written();
        assert!(done.evidence.is_empty() || self.cut.is_some());
        self.finals.extend(done.is_final.iter().map(|p| (i, TxHash(p.0 .0))));
        for (to, g) in done.send {
            let to: Vec<usize> = match to {
                Some(to) => vec![to[0] as usize],
                None => (0..self.nodes.len()).filter(|j| *j != i).collect(),
            };
            for j in to {
                self.mail.push_back((i, j, g.to_bytes()));
            }
        }
    }
    fn deliver(&mut self) {
        while let Some((from, to, bytes)) = self.mail.pop_front() {
            let half = |i: usize| self.cut.is_some_and(|c| i < c);
            if !self.nodes[to].on || !self.nodes[from].on || half(from) != half(to) {
                continue;
            }
            let n = &mut self.nodes[to];
            let g = Gossip::from_bytes(&bytes).unwrap();
            let mut id = [0; 32];
            id[0] = from as u8;
            n.votes.handle(&n.ledger, self.now, id, g).unwrap();
            self.flush(to);
        }
    }
    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now += 100.min(end - self.now);
            for i in 0..self.nodes.len() {
                if self.nodes[i].on {
                    let n = &mut self.nodes[i];
                    n.votes.tick(&n.ledger, self.now);
                    self.flush(i);
                }
            }
            self.deliver();
        }
    }
    fn pay(&mut self, at: usize, tx: &Tx) {
        let n = &mut self.nodes[at];
        n.votes.pay(&n.ledger, Arc::new(tx.clone()), true).unwrap();
        self.flush(at);
        for j in 0..self.nodes.len() {
            self.mail.push_back((at, j, Gossip::Payment(Box::new(tx.clone())).to_bytes()));
        }
    }
    fn final_at(&self, tx: &Tx) -> usize {
        (0..self.nodes.len())
            .filter(|i| self.finals.contains(&(*i, tx.hash())))
            .count()
    }
    /// One block, judged by every node that is on.
    fn block(&mut self, others: Vec<Tx>) -> Receipt {
        let l = self.nodes.iter().find(|n| n.on).unwrap().ledger.clone();
        let h = l.height() + 1;
        let set = l.validators_at(h).unwrap();
        let (lead, k) = (0..50)
            .find_map(|r| {
                let p = set.proposer(&l.genesis_hash(), h, r).id;
                let i = self.keys.iter().position(|k| k.commit() == p)?;
                self.nodes[i].on.then_some((i, p))
            })
            .unwrap();
        self.now = self.now.max(l.time_ms() + HEARTBEAT_MS);
        let (kept, sigs) = self.blocks.last().map(|b| b.1.split()).unzip();
        let n = &mut self.nodes[lead];
        let (beside, txs) = n.votes.for_leader(&n.ledger, self.now, others);
        let reveal = self.chains[lead].reveal(h).unwrap();
        let (b, refused) = n
            .ledger
            .build_block(self.now, k, reveal, kept, &txs, &beside)
            .unwrap();
        assert!(refused.is_empty(), "{refused:?}");
        let b = Block::from_bytes(&b.unwrap().to_bytes()).unwrap();
        self.flush(lead);
        let mut last = None;
        for i in 0..self.nodes.len() {
            if !self.nodes[i].on {
                continue;
            }
            let n = &mut self.nodes[i];
            let own = n.votes.beside(&n.ledger, &b).expect("everything is here");
            let parent = Parent::Signed(sigs.as_ref());
            let (next, r) = n.ledger.after_block(&b, parent, &own).unwrap();
            next.audit().unwrap();
            n.ledger = next;
            n.votes.on_block(&n.ledger, b.record.is_some());
            last = Some(r);
            self.flush(i);
        }
        let votes = self.keys.iter().zip(&self.nodes).filter(|x| x.1.on).map(|(k, _)| {
            let kind = VoteKind::Precommit;
            Vote::sign(k, &l.genesis_hash(), kind, h, 0, Some(b.hash()), None).unwrap()
        });
        let c = Commit::from_votes(h, 0, b.hash(), votes).unwrap();
        let r = last.unwrap();
        let beside = Beside {
            body: r.body.clone(),
            ..Beside::default()
        };
        self.blocks.push((b, c, beside));
        r
    }
    /// To the end of the epoch, reports, and the block with the record.
    fn close(&mut self) -> Receipt {
        self.run(EPOCH + 1_000);
        self.now += 11_000;
        let mut r = self.block(vec![]);
        if r.body.is_none() {
            // Some were silent: the leader waited for the last reports.
            self.run(1_000);
            self.now += 11_000;
            r = self.block(vec![]);
        }
        assert!(r.body.is_some(), "no record");
        self.run(1_000);
        r
    }
    fn fund(&mut self, w: &KeyPair) -> Note {
        let gift = Payload::Faucet {
            to: w.commit(),
            amount: amt(100 * COIN),
            nonce: self.nodes[0].ledger.faucet_count(&w.commit()),
        };
        let net = self.nodes[0].ledger.genesis_hash();
        let mut tx = Tx::new(net, gift, vec![], vec![], Amount::ZERO, 0);
        tx.sign(w).unwrap();
        self.block(vec![tx]).txs[0].created[0].clone()
    }
    fn tx(&self, from: &KeyPair, n: &Note, to: OwnerCommit, v: u64, version: u32) -> Tx {
        let l = &self.nodes[0].ledger;
        let out = |v, owner| TxOut { value: amt(v), owner, lock: None };
        let rest = n.value.micro() - v - MIN_FEE_MICRO;
        let mut outs = vec![out(v, to)];
        if rest > 0 {
            outs.push(out(rest, from.commit()));
        }
        let input = vec![TxIn { note: n.id, unlock: Unlock::Key }];
        let mut tx = Tx::new(l.genesis_hash(), Payload::Transfer, input, outs, amt(MIN_FEE_MICRO), 0);
        tx.last_epoch = l.vote_epoch() + 3;
        tx.set_versions(vec![version]);
        tx.sign(from).unwrap();
        tx
    }
    fn same(&self) {
        let on: Vec<_> = self.nodes.iter().filter(|n| n.on).collect();
        let root = on[0].ledger.state_root();
        assert!(on.iter().all(|n| n.ledger.state_root() == root));
    }
}

#[test]
fn a_payment_is_final_without_a_block_and_the_record_books_it() {
    let mut w = World::new(4);
    let (a, b) = (key(3, 0), key(3, 1));
    let n = w.fund(&a);
    w.run(500);
    let height = w.nodes[0].ledger.height();
    let tx = w.tx(&a, &n, b.commit(), 5 * COIN, 0);
    w.pay(1, &tx);
    w.run(1_500);
    assert_eq!(w.final_at(&tx), 4, "at every node");
    // Spent on at once, ten times, still without a block.
    let mut last = tx.output_notes()[1].clone();
    let mut chain = vec![];
    for _ in 0..10 {
        let t = w.tx(&a, &last, b.commit(), COIN, 0);
        last = t.output_notes()[1].clone();
        w.pay(2, &t);
        w.run(1_000);
        assert_eq!(w.final_at(&t), 4);
        chain.push(t);
    }
    assert_eq!(w.nodes[0].ledger.height(), height, "no block was needed");
    let r = w.close();
    assert_eq!(r.paid.len(), 11);
    w.same();
    let l = &w.nodes[3].ledger;
    let of_b: u64 = l.notes_of(&b.commit()).iter().map(|n| n.value.micro()).sum();
    assert_eq!(of_b, 15 * COIN);
    let id = tx.hash().into();
    assert_eq!(w.nodes[3].votes.stand(l, &id), Stand::Booked);

    // Somebody new follows with the blocks and their bodies alone.
    let mut late = Ledger::genesis(&w.genesis).unwrap();
    for (b, _, beside) in &w.blocks {
        late.apply_block(b, Parent::Proven, beside).unwrap();
    }
    assert_eq!(late.state_root(), l.state_root());
}

#[test]
fn two_of_seven_may_be_off_and_with_three_off_money_waits() {
    let mut w = World::new(7);
    let (a, b) = (key(3, 0), key(3, 1));
    let n = w.fund(&a);
    w.nodes[5].on = false;
    w.nodes[6].on = false;
    let one = w.tx(&a, &n, b.commit(), COIN, 0);
    w.pay(0, &one);
    w.run(3_000);
    assert_eq!(w.final_at(&one), 5);
    w.nodes[4].on = false;
    let two = w.tx(&a, &one.output_notes()[1], b.commit(), COIN, 0);
    w.pay(0, &two);
    w.run(20_000);
    assert_eq!(w.final_at(&two), 0);
    // It comes back and asks for what it missed.
    w.nodes[4].on = true;
    w.run(10_000);
    assert_eq!(w.final_at(&two), 5);
}

#[test]
fn without_blocks_payments_go_on_for_days() {
    let mut w = World::new(4);
    let (a, b) = (key(3, 0), key(3, 1));
    let mut n = w.fund(&a);
    for _ in 0..4 {
        w.run(EPOCH);
        let t = w.tx(&a, &n, b.commit(), COIN, 0);
        n = t.output_notes()[1].clone();
        w.pay(0, &t);
        w.run(2_000);
        assert_eq!(w.final_at(&t), 4);
    }
    w.close();
    w.same();
}

#[test]
fn a_note_signed_twice_to_two_halves_is_held_and_never_final() {
    let mut w = World::new(4);
    let (a, b) = (key(3, 0), key(3, 1));
    let n = w.fund(&a);
    w.run(500);
    let x = w.tx(&a, &n, b.commit(), COIN, 0);
    let y = w.tx(&a, &n, b.commit(), 2 * COIN, 0);
    // Each half sees another one first.
    w.cut = Some(2);
    w.pay(0, &x);
    w.pay(3, &y);
    w.run(2_000);
    w.cut = None;
    w.run(5_000);
    assert_eq!((w.final_at(&x), w.final_at(&y)), (0, 0));
    w.close();
    let mark = |w: &World| w.nodes[0].ledger.records().current(&n.id.into());
    assert!(matches!(mark(&w).unwrap().state, State::Held(s) if s.len() == 2));
    w.same();
}

#[test]
fn after_a_crash_the_book_decides_and_an_old_disk_is_silent() {
    let mut w = World::new(4);
    let (a, b) = (key(3, 0), key(3, 1));
    let n = w.fund(&a);
    w.run(500);
    let old = w.nodes[0].book.clone();
    let x = w.tx(&a, &n, b.commit(), COIN, 0);
    let y = w.tx(&a, &n, b.commit(), 2 * COIN, 0);
    w.pay(0, &x);
    w.run(1_500);
    // Its own disk: it goes on, and does not echo the rival.
    let node = &mut w.nodes[0];
    node.votes = Votes::new(Some(w.keys[0].clone()), node.book.clone(), Disk::Newest, &node.ledger);
    assert!(!node.votes.retired());
    let _ = node.votes.pay(&node.ledger, Arc::new(y.clone()), true);
    let id = y.hash().into();
    w.run(5_000);
    assert_eq!(w.final_at(&y), 0);
    let l = &w.nodes[0].ledger;
    assert!(matches!(w.nodes[1].votes.stand(l, &id), Stand::Unknown | Stand::Pending { weight: 0, .. }));
    // A copy from before: its own vote comes back from the others.
    let node = &mut w.nodes[0];
    node.votes = Votes::new(Some(w.keys[0].clone()), old, Disk::Newest, &node.ledger);
    let ask = Gossip::WantPackets {
        epoch: node.ledger.vote_epoch(),
        packer: w.keys[0].commit(),
        from: 0,
    };
    w.mail.push_back((0, 1, ask.to_bytes()));
    w.deliver();
    assert!(w.nodes[0].votes.retired());
}

#[test]
fn a_bond_is_paid_by_votes_and_a_block_carries_it_out() {
    let mut w = World::new(4);
    let a = key(3, 0);
    let mut notes = vec![w.fund(&a), w.fund(&a)];
    w.run(500);
    let l = &w.nodes[0].ledger;
    let new = key(1, 9);
    let chain = new.leader_chain(1, 64);
    let payload = Payload::Bond {
        validator: new.commit(),
        owner: a.commit(),
        amount: amt(150 * COIN),
        chain: *chain.public(),
    };
    notes.sort_by_key(|n| n.id);
    let inputs = notes.iter().map(|n| TxIn { note: n.id, unlock: Unlock::Key }).collect();
    let back = TxOut { value: amt(50 * COIN - MIN_FEE_MICRO), owner: a.commit(), lock: None };
    let mut tx = Tx::new(l.genesis_hash(), payload, inputs, vec![back], amt(MIN_FEE_MICRO), 0);
    testkit::date(l, &mut tx);
    tx.sign(&a).unwrap();
    tx.sign(&new).unwrap();
    // In a block without its count it is refused.
    assert_eq!(l.check_tx(&tx), Ok(()));
    w.pay(0, &tx);
    w.run(1_500);
    assert_eq!(w.final_at(&tx), 4);
    let r = w.block(vec![]);
    assert!(r.txs[0].returned.is_none());
    w.same();
    let bonds: Vec<u64> = w.nodes[0].ledger.validator_info().iter().map(|v| v.bond).collect();
    assert!(bonds.contains(&(150 * COIN)));
}

/// P4 for somebody who is away: three of four made a payment final, one of
/// them is gone and the fourth never heard of it, so the record only holds
/// it. Whoever has the votes keeps them, over a restart too, and the next
/// block takes the payment.
#[test]
fn what_a_record_leaves_out_goes_into_a_block_without_the_payee() {
    let mut w = World::new(4);
    let (a, b) = (key(3, 0), key(3, 1));
    let n = w.fund(&a);
    w.run(500);
    let x = w.tx(&a, &n, b.commit(), COIN, 0);
    let id = x.hash().into();
    w.cut = Some(3);
    w.pay(0, &x);
    w.run(2_000);
    assert_eq!(w.final_at(&x), 3);
    w.nodes[2].on = false;
    w.run(EPOCH + 1_000);
    w.cut = None;
    w.run(8_000);
    let mut r = None;
    for _ in 0..3 {
        w.now += 11_000;
        let made = w.block(vec![]);
        if made.body.is_some() {
            r = Some(made);
            break;
        }
        w.run(1_000);
    }
    assert!(r.expect("a record").paid.is_empty());
    let l = &w.nodes[0].ledger;
    assert!(!l.records().is_spent_by(&id) && l.records().is_waiting(&id));
    for i in 0..2 {
        let node = &mut w.nodes[i];
        assert!(node.book.iter().any(|e| matches!(e, BookEntry::Count(t, _) if t.hash() == x.hash())));
        let (key, book) = (w.keys[i].clone(), node.book.clone());
        node.votes = Votes::new(Some(key), book, Disk::Newest, &node.ledger);
        assert!(node.votes.is_open(&id));
    }
    w.run(2_500);
    w.now += 11_000;
    let r = w.block(vec![]);
    assert!(r.txs.iter().any(|t| t.hash == x.hash()));
    assert!(w.nodes[3].ledger.records().is_spent_by(&id));
    w.same();
}
