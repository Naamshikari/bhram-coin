//! Paid checking through the ledger, with a small module whose proofs are
//! hash chains: honest members are paid, those who only say they checked
//! are found out, and a verifier that misses faults raises the alarm.

mod common;
use bhram_core::hash::tagged_hash;
use bhram_core::*;
use bhram_ledger::checking::{CheckTask, PENALTY_EPOCHS};
use bhram_ledger::duty::{Lane, Record};
use bhram_ledger::module::*;
use bhram_ledger::params::*;
use bhram_ledger::{Error, Genesis, Ledger, Parent, PayoutReason, Result};
use bhram_pieces::check::Trace;
use common::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const EPOCH: u64 = 5 * HEARTBEAT_MS;
const LINKS: usize = 8;

/// Kind 43 carries a proof of its body and does nothing.
#[derive(Default)]
struct Toy {
    blind: AtomicBool,
    history: bool,
}
fn prove(statement: &[u8]) -> Vec<u8> {
    let mut h = tagged_hash("toy", &[statement]);
    let mut out = Vec::new();
    for _ in 0..LINKS {
        out.extend_from_slice(&h);
        h = tagged_hash("toy", &[&h]);
    }
    out
}
impl Module for Toy {
    fn id(&self) -> ModuleId {
        ModuleId::Offline
    }
    fn version(&self) -> u16 {
        1
    }
    fn kinds(&self) -> &[u8] {
        &[43]
    }
    fn takes_proof(&self, _: u8) -> bool {
        true
    }
    fn keeps_proof(&self, _: u8) -> bool {
        self.history
    }
    fn quote(&self, _: &View<'_>, _: &Tx, _: u8, _: &[u8]) -> Result<Quote> {
        Ok(Quote::default())
    }
    fn apply(&self, _: &mut Cx<'_>, tx: &Tx, _: u8, body: &[u8]) -> Result<()> {
        match &tx.proof {
            ModuleProof::Raw(p) if *p == prove(body) => Ok(()),
            _ => Err(Error::Module("proof".into())),
        }
    }
    fn held(&self, _: &Store) -> Result<u128> {
        Ok(0)
    }
    fn statement(&self, tx: &Tx) -> Option<Vec<u8>> {
        match &tx.payload {
            Payload::Module { body, .. } => Some(body.clone()),
            _ => None,
        }
    }
    fn trace(&self, key: &Hash32, statement: &[u8], proof: &[u8]) -> Option<Trace> {
        let mut want = tagged_hash("toy", &[statement]);
        let mut values = tagged_hash("toy-trace", &[&key.0, &want]);
        let mut accepted = true;
        for link in proof.chunks(32) {
            values = tagged_hash("toy-trace", &[&values, link]);
            if link != want && !self.blind.load(Ordering::Relaxed) {
                accepted = false;
                break;
            }
            want = tagged_hash("toy", &[link]);
        }
        Some(Trace {
            accepted,
            values: Hash32(values),
        })
    }
}

/// `n` stakes with duty keys, some proofs in the chain, and epochs until
/// there is something to check.
fn world(n: u8) -> (Chain, Arc<Toy>, Vec<Hash32>) {
    world_with(n, Toy::default())
}
fn world_with(n: u8, toy: Toy) -> (Chain, Arc<Toy>, Vec<Hash32>) {
    let toy = Arc::new(toy);
    let mut c = Chain::new(4, EPOCH);
    let genesis = Genesis {
        modules: vec![ModuleVersion::of(toy.as_ref())],
        ..c.genesis.clone()
    };
    c.ledger = Ledger::genesis_with(&genesis, vec![toy.clone()]).unwrap();
    c.genesis = genesis;
    let mut ids = Vec::new();
    for i in 0..n {
        let k = key(3, i);
        c.fund(&k, 2);
        let p = Payload::Stake {
            owner: k.commit(),
            amount: bhram(50),
        };
        let tx = c.act(&k, p, &[], &[]);
        let id = Hash32(tx.hash().0);
        c.block(MIN_BLOCK_MS, &[tx]);
        c.bind(&k, id, &key(7, i));
        ids.push(id);
    }
    let payer = key(3, 100);
    c.fund(&payer, 1);
    for i in 0..5u8 {
        let body = vec![i; 40];
        let mut tx = c.act(&payer, Payload::Module { kind: 43, body: body.clone() }, &[], &[]);
        tx.proof = ModuleProof::Raw(prove(&body));
        c.block(MIN_BLOCK_MS, &[tx]);
        let next = c.ledger.epoch() + 1;
        c.until_epoch(next);
    }
    while c.ledger.challenge(&ids[0]).unwrap().check.is_none() {
        c.beat();
    }
    let next = c.ledger.epoch() + 1;
    c.until_epoch(next);
    (c, toy, ids)
}
fn shows(c: &Chain) -> Vec<Tx> {
    let one = |d: bhram_ledger::checking::DueShow| {
        let (payload, proof) = d.payload(&c.check_items(&d.record)).unwrap();
        let mut tx = Tx::new(c.net(), payload, vec![], vec![], Amount::ZERO, 0);
        tx.proof = proof;
        tx
    };
    c.ledger.due_shows().into_iter().map(one).collect()
}
/// One epoch: `lazy` members claim what they did not check. Then the paper
/// of the epoch before is shown. Gives who was paid.
fn round(c: &mut Chain, ids: &[Hash32], lazy: &[usize]) -> Vec<usize> {
    let lie = |t: &CheckTask, _: &_| {
        Some(t.claim(&Trace {
            accepted: true,
            values: Hash32::ZERO,
        }))
    };
    let now = c.ledger.epoch();
    for (i, id) in ids.iter().enumerate() {
        let d = key(7, i as u8);
        let tx = if lazy.contains(&i) {
            c.duty_claiming(&d, *id, lie)
        } else {
            c.duty(&d, *id)
        };
        c.block(MIN_BLOCK_MS, &[tx.unwrap()]);
    }
    for tx in shows(c) {
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    while c.ledger.epoch() == now {
        c.beat();
    }
    let e = c.last_receipt.clone().unwrap().epoch.unwrap();
    (0..ids.len())
        .filter(|i| {
            let owner = key(3, *i as u8).commit();
            let mut duty = e.payouts.iter().filter(|p| p.reason == PayoutReason::Duty);
            duty.any(|p| p.note.owner == owner)
        })
        .collect()
}

#[test]
fn honest_members_are_paid_and_liars_lose_it() {
    let (mut c, _, ids) = world(20);
    let all: Vec<usize> = (0..20).collect();
    // With one paper for so few members, every claim is repeated. The lie
    // is found in the epoch after, so its own epoch is still paid.
    assert_eq!(round(&mut c, &ids, &[3, 11]), all);
    let after = round(&mut c, &ids, &[]);
    let honest: Vec<usize> = all.iter().copied().filter(|i| ![3, 11].contains(i)).collect();
    assert_eq!(after, honest);
    assert_eq!(round(&mut c, &ids, &[]), honest);
    let info = c.ledger.stake_info();
    for (i, id) in ids.iter().enumerate() {
        let s = info.iter().find(|s| s.id == *id).unwrap();
        let caught = s.unpaid_until > c.ledger.epoch() + PENALTY_EPOCHS - 5;
        assert_eq!(caught, [3, 11].contains(&i), "{i}: {}", s.unpaid_until);
    }
    assert_eq!(c.ledger.alarms(ModuleId::Offline), 0);
    assert_eq!(c.ledger.audit(), Ok(()));
}

#[test]
fn a_blind_verifier_raises_the_alarm_and_harms_no_member() {
    let (mut c, toy, ids) = world(20);
    toy.blind.store(true, Ordering::Relaxed);
    let all: Vec<usize> = (0..20).collect();
    round(&mut c, &ids, &[]);
    assert_eq!(round(&mut c, &ids, &[]), all);
    assert!(c.ledger.alarms(ModuleId::Offline) > 3);
}

#[test]
fn only_the_picked_proof_can_be_shown_and_once() {
    let (mut c, _, ids) = world(3);
    round(&mut c, &ids, &[]);
    let good = shows(&c).remove(0);
    c.ledger.check_tx(&good).unwrap();
    let edits: [fn(&mut Tx); 5] = [
        |t| t.proof = ModuleProof::Raw(vec![1; 256]),
        |t| t.proof = ModuleProof::None,
        |t| t.valid_until_ms = 99,
        |t| {
            if let Payload::ShowProof { paper, .. } = &mut t.payload {
                *paper += 1;
            }
        },
        |t| {
            if let Payload::ShowProof { statement, .. } = &mut t.payload {
                statement[0] ^= 1;
            }
        },
    ];
    for edit in edits {
        let mut bad = good.clone();
        edit(&mut bad);
        assert!(c.ledger.check_tx(&bad).is_err());
    }
    c.block(MIN_BLOCK_MS, &[good.clone()]);
    assert!(c.ledger.check_tx(&good).is_err());
}

#[test]
fn an_answer_without_its_check_is_refused() {
    let (c, _, ids) = world(3);
    assert!(c.duty_claiming(&key(7, 0), ids[0], |_, _| None).is_none());
    let ask = c.ledger.challenge(&ids[0]).unwrap();
    let mut without = ask.clone();
    without.check = None;
    let answer = without
        .answer(
            |q| {
                let all = c.columns(q.lane, &q.record);
                let (column, beside) = all.column(q.column)?;
                bhram_pieces::CellProof::build(column, &beside, q.cell).ok()
            },
            None,
        )
        .unwrap();
    let p = Payload::DutyAnswer {
        stake: ids[0],
        epoch: c.ledger.epoch(),
        answer,
    };
    let tx = c.signed(p, vec![], vec![], 0, &[&key(7, 0)]);
    assert!(matches!(c.why(&tx), Error::Duty(_)));
}

/// Stop in the middle of repeated checks and go on from the snapshot.
#[test]
fn a_snapshot_carries_open_checks() {
    let (mut c, toy, ids) = world(20);
    round(&mut c, &ids, &[5]);
    for tx in shows(&c) {
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    let head = c.blocks.last().unwrap().0.header.clone();
    let bytes = c.ledger.snapshot();
    let mut again = Ledger::restore_with(&c.genesis, vec![toy], &bytes, &head).unwrap();
    let from = c.blocks.len();
    for _ in 0..4 {
        c.beat();
    }
    for (b, _) in &c.blocks[from..] {
        again.apply_block(b, Parent::Proven).unwrap();
    }
    assert_eq!(again.state_root(), c.ledger.state_root());
    let info = again.stake_info();
    assert!(info.iter().find(|s| s.id == ids[5]).unwrap().unpaid_until > 0);
}

/// A proof that is history stays whole in the record and leaves the other
/// lane alone; the blocks come back with it.
#[test]
fn a_kept_proof_is_in_the_records_for_good() {
    for history in [false, true] {
        let toy = Toy {
            history,
            ..Toy::default()
        };
        let (c, _, _) = world_with(1, toy);
        let (mut raw, mut in_proofs, mut h) = (0, 0, 1);
        while let Some(e) = c.ledger.epoch_of(h) {
            h = e.first_height + e.blocks;
            in_proofs += e.proofs.seal.len;
            let all = c.columns(Lane::Records, &e);
            let held: Vec<(u8, &[u8])> = (50..82u8)
                .map(|n| (n, all.columns[usize::from(n)].as_slice()))
                .collect();
            let back = bhram_pieces::restore(&e.records.seal, &held).unwrap();
            for i in back.items {
                let txs = Record::from_bytes(&i).unwrap().txs;
                raw += txs.iter().filter(|t| matches!(t.proof, ModuleProof::Raw(_))).count();
            }
        }
        assert_eq!((raw, in_proofs > 0), if history { (5, false) } else { (0, true) });
    }
}
