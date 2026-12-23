//! The emergency lock by vote, in a real chain. By canaries: the unit
//! test in src/emergency.rs, because nobody can open a real one.
mod common;
use bhram_core::*;
use bhram_ledger::emergency::*;
use bhram_ledger::params::*;
use bhram_ledger::{Error, Ledger};
use common::*;
use std::sync::Arc;

const EPOCH: u64 = 6 * 3600 * 1000;

fn vote(c: &Chain, v: &KeyPair, at_ms: u64) -> Tx {
    let p = Payload::EmergencyVote {
        validator: v.commit(),
        at_ms,
    };
    c.signed(p, vec![], vec![], 0, &[v])
}
fn backup(kind: u8, i: u8) -> BackupKeyPair {
    let mut s = [kind; 32];
    s[1] = i;
    BackupKeyPair::from_seed(&s, KeyRole::Wallet).unwrap()
}
/// All plain notes of `of`, by the backup key of `by`.
fn by_backup(c: &Chain, of: &KeyPair, by: (&KeyPair, &BackupKeyPair), to: &KeyPair) -> Tx {
    let notes = c.ledger.notes_of(&of.commit());
    let sum: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let inputs = notes.iter().map(|n| TxIn {
        note: n.id,
        unlock: Unlock::Key,
    });
    let out = TxOut {
        value: amt(sum - MIN_FEE_MICRO),
        owner: to.commit(),
        lock: None,
    };
    let (net, normal) = (c.net(), by.0.public().normal_hash());
    let (ins, outs) = (inputs.collect(), vec![out]);
    Tx::backup_transfer(net, normal, by.1, ins, outs, amt(MIN_FEE_MICRO), c.ledger.vote_epoch() + 100, vec![]).unwrap()
}
fn recover(c: &Chain, old: &KeyPair, key: &BackupKeyPair, new: &KeyPair) -> Tx {
    let n = c.ledger.notes_of(&old.commit())[0].clone();
    let input = TxIn {
        note: n.id,
        unlock: Unlock::Key,
    };
    let fee = amt(MIN_FEE_MICRO);
    let back = amt(n.value.micro() - MIN_FEE_MICRO);
    let normal = old.public().normal_hash();
    let to = new.commit();
    let mut tx = Tx::recover(c.net(), normal, key, to, vec![input], back, fee, c.ledger.vote_epoch() + 100, vec![]).unwrap();
    tx.sign(new).unwrap();
    tx
}
fn chain() -> (Chain, Vec<Arc<KeyPair>>) {
    let mut c = Chain::new(4, EPOCH);
    // Weight counts from the first epoch boundary on.
    c.block(EPOCH, &[]);
    c.block(HEARTBEAT_MS, &[]);
    assert_eq!(c.ledger.epoch(), 1);
    (c, (0..4).map(|i| key(1, i)).collect())
}
const ONLY_BACKUP: Error = Error::Emergency("only backup keys count now");

#[test]
fn two_thirds_lock_after_a_day_and_then_only_backup_keys_pay() {
    let (mut c, v) = chain();
    let (a, b, z) = (key(3, 1), key(3, 2), key(3, 3));
    let (old, new) = (key(3, 4), key(3, 5));
    for w in [&a, &b, &old] {
        c.fund(w, 1);
    }
    // One wallet is in the middle of a recovery.
    let tx = recover(&c, &old, &backup(3, 4), &new);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.ledger.heir(&old.commit()), old.commit());

    let now = c.ledger.time_ms();
    assert!(matches!(
        c.why(&vote(&c, &v[0], now + DAY_MS - 1)),
        Error::Emergency(_)
    ));
    assert!(matches!(
        c.why(&vote(&c, &v[0], now + 31 * DAY_MS)),
        Error::Emergency(_)
    ));
    assert!(c.ledger.check_tx(&vote(&c, &a, now + 2 * DAY_MS)).is_err());
    let at = now + DAY_MS + 60_000;
    // Three of four are needed, for one and the same time.
    let txs = [
        vote(&c, &v[0], at),
        vote(&c, &v[1], at + 1),
        vote(&c, &v[2], at),
    ];
    c.block(MIN_BLOCK_MS, &txs);
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, None);
    assert_eq!(
        c.why(&vote(&c, &v[1], at)),
        Error::Emergency("one vote a day")
    );
    // Half-way: a snapshot carries the votes.
    let head = &c.blocks.last().unwrap().0.header;
    let copy = Ledger::restore(&c.genesis, &c.ledger.snapshot(), head).unwrap();
    assert_eq!(copy.emergency(), c.ledger.emergency());
    assert_eq!(copy.emergency().votes.len(), 3);
    let last = vote(&c, &v[3], at);
    c.block(MIN_BLOCK_MS, &[last]);
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, Some(at));

    // Until then everything as before, and no backup payments.
    let early = by_backup(&c, &a, (&a, &backup(3, 1)), &z);
    assert_eq!(
        c.why(&early),
        Error::Emergency("backup payments need the lock")
    );
    let tx = c.pay(&a, &z, 5_000);
    c.block(MIN_BLOCK_MS, &[tx]);
    while c.ledger.time_ms() < at {
        c.block(EPOCH, &[]);
    }
    assert!(c.ledger.locked());

    assert_eq!(c.why(&c.pay(&b, &z, 5_000)), ONLY_BACKUP);
    assert_eq!(c.why(&c.faucet(&z, amt(5))), ONLY_BACKUP);
    assert_eq!(c.why(&c.double(&v[0], 3)), ONLY_BACKUP, "could be forged");
    let bond = c.bond(&b, &key(5, 0), bhram(50));
    assert_eq!(c.why(&bond), ONLY_BACKUP);
    let p = Payload::CancelRecovery {
        owner: old.commit(),
    };
    let cancel = c.act(&old, p, &[], &[]);
    assert_eq!(c.why(&cancel), ONLY_BACKUP);

    // The waiting recovery holds now: the old wallet's notes obey the
    // backup key of the new owner and no longer their own.
    assert_eq!(c.ledger.heir(&old.commit()), new.commit());
    let own = by_backup(&c, &old, (&old, &backup(3, 4)), &z);
    assert!(matches!(c.why(&own), Error::Spend(_)));
    let heirs = by_backup(&c, &old, (&new, &backup(3, 5)), &z);
    // Nobody else's.
    let theft = by_backup(&c, &b, (&a, &backup(3, 1)), &z);
    assert!(matches!(c.why(&theft), Error::Spend(_)));
    let good = by_backup(&c, &b, (&b, &backup(3, 2)), &z);
    let before = c.balance(&z);
    let sum = c.balance(&b) + c.balance(&old);
    c.block(MIN_BLOCK_MS, &[heirs, good]);
    assert_eq!(c.balance(&z), before + sum - 2 * MIN_FEE_MICRO);
    // A recovery asked for now holds at once.
    let tx = recover(&c, &z, &backup(3, 3), &key(3, 6));
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.ledger.heir(&z.commit()), key(3, 6).commit());
    // Blocks and epochs go on.
    let e = c.ledger.epoch();
    c.block(EPOCH, &[]);
    c.block(HEARTBEAT_MS, &[]);
    assert!(c.ledger.epoch() > e);
}

/// Seven equal validators: five are more than two thirds, four are not.
#[test]
fn five_of_seven_lock_and_four_do_not() {
    let mut c = Chain::new(7, EPOCH);
    c.block(EPOCH, &[]);
    c.block(HEARTBEAT_MS, &[]);
    let v: Vec<_> = (0..7).map(|i| key(1, i)).collect();
    let at = c.ledger.time_ms() + 2 * DAY_MS;
    let txs: Vec<Tx> = v[..4].iter().map(|v| vote(&c, v, at)).collect();
    c.block(MIN_BLOCK_MS, &txs);
    let (asks, all) = c.ledger.lock_asks();
    assert_eq!((asks.len(), asks[0].at_ms, asks[0].votes, asks[0].weight * 7), (1, at, 4, all * 4));
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, None);
    // One changes its mind: the fifth vote does not lock then.
    let back = vote(&c, &v[0], LOCK_WITHDRAWN);
    c.block(MIN_BLOCK_MS, &[back]);
    assert_eq!(c.why(&vote(&c, &v[0], LOCK_WITHDRAWN)), Error::Emergency("taken back already"));
    assert_eq!(c.why(&vote(&c, &v[0], at)), Error::Emergency("one vote a day"));
    assert_eq!(c.why(&vote(&c, &v[6], LOCK_WITHDRAWN)), Error::Emergency("no vote to take back"));
    let fifth = vote(&c, &v[4], at);
    c.block(MIN_BLOCK_MS, &[fifth]);
    assert_eq!((c.ledger.lock_asks().0[0].votes, c.ledger.emergency().lock.locks_at_ms), (4, None));
    // The votes lapse with the day, and the time passes without a lock.
    let day = lock_vote_epochs(EPOCH);
    c.until_epoch((c.ledger.epoch() / day + 1) * day);
    assert!(c.ledger.lock_asks().0.is_empty());
    while c.ledger.time_ms() <= at {
        c.block(EPOCH, &[]);
    }
    assert!(!c.ledger.locked());

    let at = c.ledger.time_ms() + 2 * DAY_MS;
    let txs: Vec<Tx> = v[..5].iter().map(|v| vote(&c, v, at)).collect();
    c.block(MIN_BLOCK_MS, &txs);
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, Some(at));
    assert!(c.ledger.check_tx(&vote(&c, &v[0], LOCK_WITHDRAWN)).is_err(), "decided is decided");
    while c.ledger.time_ms() < at {
        assert!(!c.ledger.locked());
        c.block(EPOCH, &[]);
    }
    assert!(c.ledger.locked());
}

#[test]
fn a_set_lock_comes_earlier_or_stays_and_wallets_can_check_it() {
    let (mut c, v) = chain();
    let root = |c: &Chain| c.blocks.last().unwrap().0.header.state_root;
    let none = c.ledger.prove_lock().unwrap();
    assert_eq!(none.verify(&root(&c)).unwrap().locks_at_ms, None);
    let at = c.ledger.time_ms() + 5 * DAY_MS;
    let agree = |c: &mut Chain, at: u64| {
        let txs = [vote(c, &v[0], at), vote(c, &v[1], at), vote(c, &v[2], at)];
        c.block(MIN_BLOCK_MS, &txs);
    };
    agree(&mut c, at);
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, Some(at));
    for later in [at, at + 1] {
        assert_eq!(
            c.why(&vote(&c, &v[3], later)),
            Error::Emergency("it locks by then already")
        );
    }
    agree(&mut c, at - DAY_MS);
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, Some(at - DAY_MS));

    // Whoever holds only the header learns when, and cannot be told less.
    let proof = c.ledger.prove_lock().unwrap();
    let mut proof = LockProof::from_bytes(&proof.to_bytes()).unwrap();
    let lock = proof.verify(&root(&c)).unwrap();
    assert!(lock.locked(at - DAY_MS) && !lock.locked(at - DAY_MS - 1));
    assert!(none.verify(&root(&c)).is_err(), "an old answer");
    proof.lock.locks_at_ms = None;
    assert!(proof.verify(&root(&c)).is_err(), "a forged answer");
}

#[test]
fn votes_lapse_with_their_day() {
    let (mut c, v) = chain();
    let at = c.ledger.time_ms() + 3 * DAY_MS;
    let txs = [vote(&c, &v[0], at), vote(&c, &v[1], at)];
    c.block(MIN_BLOCK_MS, &txs);
    let day = lock_vote_epochs(EPOCH);
    c.until_epoch((c.ledger.epoch() / day + 1) * day);
    assert!(c.ledger.emergency().votes.is_empty());
    let txs = [vote(&c, &v[2], at), vote(&c, &v[3], at)];
    c.block(MIN_BLOCK_MS, &txs);
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, None);
    let tx = vote(&c, &v[0], at);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.ledger.emergency().lock.locks_at_ms, Some(at));
}
