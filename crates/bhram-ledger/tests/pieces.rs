//! History in pieces, through the ledger: what the chain seals can be
//! restored from any third, and the duty asks for exactly that.

mod common;
use bhram_core::*;
use bhram_ledger::duty::{Challenge, Lane, Record};
use bhram_ledger::params::*;
use bhram_ledger::*;
use bhram_pieces::{restore, DATA};
use common::*;

const EPOCH: u64 = 10 * 60_000;

/// Four starters and stakes of these sizes, active from the next epoch.
/// Keys (3,i) own them, keys (7,i) answer for them.
fn staked(sizes: &[u64]) -> (Chain, Vec<Hash32>) {
    let mut c = Chain::new(4, EPOCH);
    let mut ids = Vec::new();
    for (i, size) in sizes.iter().enumerate() {
        let k = key(3, i as u8);
        c.fund(&k, size / 100 + 1);
        let p = Payload::Stake {
            owner: k.commit(),
            amount: bhram(*size),
        };
        let tx = c.act(&k, p, &[], &[]);
        let id = Hash32(tx.hash().0);
        c.block(MIN_BLOCK_MS, &[tx]);
        c.bind(&k, id, &key(7, i as u8));
        ids.push(id);
    }
    let next = c.ledger.epoch() + 1;
    c.until_epoch(next);
    (c, ids)
}
fn duty_pay(c: &Chain, k: &KeyPair) -> u64 {
    let e = c.last_receipt.clone().unwrap().epoch.unwrap();
    e.payouts
        .iter()
        .filter(|p| p.reason == PayoutReason::Duty && p.note.owner == k.commit())
        .map(|p| p.note.value.micro())
        .sum()
}
fn close(c: &mut Chain) -> EpochSummary {
    let now = c.ledger.epoch();
    while c.ledger.epoch() == now {
        c.beat();
    }
    c.last_receipt.clone().unwrap().epoch.unwrap()
}

/// The chain's own seal, 32 random columns and nothing else: the very
/// blocks come back, with their hashes.
#[test]
fn every_closed_epoch_comes_back_from_any_third() {
    let (mut c, _) = staked(&[300, 100]);
    c.until_epoch(4);
    c.beat();
    let mut r = Rng(1);
    let mut records: Vec<Record> = Vec::new();
    let mut h = 1;
    while let Some(e) = c.ledger.epoch_of(h) {
        let all = c.columns(Lane::Records, &e);
        assert_eq!(e.records.seal, bhram_pieces::Seal::of(&all.columns).unwrap());
        let mut names: Vec<u8> = (0..96).collect();
        while names.len() > DATA {
            names.swap_remove(r.below(names.len() as u64) as usize);
        }
        let held: Vec<(u8, &[u8])> = names
            .iter()
            .map(|n| (*n, all.columns[usize::from(*n)].as_slice()))
            .collect();
        let back = restore(&e.records.seal, &held).unwrap();
        assert_eq!(back.items.len() as u64, e.blocks);
        records.extend(back.items.iter().map(|i| Record::from_bytes(i).unwrap()));
        h += e.blocks;
    }
    assert!(records.len() > 10);
    // The header of each block is in the record after it.
    let headers: Vec<_> = records.iter().skip(1).map(|r| r.header_before.clone()).collect();
    assert!(records[0].header_before.is_none());
    for ((r, header), (b, _)) in records.into_iter().zip(headers).zip(&c.blocks) {
        assert_eq!(r.block(header.unwrap()).unwrap(), *b);
    }
}

#[test]
fn a_wrong_answer_is_refused_whatever_is_wrong_with_it() {
    let (c, ids) = staked(&[300]);
    let a = key(7, 0);
    let good = c.duty(&a, ids[0]).unwrap();
    c.ledger.check_tx(&good).unwrap();
    let Payload::DutyAnswer { answer, epoch, .. } = &good.payload else {
        panic!()
    };
    let why = |answer: Vec<u8>| {
        let p = Payload::DutyAnswer {
            stake: ids[0],
            epoch: *epoch,
            answer,
        };
        c.why(&c.signed(p, vec![], vec![], 0, &[&a]))
    };
    for i in 0..answer.len() {
        let mut bad = answer.clone();
        bad[i] ^= 1 << (i % 8);
        assert!(matches!(why(bad), Error::Duty(_) | Error::Core(_)), "byte {i}");
    }
    let mut long = answer.clone();
    long.push(0);
    assert!(matches!(why(long), Error::Duty(_)));
    // No answer at all to one question, and no check.
    assert!(matches!(why(vec![0; 5]), Error::Duty(_)));
}

/// Somebody who keeps another column of the same epoch cannot answer.
#[test]
fn only_the_asked_column_answers() {
    let (c, ids) = staked(&[300]);
    let ask = c.ledger.challenge(&ids[0]).unwrap();
    assert_eq!(ask.questions.len(), 1, "no raw proof has been made yet");
    let with = |shift: u8| {
        ask.answer(|q| {
            let all = c.columns(q.lane, &q.record);
            let (column, beside) = all.column((q.column + shift) % 96)?;
            bhram_pieces::CellProof::build(column, &beside, q.cell).ok()
        }, None)
    };
    assert!(with(0).is_some());
    assert!((1..96).all(|s| with(s).is_none()));
}

/// The others do not get what a silent stake leaves: refusing somebody a
/// piece must not pay.
#[test]
fn a_silent_stake_raises_nobodys_pay() {
    let (mut c, ids) = staked(&[300, 100]);
    let (a, b) = (key(3, 0), key(3, 1));
    let (da, db) = (key(7, 0), key(7, 1));
    let both = [c.duty(&da, ids[0]).unwrap(), c.duty(&db, ids[1]).unwrap()];
    c.block(MIN_BLOCK_MS, &both);
    let e = close(&mut c);
    let (a1, b1) = (duty_pay(&c, &a), duty_pay(&c, &b));
    assert!(a1.abs_diff(3 * b1) <= 3 && b1 > 0);

    let alone = c.duty(&db, ids[1]).unwrap();
    c.block(MIN_BLOCK_MS, &[alone]);
    let f = close(&mut c);
    assert_eq!(duty_pay(&c, &a), 0);
    let b2 = duty_pay(&c, &b);
    // A quarter of the duty share as before; the pool falls very slowly.
    assert!(b2 <= b1 + 1 && b2 + 1 + b1 / 1000 >= b1, "{b1} {b2}");
    assert!(f.issued + a1 <= e.issued + 3, "the rest was never issued");
    assert_eq!(c.ledger.audit(), Ok(()));
}

/// Load follows the stake, an epoch late, and more columns include the
/// earlier ones.
#[test]
fn how_much_a_stake_keeps() {
    let (mut c, ids) = staked(&[300, 10]);
    // Before any stake was counted: everything.
    assert_eq!(c.ledger.duty_load(&ids[1]), Some(32));
    c.until_epoch(c.ledger.epoch() + 1);
    assert_eq!(c.ledger.duty_load(&ids[0]), Some(32));
    assert_eq!(c.ledger.duty_load(&ids[1]), Some(32), "too few to share");
    let k = key(3, 9);
    c.fund(&k, 7);
    let now = c.ledger.epoch();
    for _ in 0..60 {
        let p = Payload::Stake {
            owner: k.commit(),
            amount: bhram(10),
        };
        let tx = c.act(&k, p, &[], &[]);
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    assert_eq!(c.ledger.epoch(), now);
    c.until_epoch(now + 1);
    assert_eq!(c.ledger.duty_load(&ids[1]), Some(32), "an epoch of grace");
    c.until_epoch(now + 2);
    // 61 small ones: 12.6 columns each. The large one keeps everything.
    assert_eq!(c.ledger.duty_load(&ids[1]), Some(16));
    assert_eq!(c.ledger.duty_load(&ids[0]), Some(32));
    let e = c.ledger.epoch_of(1).unwrap();
    assert_eq!(e.columns_of(&ids[1], 16), e.columns_of(&ids[1], 32)[..16]);
    assert_eq!(c.ledger.duty_load(&Hash32([1; 32])), None);
}

/// Every cell of every closed epoch can be asked for, and every answer
/// built from the blocks is accepted.
#[test]
fn questions_reach_all_epochs() {
    let (mut c, ids) = staked(&[300]);
    let a = key(7, 0);
    let mut epochs = std::collections::BTreeSet::new();
    for _ in 0..12 {
        c.until_epoch(c.ledger.epoch() + 1);
        let ask: Challenge = c.ledger.challenge(&ids[0]).unwrap();
        let q = ask.questions[0];
        assert!(q.cell < q.record.records.seal.cells());
        assert!(q.record.epoch < c.ledger.epoch());
        epochs.insert(q.record.epoch);
        let tx = c.duty(&a, ids[0]).unwrap();
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    assert!(epochs.len() > 3, "{epochs:?}");
}

/// A node that stops in the middle of an epoch and starts from its
/// snapshot seals the same columns.
#[test]
fn a_snapshot_carries_the_open_columns() {
    let (mut c, _) = staked(&[300]);
    c.beat();
    let head = c.blocks.last().unwrap().0.header.clone();
    let mut again = Ledger::restore(&c.genesis, &c.ledger.snapshot(), &head).unwrap();
    let from = c.blocks.len();
    c.until_epoch(c.ledger.epoch() + 1);
    for i in from..c.blocks.len() {
        again.apply_block(&c.blocks[i].0, Parent::Proven).unwrap();
    }
    assert_eq!(again.state_root(), c.ledger.state_root());
    assert_eq!(again.epoch_of(1), c.ledger.epoch_of(1));
}

/// The duty key answers and can do nothing else; the owner alone names it,
/// changes it and gets the pay.
#[test]
fn a_duty_key_can_only_answer() {
    let (mut c, ids) = staked(&[300]);
    let (owner, duty, other) = (key(3, 0), key(7, 0), key(7, 5));
    assert_eq!(c.ledger.stake_info()[0].duty, Some(duty.commit()));
    let why = |c: &Chain, by: &KeyPair| {
        let tx = c.duty(by, ids[0]).unwrap();
        c.why(&tx)
    };
    // Not somebody else's, and not even the owner's own.
    assert_eq!(why(&c, &other), Error::NotOwner);
    assert_eq!(why(&c, &owner), Error::NotOwner);
    // The duty key moves neither the stake nor itself. Its own coins only
    // pay the fee here.
    c.fund(&duty, 1);
    let free = c.act(&duty, Payload::Unstake { id: ids[0] }, &[], &[]);
    assert_eq!(c.why(&free), Error::NotOwner);
    let key = other.commit();
    let p = Payload::DutyKey { stake: ids[0], key };
    assert_eq!(c.why(&c.act(&duty, p, &[], &[])), Error::NotOwner);
    // It answers without any coin, and the owner is paid.
    let tx = c.duty(&duty, ids[0]).unwrap();
    assert!(tx.inputs.is_empty() && tx.fee.is_zero());
    c.block(MIN_BLOCK_MS, &[tx]);
    close(&mut c);
    assert!(duty_pay(&c, &owner) > 0);
    assert_eq!(duty_pay(&c, &duty), 0);
    // A new key ends the old one at once, zero ends both.
    c.bind(&owner, ids[0], &other);
    assert_eq!(why(&c, &duty), Error::NotOwner);
    c.ledger.check_tx(&c.duty(&other, ids[0]).unwrap()).unwrap();
    let p = Payload::DutyKey {
        stake: ids[0],
        key: OwnerCommit::ZERO,
    };
    let tx = c.act(&owner, p, &[], &[]);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.ledger.stake_info()[0].duty, None);
    assert_eq!(why(&c, &other), Error::NotOwner);
}
