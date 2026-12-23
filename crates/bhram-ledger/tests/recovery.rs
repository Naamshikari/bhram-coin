//! Recovery: seven days, one entry per wallet, no circles, and who holds
//! what afterwards.
mod common;
use bhram_core::params::*;
use bhram_core::*;
use bhram_ledger::params::*;
use bhram_ledger::*;
use bhram_script::GateError;
use common::*;
use std::sync::{Arc, OnceLock};

const EPOCH: u64 = 24 * 3600 * 1000;
const WAIT: u64 = RECOVERY_WAIT_MS;

/// A wallet from words, with its backup key. Backup keys are slow.
fn wallet(i: u8) -> (Arc<KeyPair>, Arc<BackupKeyPair>) {
    static MADE: OnceLock<Vec<(Arc<KeyPair>, Arc<BackupKeyPair>)>> = OnceLock::new();
    MADE.get_or_init(|| {
        (0..4u8)
            .map(|i| {
                let seed = [60 + i; 32];
                (
                    Arc::new(KeyPair::from_seed(&seed, KeyRole::Wallet).unwrap()),
                    Arc::new(BackupKeyPair::from_seed(&seed, KeyRole::Wallet).unwrap()),
                )
            })
            .collect()
    })[usize::from(i)]
    .clone()
}
/// `old` is lost; its backup key names `new`.
fn recover(c: &Chain, old: u8, new: &KeyPair) -> Tx {
    let (k, b) = wallet(old);
    let note = c.ledger.notes_of(&k.commit())[0].clone();
    let fee = amt(MIN_FEE_MICRO);
    let back = amt(note.value.micro() - MIN_FEE_MICRO);
    let input = TxIn {
        note: note.id,
        unlock: Unlock::Key,
    };
    let mut tx = Tx::recover(
        c.net(),
        k.public().normal_hash(),
        &b,
        new.commit(),
        vec![input],
        back,
        fee,
        c.ledger.vote_epoch() + 100,
        vec![],
    )
    .unwrap();
    tx.sign(new).unwrap();
    tx
}
fn cancel(c: &Chain, who: &KeyPair) -> Tx {
    let p = Payload::CancelRecovery {
        owner: who.commit(),
    };
    c.act(who, p, &[], &[])
}
/// Time passes, with a block now and then.
fn wait(c: &mut Chain, ms: u64) {
    let to = c.ledger.time_ms() + ms;
    while c.ledger.time_ms() < to {
        let gap = (to - c.ledger.time_ms()).clamp(HEARTBEAT_MS, EPOCH);
        c.block(gap, &[]);
    }
}
fn proof(c: &Chain, who: &OwnerCommit) -> Option<RecoveryRecord> {
    let p = c.ledger.prove_recovery(who).unwrap();
    let p = RecoveryProof::from_bytes(&p.to_bytes()).unwrap();
    let head = &c.blocks.last().unwrap().0.header;
    let got = p.verify(&head.state_root).unwrap();
    // The same proof says nothing about any other state or address.
    assert!(p.verify(&Hash32([1; 32])).is_err());
    got
}

#[test]
fn after_seven_days_the_new_owner_holds_everything() {
    let mut c = Chain::new(4, EPOCH);
    let (old, _) = wallet(0);
    let new = key(3, 1);
    c.fund(&old, 10);
    let extra = key(6, 0);
    c.fund(&extra, 1);
    let tx = c.pay(&extra, &old, 50 * MICRO_PER_BHRAM);
    c.block(MIN_BLOCK_MS, &[tx]);
    // A bond, a stake, a plain note.
    let v = key(5, 0);
    let bond = c.bond(&old, &v, bhram(1000));
    c.block(MIN_BLOCK_MS, &[bond]);
    c.signers.push(v.clone());
    let p = Payload::Stake {
        owner: old.commit(),
        amount: bhram(20),
    };
    let stake = c.act(&old, p, &[], &[]);
    let stake_id = Hash32(stake.hash().0);
    c.block(MIN_BLOCK_MS, &[stake]);

    assert_eq!(proof(&c, &old.commit()), None, "a proof that there is none");
    let tx = recover(&c, 0, &new);
    c.block(MIN_BLOCK_MS, &[tx]);
    let at = c.ledger.time_ms() + WAIT;
    let waiting = Some(RecoveryRecord {
        new_owner: new.commit(),
        at_ms: at,
    });
    assert_eq!(proof(&c, &old.commit()), waiting, "nobody can hide it");
    assert_eq!(proof(&c, &new.commit()), None);

    // Until then nothing changes.
    let unbond = |by: &KeyPair, c: &Chain| {
        c.signed(
            Payload::Unbond {
                validator: v.commit(),
                amount: bhram(1000),
            },
            vec![c.ledger.notes_of(&old.commit())[0].id],
            vec![(
                old.commit(),
                c.ledger.notes_of(&old.commit())[0].value.micro() - MIN_FEE_MICRO,
            )],
            MIN_FEE_MICRO,
            &[by],
        )
    };
    let spend = |by: &KeyPair, c: &Chain| {
        let n = c.ledger.notes_of(&old.commit())[0].clone();
        let left = n.value.micro() - MIN_FEE_MICRO;
        let to = vec![(by.commit(), left)];
        c.signed(Payload::Transfer, vec![n.id], to, MIN_FEE_MICRO, &[by])
    };
    c.ledger.check_tx(&spend(&old, &c)).unwrap();
    assert!(c.ledger.check_tx(&spend(&new, &c)).is_err());
    assert_eq!(c.ledger.heir(&old.commit()), old.commit());

    // One second before: still the old one. Then the new one, for good.
    let left = at - c.ledger.time_ms();
    wait(&mut c, left - 2 * MIN_BLOCK_MS - HEARTBEAT_MS);
    let (b, refused) = c.build(at - 1 - c.ledger.time_ms(), &[spend(&new, &c)]);
    assert!(refused.len() == 1 && b.is_none_or(|b| b.txs.is_empty()));
    let (_, refused) = c.build(at - c.ledger.time_ms(), &[spend(&new, &c)]);
    assert!(refused.is_empty(), "{refused:?}");
    let gap = (at - c.ledger.time_ms()).max(HEARTBEAT_MS);
    c.block(gap, &[]);
    assert_eq!(c.ledger.heir(&old.commit()), new.commit());
    assert!(c.ledger.check_tx(&spend(&old, &c)).is_err());
    assert_eq!(c.why(&unbond(&old, &c)), Error::Spend(GateError::NotSigned));
    let tx = unbond(&new, &c);
    let id = Hash32(tx.hash().0);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert!(matches!(
        c.why(&cancel(&c, &old)),
        Error::Spend(_) | Error::Recovery(_)
    ));
    let p = Payload::Unstake { id: stake_id };
    let tx = c.act(&extra, p.clone(), &[], &[]);
    assert_eq!(c.why(&tx), Error::NotOwner);
    c.fund(&new, 1);
    let tx = c.act(&new, p, &[], &[]);
    c.block(MIN_BLOCK_MS, &[tx]);
    c.until_released();
    let out = |id, by: &KeyPair, n: u64| {
        c.signed(
            Payload::Withdraw { id },
            vec![],
            vec![(by.commit(), n - MIN_FEE_MICRO)],
            MIN_FEE_MICRO,
            &[by],
        )
    };
    assert_eq!(
        c.why(&out(id, &old, 1000 * MICRO_PER_BHRAM)),
        Error::NotOwner
    );
    let both = [
        out(id, &new, 1000 * MICRO_PER_BHRAM),
        out(stake_id, &new, 20 * MICRO_PER_BHRAM),
    ];
    c.block(MIN_BLOCK_MS, &both);
}

#[test]
fn the_normal_keys_can_stop_it_in_time() {
    let mut c = Chain::new(4, EPOCH);
    let (old, _) = wallet(0);
    let (new, thief) = (key(3, 1), key(3, 2));
    for k in [&old, &new, &thief] {
        c.fund(k, 1);
    }
    let tx = recover(&c, 0, &new);
    c.block(MIN_BLOCK_MS, &[tx]);
    // One waiting entry per wallet: a second one cannot replace it.
    let again = recover(&c, 0, &thief);
    assert!(matches!(c.why(&again), Error::Recovery(_)));
    let p = Payload::CancelRecovery {
        owner: old.commit(),
    };
    assert!(c.ledger.check_tx(&c.act(&thief, p, &[], &[])).is_err());
    wait(&mut c, WAIT - 2 * EPOCH);
    let tx = cancel(&c, &old);
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(proof(&c, &old.commit()), None);
    assert!(c.ledger.check_tx(&tx).is_err());
    wait(&mut c, WAIT);
    assert_eq!(c.ledger.heir(&old.commit()), old.commit());
    // And it can be started again, with the full wait.
    let tx = recover(&c, 0, &new);
    c.block(MIN_BLOCK_MS, &[tx]);
    wait(&mut c, WAIT - EPOCH);
    assert_eq!(c.ledger.heir(&old.commit()), old.commit());
    wait(&mut c, EPOCH);
    assert_eq!(c.ledger.heir(&old.commit()), new.commit());
}

#[test]
fn chains_of_recoveries_end_and_never_turn_in_circles() {
    let mut c = Chain::new(4, EPOCH);
    let w: Vec<_> = (0..4).map(|i| wallet(i).0).collect();
    for k in &w {
        c.fund(k, 1);
    }
    // To itself: neither built nor, changed by hand, accepted.
    let mut same = recover(&c, 0, &w[1]);
    if let Payload::Recover(r) = &mut same.payload {
        r.new_owner = w[0].commit();
    }
    same.signers.clear();
    same.sign(&w[0]).unwrap();
    let why = c.why(&same);
    let rule = CoreError::Rule("recovery needs a different new owner");
    assert_eq!(why, Error::Core(rule));
    for i in 0..3 {
        let tx = recover(&c, i, &w[usize::from(i) + 1]);
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    // 0 -> 1 -> 2 -> 3. Back to any of them would close a circle.
    for to in &w[..3] {
        assert!(matches!(c.why(&recover(&c, 3, to)), Error::Recovery(_)));
    }
    wait(&mut c, WAIT + EPOCH);
    assert_eq!(c.ledger.heir(&w[0].commit()), w[3].commit());
    assert_eq!(c.ledger.heir(&w[2].commit()), w[3].commit());
    assert_eq!(c.ledger.heir(&w[3].commit()), w[3].commit());
    // Earnings of an old address go to whoever holds it now, and a
    // snapshot keeps all of it.
    let head = &c.blocks.last().unwrap().0.header;
    let back = Ledger::restore(&c.genesis, &c.ledger.snapshot(), head).unwrap();
    assert_eq!(back.heir(&w[0].commit()), w[3].commit());
}

/// Flip a bit in every byte of a proof that there is no recovery.
#[test]
fn a_node_cannot_pretend_there_is_none() {
    let mut c = Chain::new(4, EPOCH);
    let (old, _) = wallet(0);
    c.fund(&old, 1);
    let root = |c: &Chain| c.blocks.last().unwrap().0.header.state_root;
    let before = c.ledger.prove_recovery(&old.commit()).unwrap();
    let tx = recover(&c, 0, &key(3, 1));
    c.block(MIN_BLOCK_MS, &[tx]);
    assert!(before.verify(&root(&c)).is_err(), "an old answer");
    let now = c.ledger.prove_recovery(&old.commit()).unwrap();
    assert!(now.verify(&root(&c)).unwrap().is_some());
    let bytes = now.to_bytes();
    for i in 0..bytes.len() {
        let mut bad = bytes.clone();
        bad[i] ^= 1 << (i % 8);
        if let Ok(p) = RecoveryProof::from_bytes(&bad) {
            let same = p.owner == old.commit();
            assert!(!same || p.verify(&root(&c)).is_err(), "byte {i}");
        }
    }
}
