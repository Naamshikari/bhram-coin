use crate::disk::{Disk, Files, Pool};
use crate::Rng;
use bhram_consensus::votes::Votes as Ballots;
use bhram_consensus::wire::{Here, ProbeReply, Sealed, Votes};
use bhram_consensus::{App, Config, Engine, Fatal, KeySigner, LedgerApp, Msg, Now, Output, PeerId};
use bhram_consensus::{Stored, TxSource};
use bhram_core::{
    Amount, BlockHash, Decode, Encode, Hash32, KeyPair, KeyRole, NoteId, Payload, SigPurpose, Tx,
    TxIn, TxOut, Unlock, Vote, VoteKind,
};
use bhram_ledger::{Beside, Genesis, GenesisValidator, Ledger, Parent};
use bhram_vote::member::Disk as Copy;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::rc::Rc;
use std::sync::Arc;

pub const T0: u64 = 1_800_000_000_000;

/// What a run may do to its nodes. `n` founding validators of equal
/// weight, `followers` nodes without a vote.
#[derive(Debug, Clone)]
pub struct Plan {
    pub n: usize,
    pub followers: usize,
    /// Validators that cheat; at most (n - 1) / 3.
    pub byzantine: usize,
    /// Honest validators whose disk is once set back to an old copy.
    pub restores: usize,
    pub loss: u64,
    pub delay_ms: (u64, u64),
    pub partitions: bool,
    pub crashes: bool,
    pub chaos_ms: u64,
    pub epoch_ms: u64,
    pub skew_ms: u64,
    /// Transactions arrive this often on average.
    pub tx_every_ms: u64,
    /// After the chaos everything heals and this many more blocks must
    /// become final everywhere.
    pub blocks_after: u64,
    /// Every message goes through its byte form.
    pub bytes: bool,
    /// Validators that bond while the network runs and join the set at
    /// the next epoch.
    pub joiners: usize,
    /// Everybody drops old commits.
    pub prunes: bool,
    /// Fixed events for scenario tests: turn an instance off or on, stop
    /// or start the flow of transactions.
    pub script: Vec<(u64, Step)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Off(usize),
    On(usize),
    NoTxs,
    Txs,
    Backup(usize),
    /// Back to a copy made earlier, and start again.
    Restore(usize),
    /// Cut the instances whose bit is set off from the others.
    Split(u32),
    Join,
}

impl Plan {
    /// A random plan with cheating and restored weight below a third.
    pub fn random(r: &mut Rng) -> Self {
        let n = [1, 2, 4, 4, 5, 7, 7, 7, 10][r.below(9) as usize];
        let f = (n - 1) / 3;
        let byzantine = r.below(f as u64 + 1) as usize;
        let slow = [80, 400, 1_500, 4_000][r.below(4) as usize];
        let joiners = if r.chance(25) {
            r.between(1, 3) as usize
        } else {
            0
        };
        Self {
            n,
            followers: r.below(2) as usize,
            byzantine,
            restores: (f - byzantine).min(r.below(3) as usize),
            loss: [0, 2, 10, 30][r.below(4) as usize],
            delay_ms: (1, slow),
            partitions: r.chance(60),
            crashes: r.chance(70),
            chaos_ms: r.between(20_000, 90_000) + 60_000 * u64::from(joiners > 0),
            epoch_ms: 60_000,
            skew_ms: r.below(900),
            tx_every_ms: r.between(800, 8_000),
            blocks_after: 3,
            bytes: r.chance(10),
            joiners,
            prunes: true,
            script: vec![],
        }
    }

    /// A healthy network of `n` for scenario tests.
    pub fn calm(n: usize, run_ms: u64) -> Self {
        Self {
            n,
            followers: 0,
            byzantine: 0,
            restores: 0,
            loss: 0,
            delay_ms: (5, 60),
            partitions: false,
            crashes: false,
            chaos_ms: run_ms,
            epoch_ms: 60_000,
            skew_ms: 50,
            tx_every_ms: 1_000,
            blocks_after: 1,
            bytes: true,
            joiners: 0,
            prunes: false,
            script: vec![],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub height: u64,
    pub epochs: u64,
    pub messages: u64,
    pub crashes: u64,
    pub crashes_mid_write: u64,
    pub restores: u64,
    /// Restored nodes that noticed and stayed silent for a while.
    pub silenced: u64,
    pub evidence: u64,
    pub banned: u64,
    pub max_round: u32,
    pub sim_ms: u64,
    /// Longest wait for the first new block after everything healed.
    pub recovery_ms: u64,
    /// Bonded validators in the last set.
    pub joined: u64,
    /// When each height first became final, and with how many
    /// transactions.
    pub finals: Vec<(u64, u64, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    TwoBlocks {
        height: u64,
    },
    HonestDoubleVote {
        node: usize,
        height: u64,
        round: u32,
    },
    Stopped {
        node: usize,
        why: String,
    },
    NoProgress {
        heights: Vec<u64>,
        status: Vec<String>,
    },
    StateDiffers,
    HonestBanned,
}

type Node = Engine<LedgerApp<Disk, Pool>, KeySigner, Disk>;

/// One running copy of a validator. A cheater that votes twice is two
/// honest engines with the same key that do not know of each other
/// ("twins"): every double vote a real node could send appears.
struct Instance {
    key: Option<Arc<KeyPair>>,
    signer: Option<KeySigner>,
    honest: bool,
    engine: Option<Node>,
    disk: Disk,
    pool: Pool,
    skew: i64,
    wake: u64,
    /// When the votes on payments are due again.
    beat: u64,
    /// Peers this instance can talk to; twins see different halves.
    sees: Vec<bool>,
    liar: bool,
    /// Copies of the disk, oldest first.
    backups: Vec<Files>,
    restored: bool,
}

enum Event {
    Deliver {
        to: usize,
        from: usize,
        msg: Arc<Msg>,
    },
    Wake(usize),
    /// Time for the votes on payments.
    Ballot(usize),
    Crash(usize),
    Start(usize),
    Backup(usize),
    Restore(usize),
    Split,
    Join,
    Tx,
    Wanted,
    Script(Step),
    Lie(usize),
    Heal,
}

struct Queued(u64, u64, Event);
impl PartialEq for Queued {
    fn eq(&self, o: &Self) -> bool {
        (self.0, self.1) == (o.0, o.1)
    }
}
impl Eq for Queued {}
impl PartialOrd for Queued {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Queued {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.0, self.1).cmp(&(o.0, o.1))
    }
}

/// Keys, genesis and transactions are the same for every seed and made
/// once: key generation is slow.
pub struct Fixture {
    pub keys: Vec<Arc<KeyPair>>,
    /// The same keys with their leader chains, which are slow to make.
    signers: Vec<KeySigner>,
    pub claims: Vec<Arc<KeyPair>>,
}
impl Default for Fixture {
    fn default() -> Self {
        let make = |a: u8, i: u8, role| {
            let mut s = [a; 32];
            s[1] = i;
            Arc::new(KeyPair::from_seed(&s, role).expect("key"))
        };
        let keys: Vec<_> = (0..20).map(|i| make(1, i, KeyRole::Validator)).collect();
        Self {
            signers: keys.iter().cloned().map(KeySigner::new).collect(),
            keys,
            claims: (0..60).map(|i| make(3, i, KeyRole::Wallet)).collect(),
        }
    }
}

/// Between two looks at the votes on payments.
const BALLOT_MS: u64 = 250;
/// First height of a joiner's leader chain.
const JOIN_HEIGHT: u64 = 72;

struct World<'a> {
    plan: Plan,
    fix: &'a Fixture,
    r: Rng,
    now: u64,
    seq: u64,
    queue: BinaryHeap<Reverse<Queued>>,
    nodes: Vec<Instance>,
    genesis: Genesis,
    /// Group of each instance; messages cross groups only when equal.
    group: Vec<u8>,
    calm: bool,
    finals: BTreeMap<u64, BlockHash>,
    votes: BTreeMap<(usize, u64, u32, VoteKind), Option<BlockHash>>,
    next_tx: usize,
    report: Report,
    healed_at: Option<(u64, u64)>,
    lies: Vec<Vote>,
    /// Transactions sent again until they are final, in order.
    wanted: Vec<Tx>,
    tx_flow: bool,
    tracing: bool,
}

/// Run one seed.
pub fn run(seed: u64, plan: &Plan, fix: &Fixture) -> Result<Report, Failure> {
    let mut w = World::new(seed, plan.clone(), fix);
    w.go()?;
    Ok(w.report)
}

impl<'a> World<'a> {
    fn new(seed: u64, plan: Plan, fix: &'a Fixture) -> Self {
        let mut r = Rng(seed ^ 0xB48A);
        let genesis = Genesis {
            time_ms: T0,
            epoch_ms: plan.epoch_ms,
            validators: fix.signers[..plan.n]
                .iter()
                .enumerate()
                .map(|(i, k)| GenesisValidator {
                    keys: k.key.public().clone(),
                    chain: *k.chain(1, 1).public(),
                    owner: fix.claims[i].commit(),
                })
                .collect(),
            modules: vec![],
        };
        let mut nodes = Vec::new();
        for i in 0..plan.n + plan.joiners + plan.followers {
            let key = fix
                .keys
                .get(i)
                .filter(|_| i < plan.n + plan.joiners)
                .cloned();
            // The last `byzantine` validators cheat, one of three ways.
            let cheat = i < plan.n && i >= plan.n - plan.byzantine;
            let style = if cheat { r.below(3) } else { 9 };
            let copies = match style {
                0 => 0, // never there
                1 => 2, // twins
                _ => 1,
            };
            for _ in 0..copies {
                let disk = Disk::default();
                disk.0.borrow_mut().prunes = plan.prunes && !cheat;
                nodes.push(Instance {
                    signer: key.is_some().then(|| fix.signers[i].clone()),
                    key: key.clone(),
                    honest: !cheat,
                    engine: None,
                    pool: Pool {
                        txs: Rc::new(RefCell::new(vec![])),
                        disk: disk.clone(),
                        evidence: Rc::default(),
                    },
                    disk,
                    skew: r.below(2 * plan.skew_ms + 1) as i64 - plan.skew_ms as i64,
                    wake: u64::MAX,
                    beat: 0,
                    sees: vec![],
                    liar: style == 2,
                    backups: vec![],
                    restored: false,
                });
            }
        }
        let n = nodes.len();
        let mut twin = 0;
        for i in 0..n {
            let two = !nodes[i].honest && !nodes[i].liar;
            twin += u32::from(two);
            nodes[i].sees = (0..n)
                .map(|j| {
                    !two || nodes[j].key.is_none()
                        || (j as u32 + twin).is_multiple_of(2)
                        || r.chance(30)
                })
                .collect();
        }
        Self {
            group: vec![0; n],
            nodes,
            plan,
            fix,
            r,
            now: 0,
            seq: 0,
            queue: BinaryHeap::new(),
            genesis,
            calm: false,
            finals: BTreeMap::new(),
            votes: BTreeMap::new(),
            next_tx: 0,
            report: Report::default(),
            healed_at: None,
            lies: vec![],
            wanted: vec![],
            tx_flow: true,
            tracing: std::env::var_os("BHRAM_SIM_TRACE").is_some(),
        }
    }

    fn at(&mut self, t: u64, e: Event) {
        self.seq += 1;
        self.queue.push(Reverse(Queued(t, self.seq, e)));
    }

    fn plan_events(&mut self) {
        let end = self.plan.chaos_ms;
        for i in 0..self.nodes.len() {
            let t = self.r.below(1_500);
            self.at(t, Event::Start(i));
            if self.nodes[i].liar {
                self.at(t + 500, Event::Lie(i));
            }
        }
        let honest: Vec<usize> = (0..self.nodes.len())
            .filter(|i| self.nodes[*i].honest)
            .collect();
        if self.plan.crashes {
            for _ in 0..self.r.between(1, 6) {
                let i = honest[self.r.below(honest.len() as u64) as usize];
                let t = self.r.between(1_000, end);
                let back = t + self.r.between(50, 15_000);
                self.at(t, Event::Crash(i));
                self.at(back, Event::Start(i));
            }
            // Now and then everything loses power at once.
            if self.r.chance(15) {
                let t = self.r.between(5_000, end);
                for i in 0..self.nodes.len() {
                    self.at(t, Event::Crash(i));
                    let back = t + self.r.between(50, 4_000);
                    self.at(back, Event::Start(i));
                }
            }
        }
        let voters: Vec<usize> = honest
            .iter()
            .copied()
            .filter(|i| self.nodes[*i].key.is_some())
            .collect();
        for i in voters.into_iter().take(self.plan.restores) {
            let t = self.r.between(2_000, end);
            self.at(0, Event::Backup(i));
            for _ in 0..3 {
                let copy = self.r.below(t);
                self.at(copy, Event::Backup(i));
            }
            // Moments before is the hardest case: same height, votes gone.
            let copy = t.saturating_sub(self.r.below(6_000));
            self.at(copy, Event::Backup(i));
            self.at(t, Event::Restore(i));
        }
        if self.plan.partitions {
            for _ in 0..self.r.between(1, 4) {
                let t = self.r.between(1_000, end);
                let until = t + self.r.between(500, 25_000);
                self.at(t, Event::Split);
                self.at(until, Event::Join);
            }
        }
        for (t, step) in self.plan.script.clone() {
            self.at(t, Event::Script(step));
        }
        if self.plan.joiners > 0 {
            self.plan_bonds();
            self.at(1_000, Event::Wanted);
        }
        self.at(700, Event::Tx);
        self.at(end, Event::Heal);
    }

    /// Each joiner's owner draws the minimum bond from the faucet, a second
    /// wallet draws the fee and pays it to him, and one transaction bonds
    /// it all.
    fn plan_bonds(&mut self) {
        let net = self.genesis.hash();
        let hundred = Amount::from_micro(100_000_000).expect("amount");
        for j in 0..self.plan.joiners {
            let validator = self.fix.keys[self.plan.n + j].clone();
            let owner = self.fix.claims[59 - 2 * j].clone();
            let payer = self.fix.claims[58 - 2 * j].clone();
            let mut inputs = Vec::new();
            for (who, count) in [(&owner, 10), (&payer, 1)] {
                for nonce in 0..count {
                    let p = Payload::Faucet {
                        to: who.commit(),
                        amount: hundred,
                        nonce,
                    };
                    let mut tx = Tx::new(net, p, vec![], vec![], Amount::ZERO, 0);
                    tx.sign(who).expect("sign");
                    inputs.push(TxIn {
                        note: NoteId::from_tx(&tx.hash(), 0),
                        unlock: Unlock::Key,
                    });
                    self.wanted.push(tx);
                }
            }
            // One payment spends the money of one owner, so the second
            // wallet pays the first. Both are voted on.
            let fee = Amount::from_micro(1_000_000).expect("amount");
            let gift = TxOut {
                value: Amount::from_micro(99_000_000).expect("amount"),
                owner: owner.commit(),
                lock: None,
            };
            let last = inputs.split_off(10);
            let mut pay = Tx::new(net, Payload::Transfer, last, vec![gift], fee, 0);
            pay.last_epoch = 100;
            pay.sign(&payer).expect("sign");
            inputs.push(TxIn {
                note: NoteId::from_tx(&pay.hash(), 0),
                unlock: Unlock::Key,
            });
            self.wanted.push(pay);
            let p = Payload::Bond {
                validator: validator.commit(),
                owner: owner.commit(),
                amount: Amount::from_micro(1_000_000_000).expect("amount"),
                chain: *self.fix.signers[self.plan.n + j]
                    .chain(1, JOIN_HEIGHT)
                    .public(),
            };
            let change = TxOut {
                value: Amount::from_micro(98_000_000).expect("amount"),
                owner: owner.commit(),
                lock: None,
            };
            let mut tx = Tx::new(net, p, inputs, vec![change], fee, 0);
            tx.last_epoch = 100;
            for k in [&validator, &owner] {
                tx.sign(k).expect("sign");
            }
            self.wanted.push(tx);
        }
    }

    fn go(&mut self) -> Result<(), Failure> {
        self.plan_events();
        // Long enough for the slowest rounds to pass after healing.
        let deadline = self.plan.chaos_ms + 900_000;
        while let Some(Reverse(Queued(t, _, e))) = self.queue.pop() {
            self.now = t;
            if t > deadline {
                break;
            }
            self.event(e)?;
            if self.done() {
                self.report.sim_ms = self.now;
                return self.finish();
            }
        }
        let heights = self.heights();
        let status = self
            .nodes
            .iter()
            .map(|n| match &n.engine {
                Some(e) => format!("{:?} mute {:?}", e.status(), e.mute()),
                None => "off".into(),
            })
            .collect();
        Err(Failure::NoProgress { heights, status })
    }

    fn heights(&self) -> Vec<u64> {
        self.nodes
            .iter()
            .map(|n| n.disk.0.borrow().blocks.len() as u64)
            .collect()
    }

    fn done(&mut self) -> bool {
        let Some((healed, start)) = self.healed_at else {
            return false;
        };
        let top = self.finals.keys().next_back().copied().unwrap_or(0);
        if top > start && self.report.recovery_ms == 0 {
            self.report.recovery_ms = (self.now - healed).max(1);
        }
        self.nodes
            .iter()
            .filter(|n| n.honest)
            .all(|n| n.disk.0.borrow().blocks.len() as u64 >= start + self.plan.blocks_after)
    }

    fn finish(&mut self) -> Result<(), Failure> {
        // Everybody honest has the same history and the same state.
        let common = self
            .nodes
            .iter()
            .filter(|n| n.honest)
            .map(|n| n.disk.0.borrow().blocks.len())
            .min()
            .unwrap_or(0);
        let mut replay = Ledger::genesis(&self.genesis).map_err(|_| Failure::StateDiffers)?;
        let any = self
            .nodes
            .iter()
            .find(|n| n.honest)
            .ok_or(Failure::StateDiffers)?;
        let blocks = any.disk.0.borrow().blocks[..common].to_vec();
        for b in &blocks {
            let beside = Beside {
                body: b.body.clone(),
                ..Beside::default()
            };
            replay
                .apply_block(&b.block, Parent::Proven, &beside)
                .map_err(|_| Failure::StateDiffers)?;
        }
        replay.audit().map_err(|_| Failure::StateDiffers)?;
        for n in self.nodes.iter().filter(|n| n.honest) {
            let d = n.disk.0.borrow();
            if d.blocks[common - 1].block.header.state_root != replay.state_root() {
                return Err(Failure::StateDiffers);
            }
            self.report.evidence += *n.pool.evidence.borrow();
        }
        for v in replay.validator_info().iter().filter(|v| v.banned) {
            self.report.banned += 1;
            let honest = self
                .nodes
                .iter()
                .any(|n| n.honest && n.key.as_ref().is_some_and(|k| k.commit() == v.id));
            if honest {
                return Err(Failure::HonestBanned);
            }
        }
        self.report.joined = replay
            .validator_info()
            .iter()
            .filter(|v| v.weight > 0 && !v.founding)
            .count() as u64;
        self.report.height = common as u64;
        self.report.epochs = replay.epoch();
        Ok(())
    }

    fn clock(&self, i: usize) -> Now {
        Now {
            mono_ms: self.now,
            wall_ms: (T0 + self.now).saturating_add_signed(self.nodes[i].skew),
        }
    }

    fn event(&mut self, e: Event) -> Result<(), Failure> {
        match e {
            Event::Deliver { to, from, msg } => {
                if self.nodes[to].engine.is_none() {
                    return Ok(());
                }
                self.report.messages += 1;
                let msg = if self.plan.bytes {
                    match Msg::from_bytes(&msg.to_bytes()) {
                        Ok(m) => {
                            assert_eq!(m, *msg);
                            m
                        }
                        // What a liar sends need not even be well formed.
                        Err(_) if !self.nodes[from].honest => return Ok(()),
                        Err(e) => panic!("own message does not decode: {e}"),
                    }
                } else {
                    (*msg).clone()
                };
                match &msg {
                    Msg::ProbeReply(r) => self.trace(|| {
                        let seen = r.seen.as_ref().map(|v| (v.height, v.round, v.kind));
                        format!("{to} hears from {from}: height {}, saw {seen:?}", r.height)
                    }),
                    Msg::Vote(v) | Msg::Proposal(v, _) => self.trace(|| {
                        format!(
                            "{to} gets {:?} h{} r{} of {from}",
                            v.kind, v.height, v.round
                        )
                    }),
                    _ => {}
                }
                if let (true, Msg::Probe { nonce, .. }) = (self.nodes[to].liar, &msg) {
                    self.lie_about_place(to, from, *nonce);
                }
                if let Msg::Pay(g) = msg {
                    let honest = self.nodes[from].honest;
                    return self.ballot(to, |v, l, now| {
                        let r = v.handle(l, now, peer(from), g);
                        assert!(!honest || r.is_ok(), "an honest vote is refused: {r:?}");
                    });
                }
                self.call(to, |e, now| e.handle(now, peer(from), msg))
            }
            Event::Wake(i) => {
                if self.nodes[i].wake > self.now {
                    return Ok(());
                }
                self.nodes[i].wake = u64::MAX;
                self.call(i, |e, now| e.tick(now))
            }
            Event::Ballot(i) => {
                if self.nodes[i].engine.is_none() || self.nodes[i].beat > self.now {
                    return Ok(());
                }
                self.nodes[i].beat = self.now + BALLOT_MS;
                self.at(self.now + BALLOT_MS, Event::Ballot(i));
                self.ballot(i, |v, l, now| v.tick(l, now))?;
                // A record that is due waits for the engine to look.
                let due = self.nodes[i].engine.as_ref().is_some_and(|e| e.app.has_work());
                if due {
                    self.call(i, |e, now| e.tick(now))?;
                }
                Ok(())
            }
            Event::Crash(i) => {
                // Half of the crashes hit in the middle of a write.
                if self.r.chance(50) && self.nodes[i].engine.is_some() && !self.calm {
                    let n = self.r.below(12) as u32;
                    self.nodes[i].disk.0.borrow_mut().fuse = Some(n);
                } else {
                    self.crash(i);
                }
                Ok(())
            }
            Event::Start(i) => {
                if self.nodes[i].disk.0.borrow().fuse.is_some() {
                    self.crash(i);
                }
                if self.nodes[i].engine.is_none() {
                    self.start(i)?;
                }
                Ok(())
            }
            Event::Backup(i) => {
                self.trace(|| format!("{i} backup"));
                let copy = self.nodes[i].disk.copy();
                self.nodes[i].backups.push(copy);
                Ok(())
            }
            Event::Restore(i) => {
                let copies = self.nodes[i].backups.len() as u64;
                if copies > 0 {
                    // Any age: often the newest, sometimes an empty disk.
                    let k = self.r.below(copies) as usize;
                    let old = self.nodes[i].backups[k].clone();
                    self.trace(|| format!("{i} disk set back to height {}", old.blocks.len()));
                    self.crash(i);
                    let disk = Disk::from(old);
                    self.nodes[i].pool.disk = disk.clone();
                    self.nodes[i].disk = disk;
                    self.nodes[i].restored = true;
                    self.report.restores += 1;
                    let t = self.now + self.r.between(50, 3_000);
                    self.at(t, Event::Start(i));
                }
                Ok(())
            }
            Event::Split => {
                if !self.calm {
                    let parts = self.r.between(2, 3);
                    for g in 0..self.group.len() {
                        self.group[g] = self.r.below(parts) as u8;
                    }
                }
                Ok(())
            }
            Event::Join => {
                self.group.iter_mut().for_each(|g| *g = 0);
                Ok(())
            }
            Event::Tx => self.new_tx(),
            Event::Wanted => {
                let next: Vec<Tx> = self.wanted.iter().take(9).cloned().collect();
                for i in 0..self.nodes.len() {
                    if self.nodes[i].engine.is_none() {
                        continue;
                    }
                    for tx in &next {
                        if tx.last_epoch > 0 {
                            // Refused as long as its notes are not there.
                            let tx = Arc::new(tx.clone());
                            self.ballot(i, |v, l, _| {
                                let _ = v.pay(l, tx, true);
                            })?;
                            continue;
                        }
                        let known = self.nodes[i].pool.txs.borrow().contains(tx);
                        if !known {
                            self.nodes[i].pool.txs.borrow_mut().push(tx.clone());
                        }
                    }
                    self.call(i, |e, now| e.tick(now))?;
                }
                if !self.wanted.is_empty() {
                    self.at(self.now + 2_500, Event::Wanted);
                }
                Ok(())
            }
            Event::Script(step) => {
                match step {
                    Step::Backup(i) => return self.event(Event::Backup(i)),
                    Step::Restore(i) => return self.event(Event::Restore(i)),
                    Step::Split(a) => {
                        self.group = (0..self.nodes.len())
                            .map(|i| u8::from(a >> i & 1 == 1))
                            .collect();
                    }
                    Step::Join => self.group.iter_mut().for_each(|g| *g = 0),
                    Step::Off(i) => self.crash(i),
                    Step::On(i) => self.start(i)?,
                    Step::NoTxs => self.tx_flow = false,
                    Step::Txs => {
                        self.tx_flow = true;
                        self.at(self.now + 1, Event::Tx);
                    }
                }
                Ok(())
            }
            Event::Lie(i) => {
                self.lie(i);
                let t = self.now + self.r.between(200, 2_500);
                if !self.calm {
                    self.at(t, Event::Lie(i));
                }
                Ok(())
            }
            Event::Heal => {
                self.calm = true;
                self.group.iter_mut().for_each(|g| *g = 0);
                for i in 0..self.nodes.len() {
                    let fused = self.nodes[i].disk.0.borrow().fuse.is_some();
                    if fused {
                        self.crash(i);
                    }
                    if self.nodes[i].engine.is_none() {
                        self.at(self.now + 10, Event::Start(i));
                    }
                }
                let top = self.finals.keys().next_back().copied().unwrap_or(0);
                self.healed_at = Some((self.now, top));
                Ok(())
            }
        }
    }

    fn crash(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        if node.engine.take().is_some() {
            self.report.crashes += 1;
        }
        let now = self.now;
        if self.tracing {
            eprintln!("{now:>7} {i} stops");
        }
        node.disk.power_loss(&mut self.r);
        node.pool.txs.borrow_mut().clear();
        node.wake = u64::MAX;
    }

    fn start(&mut self, i: usize) -> Result<(), Failure> {
        let mut entropy = [0u8; 32];
        entropy.iter_mut().for_each(|b| *b = self.r.next() as u8);
        let now = self.clock(i);
        let n = &self.nodes[i];
        let kept = n.disk.0.borrow().ledger.clone();
        // The kept state is only a shortcut; one start in five rebuilds
        // everything from the blocks.
        let app = match kept {
            Some(l) if !self.r.chance(20) => LedgerApp::resume(l, n.disk.clone(), n.pool.clone()),
            _ => LedgerApp::open(&self.genesis, n.disk.clone(), n.pool.clone()),
        };
        let fail = |why: String| Failure::Stopped { node: i, why };
        let mut app = app.map_err(fail)?;
        // As a node does: a key that had a seat has written something.
        let book = n.disk.0.borrow().book.clone();
        let sat = n.key.as_ref().is_some_and(|k| {
            let r = app.ledger.records();
            r.newest() > 0 && r.key_was_used(&k.commit())
        });
        let copy = if sat && book.is_empty() {
            Copy::Restored
        } else {
            Copy::Newest
        };
        app.votes = Ballots::new(n.key.clone(), book, copy, &app.ledger);
        let e = Engine::new(
            app,
            n.signer.clone(),
            n.disk.clone(),
            Config::default(),
            now,
            entropy,
        )
        .map_err(|e| fail(e.to_string()))?;
        self.trace(|| {
            format!(
                "{i} starts at height {}",
                self.nodes[i].disk.0.borrow().blocks.len()
            )
        });
        self.nodes[i].engine = Some(e);
        self.at(self.now + BALLOT_MS, Event::Ballot(i));
        self.call(i, |e, now| e.tick(now))
    }

    /// The votes on payments and the reports of an epoch, which run beside
    /// the engine: takes what came, and sends only what is written.
    fn ballot(
        &mut self,
        i: usize,
        f: impl FnOnce(&mut Ballots, &Ledger, u64),
    ) -> Result<(), Failure> {
        let wall = self.clock(i).wall_ms;
        let disk = self.nodes[i].disk.clone();
        let Some(engine) = self.nodes[i].engine.as_mut() else {
            return Ok(());
        };
        let app = &mut engine.app;
        f(&mut app.votes, &app.ledger, wall);
        let out = app.votes.take(&app.ledger);
        if !out.write().is_empty() && disk.write_book(out.write()).is_err() {
            return self.power_gone(i);
        }
        let done = out.written();
        for proof in done.evidence {
            let p = Payload::EchoEvidence(proof);
            let tx = Tx::new(self.genesis.hash(), p, vec![], vec![], Amount::ZERO, 0);
            if app.ledger.check_tx(&tx).is_ok() {
                app.txs.add(tx);
            }
        }
        for (to, g) in done.send {
            let m = Arc::new(Msg::Pay(g));
            for j in 0..self.nodes.len() {
                if j != i && to.is_none_or(|p| usize::from(p[0]) == j) {
                    self.carry(i, j, m.clone());
                }
            }
        }
        Ok(())
    }

    fn power_gone(&mut self, i: usize) -> Result<(), Failure> {
        self.report.crashes_mid_write += 1;
        self.crash(i);
        let t = self.now + self.r.between(50, 10_000);
        self.at(t, Event::Start(i));
        Ok(())
    }

    fn call(
        &mut self,
        i: usize,
        f: impl FnOnce(&mut Node, Now) -> Result<Vec<Output>, Fatal>,
    ) -> Result<(), Failure> {
        let now = self.clock(i);
        let Some(engine) = self.nodes[i].engine.as_mut() else {
            return Ok(());
        };
        let quiet = engine.mute();
        let out = f(engine, now);
        let next = engine.next_deadline().max(self.now + 1);
        if engine.mute() > quiet && self.nodes[i].restored {
            self.report.silenced += 1;
        }
        let out = match out {
            Ok(o) => o,
            Err(_) if self.nodes[i].disk.0.borrow().blown => {
                return self.power_gone(i);
            }
            Err(_) if !self.nodes[i].honest => {
                // A cheater's copy may well meet its own contradictions.
                self.nodes[i].engine = None;
                return Ok(());
            }
            Err(Fatal::TwoFinalBlocks { height }) => return Err(Failure::TwoBlocks { height }),
            Err(e) => {
                return Err(Failure::Stopped {
                    node: i,
                    why: e.to_string(),
                })
            }
        };
        if next < self.nodes[i].wake {
            self.nodes[i].wake = next;
            self.at(next, Event::Wake(i));
        }
        for o in out {
            match o {
                Output::Final { height, hash } => {
                    if self.nodes[i].honest {
                        let known = *self.finals.entry(height).or_insert(hash);
                        if known != hash {
                            return Err(Failure::TwoBlocks { height });
                        }
                        if self.report.finals.last().is_none_or(|f| f.0 < height) {
                            let d = self.nodes[i].disk.0.borrow();
                            let txs = &d.blocks[height as usize - 1].block.txs;
                            self.report.finals.push((height, self.now, txs.len()));
                            if !self.wanted.is_empty() {
                                let body = d.blocks[height as usize - 1].body.iter();
                                let booked = body.flat_map(|b| &b.payments);
                                let done: Vec<_> = txs.iter().chain(booked).map(Tx::hash).collect();
                                self.wanted.retain(|t| !done.contains(&t.hash()));
                            }
                        }
                    }
                }
                Output::Broadcast(m) => {
                    self.watch(i, &m)?;
                    for j in 0..self.nodes.len() {
                        if j != i {
                            self.carry(i, j, m.clone());
                        }
                    }
                }
                Output::Send(p, m) => {
                    let j = usize::from(p[0]);
                    if j < self.nodes.len() {
                        self.carry(i, j, m);
                    }
                }
            }
        }
        Ok(())
    }

    /// What happened, on stderr, when `BHRAM_SIM_TRACE` is set.
    fn trace(&self, what: impl FnOnce() -> String) {
        if self.tracing {
            eprintln!("{:>7} {}", self.now, what());
        }
    }

    /// No honest node ever sends two different votes for one step, not
    /// even after a crash or an old backup.
    fn watch(&mut self, i: usize, m: &Msg) -> Result<(), Failure> {
        let (Msg::Proposal(v, _) | Msg::Vote(v)) = m else {
            return Ok(());
        };
        self.report.max_round = self.report.max_round.max(v.round);
        if !self.nodes[i].honest {
            return Ok(());
        }
        self.trace(|| {
            let b = v.block.map(|b| b.to_string());
            format!("{i} votes {:?} h{} r{} {b:?}", v.kind, v.height, v.round)
        });
        let step = (i, v.height, v.round, v.kind);
        if *self.votes.entry(step).or_insert(v.block) != v.block {
            return Err(Failure::HonestDoubleVote {
                node: i,
                height: v.height,
                round: v.round,
            });
        }
        Ok(())
    }

    fn carry(&mut self, from: usize, to: usize, msg: Arc<Msg>) {
        if self.group[from] != self.group[to]
            || !self.nodes[from].sees[to]
            || !self.nodes[to].sees[from]
        {
            return;
        }
        let (lo, hi) = self.plan.delay_ms;
        // After healing the network is merely ordinary.
        let (loss, hi) = if self.calm {
            (0, hi.min(300))
        } else {
            (self.plan.loss, hi)
        };
        if self.r.chance(loss) {
            return;
        }
        let copies = 1 + u64::from(!self.calm && self.r.chance(3));
        for _ in 0..copies {
            let t = self.now + self.r.between(lo, hi);
            self.at(
                t,
                Event::Deliver {
                    to,
                    from,
                    msg: msg.clone(),
                },
            );
        }
    }

    fn new_tx(&mut self) -> Result<(), Failure> {
        if !self.tx_flow {
            return Ok(());
        }
        // Small claims from many addresses; each can claim repeatedly.
        // The last ten addresses belong to joiners.
        let claims = &self.fix.claims[..50];
        let k = self.next_tx % claims.len();
        let nonce = (self.next_tx / claims.len()) as u64;
        self.next_tx += 1;
        let mut tx = Tx::new(
            self.genesis.hash(),
            Payload::Faucet {
                to: claims[k].commit(),
                amount: Amount::from_micro(1_000_000).expect("amount"),
                nonce,
            },
            vec![],
            vec![],
            Amount::ZERO,
            0,
        );
        tx.sign(&claims[k]).expect("sign");
        for i in 0..self.nodes.len() {
            if self.nodes[i].engine.is_some() && (self.calm || self.r.chance(80)) {
                self.nodes[i].pool.txs.borrow_mut().push(tx.clone());
                self.call(i, |e, now| e.tick(now))?;
            }
        }
        let gap = if self.calm {
            1_500
        } else {
            self.plan.tx_every_ms
        };
        let t = self.now + self.r.between(gap / 2, gap * 3 / 2);
        self.at(t, Event::Tx);
        Ok(())
    }

    /// A liar runs a real engine and also says whatever it likes under
    /// its own key.
    /// Answers a probe with a round nobody can have reached, to silence
    /// the one who asks.
    fn lie_about_place(&mut self, i: usize, to: usize, nonce: [u8; 32]) {
        let (Some(key), Some(asks)) = (self.nodes[i].key.clone(), self.nodes[to].key.clone())
        else {
            return;
        };
        let g = self.genesis.hash();
        let height = self.finals.keys().next_back().copied().unwrap_or(0);
        let round = Some(u32::MAX - self.r.below(9) as u32);
        let digest = ProbeReply::digest(&g, &nonce, &asks.commit(), height, round, &None);
        if let Ok(sig) = key.sign(SigPurpose::Handshake, &digest) {
            let reply = ProbeReply {
                nonce,
                from: key.commit(),
                height,
                round,
                seen: None,
                sig,
                proof: vec![],
            };
            self.carry(i, to, Arc::new(Msg::ProbeReply(reply)));
        }
    }

    fn lie(&mut self, i: usize) {
        let Some(key) = self.nodes[i].key.clone() else {
            return;
        };
        let g = self.genesis.hash();
        let top = self.finals.keys().next_back().copied().unwrap_or(0);
        let height = match self.r.below(5) {
            0 => top.saturating_sub(self.r.below(4)),
            1 => top + self.r.below(1 << 40),
            _ => top + 1,
        }
        .max(1);
        let round = match self.r.below(4) {
            0 => u32::MAX - self.r.below(3) as u32,
            _ => self.r.below(4) as u32,
        };
        let kind = if self.r.chance(50) {
            VoteKind::Prevote
        } else {
            VoteKind::Precommit
        };
        let block = match self.r.below(3) {
            0 => None,
            1 => Some(BlockHash([self.r.next() as u8; 32])),
            _ => self
                .votes
                .iter()
                .rev()
                .find(|(s, b)| s.1 == height && b.is_some())
                .and_then(|(_, b)| *b),
        };
        let mut lies = vec![Msg::Status {
            height: self.r.next() >> self.r.below(64),
        }];
        if let Ok(v) = Vote::sign(&key, &g, kind, height, round, block, None) {
            self.lies.push(v.clone());
            lies.push(Msg::Vote(v.clone()));
            // Certificates that prove nothing.
            let some: Vec<Vote> = self.lies.iter().rev().take(5).cloned().collect();
            lies.push(Msg::Polka(Votes(some.clone())));
            lies.push(Msg::Round {
                precommits: self.r.chance(50),
                votes: Votes(some),
            });
        }
        // Says it stands where it does not.
        if let Ok(sig) = key.sign(SigPurpose::Handshake, &Here::digest(&g, height, round)) {
            lies.push(Msg::Here(Here {
                height,
                round,
                validator: key.commit(),
                sig,
            }));
        }
        // A block that breaks the rules, or a time far off.
        let known = self.nodes[i].disk.0.borrow().blocks.last().cloned();
        let before = self.nodes[i].disk.0.borrow().blocks.len().checked_sub(2);
        let parent = before.and_then(|k| self.nodes[i].disk.0.borrow().blocks[k].commit.clone());
        if let Some(Stored { block: b, commit: Some(c), body }) = known {
            let mut bad = (*b).clone();
            match self.r.below(3) {
                0 => bad.header.state_root = Hash32([1; 32]),
                1 => bad.header.time_ms += self.r.below(1 << 36),
                _ => bad.header.height += 1,
            }
            let id = bad.hash();
            if let Ok(v) = Vote::sign(
                &key,
                &g,
                VoteKind::Proposal,
                height,
                round.min(9),
                Some(id),
                None,
            ) {
                let sigs = parent.clone().map(|c| c.split().1);
                let sealed = Sealed {
                    block: bad.clone(),
                    sigs,
                };
                lies.push(Msg::Proposal(v, Arc::new(sealed)));
            }
            let mut cert = c.clone();
            cert.block = id;
            cert.height = bad.header.height;
            lies.push(Msg::Blocks {
                tip: u64::MAX,
                blocks: vec![Stored { block: Arc::new(bad), body, commit: Some(cert) }],
            });
        }
        // What cannot be written as bytes cannot be sent.
        lies.retain(|m| Msg::from_bytes(&m.to_bytes()).is_ok());
        for j in 0..self.nodes.len() {
            if j == i {
                continue;
            }
            for m in &lies {
                if self.r.chance(60) {
                    self.carry(i, j, Arc::new(m.clone()));
                }
            }
            // Answers a probe nobody can check in time: a huge height.
            let nonce = [self.r.next() as u8; 32];
            let to = self.nodes[j]
                .key
                .as_ref()
                .map(|k| k.commit())
                .unwrap_or_default();
            let digest = ProbeReply::digest(&g, &nonce, &to, u64::MAX, None, &None);
            if let Ok(sig) = key.sign(SigPurpose::Handshake, &digest) {
                let r = ProbeReply {
                    nonce,
                    from: key.commit(),
                    height: u64::MAX,
                    round: None,
                    seen: None,
                    sig,
                    proof: vec![],
                };
                self.carry(i, j, Arc::new(Msg::ProbeReply(r)));
            }
        }
    }
}

fn peer(i: usize) -> PeerId {
    let mut p = [0; 32];
    p[0] = i as u8;
    p
}
