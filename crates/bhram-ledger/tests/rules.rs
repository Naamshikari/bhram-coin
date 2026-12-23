//! One test per rule of V2.md that the ledger owns.
mod common;
use bhram_core::*;
use bhram_ledger::params::*;
use bhram_ledger::*;
use bhram_script::GateError;
use common::*;

const EPOCH: u64 = 10 * HEARTBEAT_MS;

#[test]
fn payment_moves_money_and_the_note_is_gone() {
    let mut c = Chain::new(4, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 2);
    let tx = c.pay(&a, &b, 30_000_000);
    let r = c.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(c.balance(&b), 30_000_000);
    assert_eq!(c.balance(&a), 170_000_000 - MIN_FEE_MICRO);
    assert_eq!(r.txs[0].spent.len(), 2);
    assert!(
        matches!(c.why(&tx), Error::UnknownNote(_)),
        "no double spend"
    );
}

#[test]
fn spending_someone_elses_note_or_unbalanced_is_refused() {
    let mut c = Chain::new(1, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 1);
    let note = c.ledger.notes_of(&a.commit())[0].id;
    let all = 100 * MICRO_PER_BHRAM;
    let theft = c.signed(
        Payload::Transfer,
        vec![note],
        vec![(b.commit(), all - 1000)],
        1000,
        &[&b],
    );
    assert_eq!(c.why(&theft), Error::Spend(GateError::NotSigned));
    for (out, fee) in [(all, 1000), (all - 999, 1000), (all - 1001, 1000)] {
        let tx = c.signed(
            Payload::Transfer,
            vec![note],
            vec![(b.commit(), out)],
            fee,
            &[&a],
        );
        assert_eq!(c.why(&tx), Error::Unbalanced);
    }
    let free = c.signed(
        Payload::Transfer,
        vec![note],
        vec![(b.commit(), all - 999)],
        999,
        &[&a],
    );
    assert!(matches!(c.why(&free), Error::Core(_)), "fee minimum");
}

#[test]
fn a_payment_past_its_end_is_refused() {
    let mut c = Chain::new(1, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 1);
    let mut tx = c.pay(&a, &b, 5);
    tx.valid_until_ms = c.ledger.time_ms() + MIN_BLOCK_MS;
    tx.sign(&a).unwrap();
    c.ledger.check_tx(&tx).unwrap();
    c.beat();
    assert_eq!(c.why(&tx), Error::Expired);
}

/// Drift lost $285 million in 2026 to approvals signed long before.
#[test]
fn nothing_signed_is_good_for_ever() {
    let mut c = Chain::new(1, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 1);
    let stake = Payload::Stake {
        owner: a.commit(),
        amount: bhram(10),
    };
    // Two signers have no more time than one.
    let (owner, validator, giver) = (key(3, 5), key(1, 9), key(3, 6));
    c.fund(&owner, 10);
    c.fund(&giver, 1);
    // One address draws no more than the bond; the fee comes from another.
    let tx = c.pay(&giver, &owner, 50 * MICRO_PER_BHRAM);
    c.block(MIN_BLOCK_MS, &[tx]);
    let now = c.ledger.time_ms();
    let last = now + bhram_core::params::MAX_TX_LIFE_MS;
    for (tx, by) in [
        (c.pay(&a, &b, 5), vec![&a]),
        (c.act(&a, stake, &[], &[]), vec![&a]),
        (c.faucet(&b, amt(5)), vec![&b]),
        (c.bond(&owner, &validator, bhram(1_000)), vec![&owner, &validator]),
    ] {
        // 1,440: a height, as the first version of this field had it.
        for (until, good) in [(0, false), (1_440, false), (now - 1, false), (last + 1, false), (u64::MAX, false), (last, true)] {
            let mut tx = tx.clone();
            tx.valid_until_ms = until;
            tx.signers.clear();
            for k in &by {
                tx.sign(k).unwrap();
            }
            assert_eq!(c.ledger.check_tx(&tx).is_ok(), good, "{:?} {until}", tx.kind());
        }
    }
}

#[test]
fn fees_split_50_10_40() {
    let mut c = Chain::new(4, EPOCH);
    let a = key(3, 0);
    c.fund(&a, 1);
    let note = c.ledger.notes_of(&a.commit())[0].id;
    let fee = 10_000_000;
    let tx = c.signed(
        Payload::Transfer,
        vec![note],
        vec![(a.commit(), 90 * MICRO_PER_BHRAM)],
        fee,
        &[&a],
    );
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.ledger.supply().fees_this_epoch, fee);
    while c.ledger.epoch() == 0 {
        c.beat();
    }
    let e = c.last_receipt.clone().unwrap().epoch.unwrap();
    assert_eq!((e.fees_burned, e.fees_insurance), (5_000_000, 1_000_000));
    let paid: u64 = e.payouts.iter().map(|p| p.note.value.micro()).sum();
    assert_eq!(paid - e.issued, 4_000_000);
}

#[test]
fn every_bond_opens_a_seventh_of_the_pool() {
    let mut c = Chain::new(1, EPOCH);
    let expect = |c: &Chain| {
        emission::epoch_pool(c.ledger.supply().issued, EPOCH, 0)
            .unwrap()
            .0
    };
    // The minimum is still 0, so the one starter counts as it is.
    let pool = expect(&c);
    while c.ledger.epoch() == 0 {
        c.beat();
    }
    let e = c.last_receipt.clone().unwrap().epoch.unwrap();
    assert_eq!(e.pool, pool);
    assert_eq!(e.issued, pool / 7 - pool / 7 / 5);

    for i in 0..7 {
        let (w, v) = (key(4, i), key(5, i));
        c.fund(&w, 10);
        // The bond needs its fee on top of the minimum.
        let payer = key(6, i);
        c.fund(&payer, 1);
        let tx = c.pay(&payer, &w, MICRO_PER_BHRAM);
        c.block(MIN_BLOCK_MS, &[tx]);
        let tx = c.bond(&w, &v, bhram(1000));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v.clone());
        c.until_seated(&v);
        let now = c.ledger.epoch();
        c.until_epoch(now + 1);
        let e = c.last_receipt.clone().unwrap().epoch.unwrap();
        // The duty fifth stays unissued because nobody answered.
        let part = (e.pool as u128 * (i as u128 + 2).min(7) / 7) as u64;
        assert_eq!(e.issued, part - part / 5, "{} newcomers", i + 1);
    }
    let set = c.ledger.validators_at(c.ledger.height() + 1).unwrap();
    assert_eq!(
        set.members().len(),
        8,
        "the starter stays while the start lasts"
    );
    assert_eq!(set.quorum(), 2 * 14_000_000_000 / 3 + 1);
}

#[test]
fn set_changes_only_at_the_epoch_boundary() {
    let mut c = Chain::new(4, EPOCH);
    let (w, v) = (key(4, 0), key(5, 0));
    c.fund(&w, 10);
    let extra = key(6, 0);
    c.fund(&extra, 1);
    let tx = c.pay(&extra, &w, MICRO_PER_BHRAM);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(
        c.ledger.check_tx(&c.bond(&w, &v, bhram(99))),
        Err(Error::TooSmall)
    );
    let tx = c.bond(&w, &v, bhram(1000));
    c.block(MIN_BLOCK_MS, &[tx]);
    c.signers.push(v.clone());
    let sees = |c: &Chain| {
        c.ledger
            .validators_at(c.ledger.height() + 1)
            .unwrap()
            .get(&v.commit())
            .is_some()
    };
    // Its leader chain has to count first; then from one boundary on.
    let mut last = c.ledger.epoch();
    while !sees(&c) {
        last = c.ledger.epoch();
        c.beat();
    }
    assert!(last >= CHAIN_LEAD_EPOCHS - 1);
    assert_eq!(c.ledger.epoch(), last + 1, "only at a boundary");
    assert!(c
        .ledger
        .validators_at(c.ledger.height())
        .unwrap()
        .get(&v.commit())
        .is_none());

    // And out again: still voting this epoch, locked for four more.
    let tx = c.act(
        &extra,
        Payload::Unbond {
            validator: v.commit(),
            amount: bhram(1000),
        },
        &[],
        &[],
    );
    assert_eq!(c.why(&tx), Error::NotOwner);
    let tx = c.act(
        &w,
        Payload::Unbond {
            validator: v.commit(),
            amount: bhram(950),
        },
        &[],
        &[],
    );
    assert_eq!(c.why(&tx), Error::TooSmall);
    let tx = c.act(
        &w,
        Payload::Unbond {
            validator: v.commit(),
            amount: bhram(1000),
        },
        &[],
        &[],
    );
    let id = Hash32(tx.hash().0);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert!(sees(&c));
    let withdraw = |c: &Chain| {
        c.signed(
            Payload::Withdraw { id },
            vec![],
            vec![(w.commit(), 1_000_000_000 - 1000)],
            1000,
            &[&w],
        )
    };
    let asked = c.ledger.epoch();
    c.until_epoch(asked + 1);
    assert!(!sees(&c));
    c.until_epoch(asked + UNBONDING_EPOCHS - 1);
    assert_eq!(
        c.why(&withdraw(&c)),
        Error::NotYet {
            epoch: asked + UNBONDING_EPOCHS
        }
    );
    // Four epochs are over, the week is not.
    c.until_epoch(asked + UNBONDING_EPOCHS);
    assert!(matches!(c.why(&withdraw(&c)), Error::NotYetTime { .. }));
    c.until_released();
    let before = c.balance(&w);
    let tx = withdraw(&c);
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(c.balance(&w), before + 1_000_000_000 - 1000);
    assert_eq!(c.why(&tx), Error::UnknownRecord);
    assert_eq!(c.ledger.supply().bonded, 0);
}

/// A bonded fifth validator next to four founding ones.
fn with_bonded() -> (Chain, std::sync::Arc<KeyPair>, std::sync::Arc<KeyPair>) {
    let mut c = Chain::new(4, EPOCH);
    let (w, v, x) = (key(4, 0), key(5, 0), key(6, 0));
    c.fund(&w, 10);
    c.fund(&x, 1);
    let tx = c.pay(&x, &w, 50 * MICRO_PER_BHRAM);
    c.block(MIN_BLOCK_MS, &[tx]);
    let tx = c.bond(&w, &v, bhram(1000));
    c.block(MIN_BLOCK_MS, &[tx]);
    c.signers.push(v.clone());
    c.until_seated(&v);
    c.beat();
    (c, w, v)
}

#[test]
fn only_two_conflicting_votes_of_one_step_are_evidence() {
    let (mut c, w, v) = with_bonded();
    let h = c.ledger.height();
    let one = Some([1; 32]);
    let two = Some([2; 32]);
    let pre = |r, b| c.vote(&v, VoteKind::Prevote, h, r, b);
    let bad = [
        (pre(0, one), pre(0, one)),
        (pre(0, one), pre(1, two)),
        (pre(0, two), pre(0, one)),
        (pre(0, one), c.vote(&v, VoteKind::Precommit, h, 0, two)),
        (pre(0, one), c.vote(&v, VoteKind::Prevote, h - 1, 0, two)),
        (
            pre(0, one),
            c.vote(&key(1, 0), VoteKind::Prevote, h, 0, two),
        ),
    ];
    for (a, b) in bad {
        assert!(matches!(c.why(&c.evidence(a, b)), Error::Core(_)));
    }
    // Votes made on another chain with the same keys.
    let other = Chain::new(3, EPOCH);
    let foreign = c.evidence(
        other.vote(&v, VoteKind::Prevote, h, 0, one),
        other.vote(&v, VoteKind::Prevote, h, 0, two),
    );
    assert_eq!(c.why(&foreign), Error::Core(CoreError::BadSignature));
    // Not a validator, and a height nobody reached.
    let nobody = key(5, 99);
    assert_eq!(c.why(&c.double(&nobody, h)), Error::UnknownValidator);
    assert!(matches!(c.why(&c.double(&v, h + 2)), Error::Evidence(_)));

    // The real thing, nil against a block included.
    let tx = c.evidence(pre(0, None), pre(0, two));
    let burned = c.ledger.supply().burned;
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(c.ledger.supply().burned - burned, 1_000_000_000);
    assert_eq!(c.why(&tx), Error::ValidatorBanned);
    assert!(c.balance(&w) > 0, "ordinary notes are never touched");
    assert_eq!(c.why(&c.bond(&w, &v, bhram(10))), Error::ValidatorBanned);
    c.until_epoch(c.ledger.epoch() + 1);
    assert!(c
        .ledger
        .validators_at(c.ledger.height() + 1)
        .unwrap()
        .get(&v.commit())
        .is_none());
}

#[test]
fn a_leaving_cheater_cannot_save_its_bond() {
    let (mut c, w, v) = with_bonded();
    let tx = c.act(
        &w,
        Payload::Unbond {
            validator: v.commit(),
            amount: bhram(1000),
        },
        &[],
        &[],
    );
    let id = Hash32(tx.hash().0);
    c.block(MIN_BLOCK_MS, &[tx]);
    let asked = c.ledger.epoch();
    c.until_epoch(asked + 1);
    // The block that opened this epoch was still decided by the old set.
    let last_vote = c.ledger.height();
    assert!(c
        .ledger
        .validators_at(last_vote)
        .unwrap()
        .get(&v.commit())
        .is_some());
    let proof = c.double(&v, last_vote);
    // Signed anew each time: a signature lasts a day, the wait is longer.
    let leave = |c: &Chain| {
        c.signed(
            Payload::Withdraw { id },
            vec![],
            vec![(w.commit(), 1_000_000_000 - 1000)],
            1000,
            &[&w],
        )
    };
    // For every epoch from now on: either the proof still works and the
    // money cannot leave in the same block, or the proof is too old.
    let mut overlap = 0;
    let start = c.ledger.time_ms();
    let mut last_proof = 0;
    while c.ledger.check_tx(&leave(&c)).is_err() {
        let withdraw = leave(&c);
        let can_prove = c.ledger.check_tx(&proof).is_ok();
        let can_leave = c.ledger.check_tx(&withdraw).is_ok();
        assert!(!(can_prove && can_leave), "epoch {}", c.ledger.epoch());
        if can_prove {
            overlap += 1;
            last_proof = c.ledger.time_ms() - start;
            for (first, order) in [[&proof, &withdraw], [&withdraw, &proof]]
                .iter()
                .enumerate()
            {
                let txs: Vec<Tx> = order.iter().map(|t| (*t).clone()).collect();
                let (b, refused) = c.build(MIN_BLOCK_MS, &txs);
                assert_eq!(b.unwrap().txs, vec![proof.clone()]);
                // After the proof there is nothing left to withdraw. Before
                // it, the withdrawal is only early and stays in the pool.
                let hashes: Vec<_> = refused.iter().map(|r| r.0).collect();
                let gone = if first == 0 {
                    vec![withdraw.hash()]
                } else {
                    vec![]
                };
                assert_eq!(hashes, gone, "{refused:?}");
            }
        }
        c.block(DAY_MS / 8, &[]);
    }
    assert!(overlap > 10);
    // Seen days later by somebody who was offline: still good.
    assert!(last_proof > 6 * DAY_MS, "{last_proof}");
    // Same story, slashed in time.
    let (mut c, w, v) = with_bonded();
    let tx = c.act(
        &w,
        Payload::Unbond {
            validator: v.commit(),
            amount: bhram(1000),
        },
        &[],
        &[],
    );
    let id = Hash32(tx.hash().0);
    let proof = c.double(&v, c.ledger.height());
    c.block(MIN_BLOCK_MS, &[tx, proof]);
    assert_eq!(c.ledger.supply().bonded, 0);
    c.until_released();
    let withdraw = c.signed(
        Payload::Withdraw { id },
        vec![],
        vec![(w.commit(), 1_000_000_000 - 1000)],
        1000,
        &[&w],
    );
    assert_eq!(c.why(&withdraw), Error::UnknownRecord);
}

#[test]
fn free_evidence_is_capped_per_block() {
    let mut c = Chain::new(7, EPOCH);
    c.beat();
    let txs: Vec<Tx> = (0..5).map(|i| c.double(&key(1, i), 1)).collect();
    let (b, refused) = c.build(MIN_BLOCK_MS, &txs);
    assert_eq!(b.unwrap().txs.len(), MAX_EVIDENCE_PER_BLOCK as usize);
    assert!(refused.is_empty(), "the fifth waits for the next block");
    let mut c2 = Chain::new(7, EPOCH);
    c2.beat();
    let (b, _) = c2.build(MIN_BLOCK_MS, &txs);
    c2.push(b.unwrap());
    let (b, _) = c2.build(MIN_BLOCK_MS, &txs[4..]);
    assert_eq!(b.unwrap().txs.len(), 1);
}

#[test]
fn a_new_key_votes_from_the_next_epoch_and_the_old_one_stays_punishable() {
    let (mut c, w, v) = with_bonded();
    let new = key(8, 0);
    let rot = |c: &Chain, by: &KeyPair, k: &KeyPair| {
        let p = Payload::RotateKey {
            validator: v.commit(),
            new_validator: k.commit(),
            chain: c.chain_for(k),
        };
        c.act(by, p, &[], &[k])
    };
    let other = key(7, 0);
    c.fund(&other, 1);
    assert_eq!(c.why(&rot(&c, &other, &new)), Error::NotOwner);
    assert_eq!(c.why(&rot(&c, &w, &key(1, 0))), Error::KeyInUse);
    let tx = rot(&c, &w, &new);
    c.block(MIN_BLOCK_MS, &[tx]);
    c.signers.push(new.clone());
    // The old key goes on until the new one's leader chain counts.
    c.beat();
    assert!(c.seated(&v) && !c.seated(&new));
    c.until_seated(&new);
    let boundary = c.ledger.height();
    let set = c.ledger.validators_at(boundary + 1).unwrap();
    assert!(set.get(&new.commit()).is_some() && set.get(&v.commit()).is_none());
    c.beat();
    c.beat();
    // A thief of the old key cannot get the validator punished for
    // heights at which that key was no longer in use.
    assert!(matches!(
        c.why(&c.double(&v, boundary + 1)),
        Error::Evidence(_)
    ));
    let tx = c.double(&v, boundary);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.ledger.supply().bonded, 0);
}

#[test]
fn validators_silent_for_a_day_of_epochs_leave_without_loss_and_can_return() {
    let mut c = Chain::new(4, 11 * HEARTBEAT_MS);
    let size = |c: &Chain| {
        c.ledger
            .validators_at(c.ledger.height() + 1)
            .unwrap()
            .members()
            .len()
    };
    let gone = key(1, 3).commit();
    // One vote in between starts the count again.
    c.silent = vec![gone];
    c.until_epoch(5);
    c.silent.clear();
    c.beat();
    c.beat();
    c.silent = vec![gone];
    c.until_epoch(5 + DORMANT_EPOCHS as u64);
    assert_eq!(size(&c), 4);
    c.until_epoch(6 + DORMANT_EPOCHS as u64);
    assert_eq!(size(&c), 3);
    let owner = key(2, 3);
    c.fund(&owner, 1);
    let tx = c.bond(&owner, &key(1, 3), amt(1));
    c.block(MIN_BLOCK_MS, &[tx]);
    c.silent.clear();
    c.until_epoch(c.ledger.epoch() + 1);
    assert_eq!(size(&c), 4);
}

#[test]
fn duty_pays_by_stake_once_per_epoch_and_answers_cannot_be_copied() {
    // With no bond at all nothing would be paid.
    let (mut c, _, _) = with_bonded();
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 4);
    c.fund(&b, 2);
    let small = c.act(
        &a,
        Payload::Stake {
            owner: a.commit(),
            amount: bhram(9),
        },
        &[],
        &[],
    );
    assert_eq!(c.why(&small), Error::TooSmall);
    let sa = c.act(
        &a,
        Payload::Stake {
            owner: a.commit(),
            amount: bhram(300),
        },
        &[],
        &[],
    );
    let sb = c.act(
        &b,
        Payload::Stake {
            owner: b.commit(),
            amount: bhram(100),
        },
        &[],
        &[],
    );
    let (ia, ib) = (Hash32(sa.hash().0), Hash32(sb.hash().0));
    c.block(MIN_BLOCK_MS, &[sa, sb]);
    let (da, db) = (key(7, 0), key(7, 1));
    c.bind(&a, ia, &da);
    c.bind(&b, ib, &db);
    assert!(
        c.ledger.challenge(&ia).is_none(),
        "active from the next epoch"
    );
    let now = c.ledger.epoch();
    c.until_epoch(now + 1);
    let ta = c.duty(&da, ia).unwrap();
    let tb = c.duty(&db, ib).unwrap();
    // The same bytes under another stake, even for the same piece.
    let Payload::DutyAnswer { answer, epoch, .. } = &ta.payload else {
        panic!()
    };
    let p = Payload::DutyAnswer {
        stake: ib,
        epoch: *epoch,
        answer: answer.clone(),
    };
    let copied = c.signed(p, vec![], vec![], 0, &[&db]);
    assert!(matches!(c.why(&copied), Error::Duty(_)));
    c.block(MIN_BLOCK_MS, &[ta, tb]);
    let again = c.duty(&da, ia).unwrap();
    assert_eq!(c.why(&again), Error::Duty("already answered"));
    while c.ledger.epoch() == now + 1 {
        c.beat();
    }
    let e = c.last_receipt.clone().unwrap().epoch.unwrap();
    let duty: Vec<(OwnerCommit, u64)> = e
        .payouts
        .iter()
        .filter(|p| p.reason == PayoutReason::Duty)
        .map(|p| (p.note.owner, p.note.value.micro()))
        .collect();
    let of = |k: &KeyPair| duty.iter().find(|d| d.0 == k.commit()).unwrap().1;
    let open = (e.pool as u128 * 5 / 7) as u64;
    assert_eq!(of(&a) + of(&b), open / 5, "four starters, one bond");
    assert!(of(&a).abs_diff(3 * of(&b)) <= 3);
    // An answer from an earlier epoch is worthless.
    assert_eq!(c.why(&again), Error::Duty("wrong epoch"));
    // Leaving: no more duty, money back after the wait.
    let tx = c.act(&a, Payload::Unstake { id: ia }, &[], &[]);
    c.block(MIN_BLOCK_MS, &[tx]);
    assert!(c.ledger.challenge(&ia).is_none());
    let back = |c: &Chain| {
        c.signed(
            Payload::Withdraw { id: ia },
            vec![],
            vec![(a.commit(), 300_000_000 - 1000)],
            1000,
            &[&a],
        )
    };
    assert!(matches!(c.why(&back(&c)), Error::NotYet { .. }));
    c.until_released();
    let tx = back(&c);
    c.block(MIN_BLOCK_MS, &[tx]);
}

/// The question comes from the beacon. The leader of the opening block
/// adds one value to it that it cannot choose, so whatever block it builds
/// asks the same; and an answer from the epoch before is refused in it.
#[test]
fn an_opening_leader_cannot_choose_the_duty_question() {
    let mut c = Chain::new(1, EPOCH);
    let a = key(3, 0);
    c.fund(&a, 3);
    let s = c.act(
        &a,
        Payload::Stake {
            owner: a.commit(),
            amount: bhram(100),
        },
        &[],
        &[],
    );
    let id = Hash32(s.hash().0);
    c.block(MIN_BLOCK_MS, &[s]);
    let d = key(7, 0);
    c.bind(&a, id, &d);
    c.until_epoch(1);
    let gap = c.genesis.time_ms + 2 * EPOCH - c.ledger.time_ms();
    let stale = c.duty(&d, id).unwrap();
    // This block passes the boundary; the next one opens the epoch.
    c.block(gap, &[]);
    assert_eq!(c.ledger.epoch(), 1);
    let gap = HEARTBEAT_MS;
    let (b, refused) = c.build(gap, &[stale]);
    assert!(b.is_some());
    assert_eq!(refused.len(), 1, "refused in the opening block");
    let mut other = Vec::new();
    for extra in 0..6 {
        let l = &mut c.ledger.clone();
        let p = l.validators_at(l.height() + 1).unwrap().members()[0].id;
        let (b, _) = l
            .build_block(
                l.time_ms() + gap + extra,
                p,
                c.reveal(&p),
                None,
                c.parent(),
                &[],
            )
            .unwrap();
        l.apply_block(&b.unwrap(), Parent::Signed(c.sigs().as_ref()))
            .unwrap();
        assert_eq!(l.epoch(), 2);
        other.push(format!("{:?}", l.challenge(&id).unwrap()));
    }
    other.sort();
    other.dedup();
    assert_eq!(other.len(), 1);
    // Every epoch asks anew.
    let before = c.ledger.challenge(&id).unwrap();
    c.until_epoch(2);
    assert_ne!(other[0], format!("{before:?}"));
}

#[test]
fn any_old_block_is_provable_from_the_newest_header() {
    let mut c = Chain::new(4, EPOCH);
    let a = key(3, 0);
    c.fund(&a, 2);
    c.until_epoch(3);
    c.beat();
    let head = c.blocks.last().unwrap().0.header.clone();
    let hash = |h: u64| c.blocks[h as usize - 1].0.hash();
    let mut proved = 0;
    for h in 1..=c.ledger.height() {
        let Some(e) = c.ledger.epoch_of(h) else {
            // Only the running epoch: linked by headers instead.
            assert!(c.ledger.height() - h < 10);
            continue;
        };
        let hashes: Vec<_> = (e.first_height..e.first_height + e.blocks)
            .map(hash)
            .collect();
        let p = c.ledger.prove_block(h, &hashes).unwrap();
        assert_eq!(p.verify(&head.state_root), Ok(hash(h)));
        proved += 1;
        if h == 2 {
            let bytes = p.to_bytes();
            assert!(bytes.len() < 2_500, "{}", bytes.len());
            for i in 0..bytes.len() {
                let mut bad = bytes.clone();
                bad[i] ^= 1 << (i % 8);
                if let Ok(p) = BlockProof::from_bytes(&bad) {
                    assert!(p.verify(&head.state_root).is_err(), "byte {i}");
                }
            }
            let mut wrong = hashes.clone();
            wrong.swap(0, 1);
            assert!(c.ledger.prove_block(h, &wrong).is_none());
        }
    }
    assert!(proved > 10);
}

#[test]
fn a_run_of_headers_needs_one_commit() {
    let mut c = Chain::new(4, EPOCH);
    for _ in 0..12 {
        c.beat();
    }
    let set = c.ledger.validators_at(c.ledger.height()).unwrap();
    let heads: Vec<_> = c.blocks.iter().map(|b| b.0.header.clone()).collect();
    let commit = &c.blocks.last().unwrap().1;
    let ok = |h: &[BlockHeader], k: &Commit| verify_headers(&c.net(), &set, k, h).is_ok();
    assert!(ok(&heads, commit));
    assert!(ok(&heads[5..], commit));
    assert!(ok(&heads[11..], commit));
    assert!(!ok(&[], commit));
    assert!(!ok(&heads[..11], commit), "commit of another block");
    let mut gap = heads.clone();
    gap.remove(4);
    assert!(!ok(&gap, commit));
    let mut changed = heads.clone();
    changed[3].time_ms += 1;
    assert!(!ok(&changed, commit));
    let mut few = commit.clone();
    few.sigs.truncate(2);
    assert!(!ok(&heads, &few));
}

#[test]
fn faucet_limits() {
    let mut c = Chain::new(1, EPOCH);
    let a = key(3, 0);
    assert!(matches!(c.why(&c.faucet(&a, bhram(101))), Error::Faucet(_)));
    let tx = c.faucet(&a, bhram(100));
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(c.why(&tx), Error::Faucet("wrong claim number"));
    let many: Vec<Tx> = (1..11).map(|i| c.faucet_n(&a, bhram(50), i)).collect();
    c.block(MIN_BLOCK_MS, &many);
    let many: Vec<Tx> = (11..30).map(|i| c.faucet_n(&a, bhram(50), i)).collect();
    let (b, _) = c.build(MIN_BLOCK_MS, &many);
    c.push(b.unwrap());
    assert_eq!(c.balance(&a), 1_000 * MICRO_PER_BHRAM, "limit per address");
    let crowd: Vec<Tx> = (10..30).map(|i| c.faucet(&key(3, i), bhram(100))).collect();
    let (b, refused) = c.build(MIN_BLOCK_MS, &crowd);
    let b = b.unwrap();
    assert_eq!(b.txs.len(), 10, "limit per block");
    assert!(refused.is_empty(), "the rest waits: {refused:?}");
    // A block that carries one claim too many is refused whole.
    let mut fat = b.clone();
    let left: Vec<Tx> = crowd
        .iter()
        .filter(|t| !b.txs.contains(t))
        .cloned()
        .collect();
    fat.txs.push(left[0].clone());
    fat.header.body = Block::body_hash(&fat.parent_commit, &fat.txs);
    fat.header.tx_root = Block::tx_root(&fat.txs);
    assert!(matches!(c.try_block(&fat), Err(Error::BlockFull(_))));
    c.push(b);
    let (b, refused) = c.build(MIN_BLOCK_MS, &left);
    assert_eq!((b.unwrap().txs.len(), refused.len()), (10, 0));
}

#[test]
fn block_time_and_heartbeat_bounds() {
    let mut c = Chain::new(4, EPOCH);
    let a = key(3, 0);
    let tx = c.faucet(&a, bhram(1));
    let set = c.ledger.validators_at(1).unwrap();
    let p = set.members()[0].id;
    assert!(c
        .ledger
        .build_block(
            T0 + 999,
            p,
            c.reveal(&p),
            None,
            None,
            std::slice::from_ref(&tx)
        )
        .is_err());
    let (none, _) = c
        .ledger
        .build_block(T0 + HEARTBEAT_MS - 1, p, c.reveal(&p), None, None, &[])
        .unwrap();
    assert!(none.is_none(), "no empty block before the heartbeat");
    c.block(MIN_BLOCK_MS, &[tx]);
    // A header that lies about time is refused even if all else fits.
    let (b, _) = c.build(HEARTBEAT_MS, &[]);
    let mut b = b.unwrap();
    b.header.time_ms -= 1;
    assert_eq!(
        c.try_block(&b),
        Err(Error::Block("timestamp out of bounds"))
    );
}

#[test]
fn commits_need_more_than_two_thirds_of_the_weight() {
    let mut c = Chain::new(7, EPOCH);
    c.beat();
    let (b, _) = c.build(HEARTBEAT_MS, &[]);
    let good = b.unwrap();
    let full = c.blocks.last().unwrap().1.clone();
    let set = c.ledger.validators_at(1).unwrap();
    for keep in 0..=7 {
        let mut commit = full.clone();
        commit.sigs.truncate(keep);
        assert_eq!(
            set.verify_commit(&c.net(), &commit).is_ok(),
            keep >= 5,
            "{keep} of 7"
        );
    }
    let mut forged = full.clone();
    forged.round += 1;
    assert!(set.verify_commit(&c.net(), &forged).is_err());
    let mut twice = full.clone();
    twice.sigs[1] = twice.sigs[0].clone();
    assert!(set.verify_commit(&c.net(), &twice).is_err());

    // A block applies with its parent's signatures beside it, or without
    // them once a later commit covers it; never with others.
    let sigs = c.sigs().unwrap();
    let ok = |p: Parent<'_>| c.ledger.after_block(&good, p).map(|x| x.1);
    assert!(ok(Parent::Signed(Some(&sigs))).is_ok());
    assert_eq!(ok(Parent::Proven), ok(Parent::Signed(Some(&sigs))));
    assert!(ok(Parent::Signed(None)).is_err());
    let mut other = sigs.clone();
    other.0.swap(0, 1);
    assert!(ok(Parent::Signed(Some(&other))).is_err());
    // Too few signers are refused in both cases.
    let mut few = full;
    few.sigs.truncate(4);
    let (kept, sigs) = few.split();
    let mut thin = good.clone();
    thin.parent_commit = Some(kept);
    thin.header.body = Block::body_hash(&thin.parent_commit, &thin.txs);
    for p in [Parent::Proven, Parent::Signed(Some(&sigs))] {
        assert_eq!(
            c.ledger.after_block(&thin, p).map(|_| ()),
            Err(Error::Commit("less than a quorum"))
        );
    }
}

/// Restart in the middle: an error or a crash leaves the old state.
#[test]
fn a_refused_block_changes_nothing() {
    let mut c = Chain::new(4, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 3);
    let before = c.ledger.snapshot();
    let txs = [c.pay(&a, &b, 5), c.faucet(&b, bhram(7))];
    let (block, _) = c.build(MIN_BLOCK_MS, &txs);
    let block = block.unwrap();
    let remake = |mut b: Block| {
        b.header.body = Block::body_hash(&b.parent_commit, &b.txs);
        b.header.tx_root = Block::tx_root(&b.txs);
        b
    };
    let mut cases = Vec::new();
    let mut x = block.clone();
    x.txs.push(txs[0].clone());
    cases.push(remake(x));
    let mut x = block.clone();
    x.header.state_root = Hash32([9; 32]);
    cases.push(x);
    let mut x = block.clone();
    x.header.next_validators = Hash32([9; 32]);
    cases.push(x);
    let mut x = block.clone();
    x.txs.pop();
    cases.push(remake(x));
    for bad in cases {
        assert!(c.try_block(&bad).is_err());
        assert_eq!(c.ledger.snapshot(), before);
    }
    c.push(block);
    assert_ne!(c.ledger.snapshot(), before);
}

/// A locked note obeys its lock on every path out of the ledger, and
/// what comes back out of a bond or a stake is an ordinary note again
/// only after the lock had opened.
#[test]
fn a_locked_note_leaves_only_through_the_gate_on_every_path() {
    let mut c = Chain::new(4, EPOCH);
    let (a, v) = (key(3, 0), key(5, 0));
    c.fund(&a, 10);
    let extra = key(6, 0);
    c.fund(&extra, 1);
    let tx = c.pay(&extra, &a, 50 * MICRO_PER_BHRAM);
    c.block(MIN_BLOCK_MS, &[tx]);
    let opens = c.ledger.time_ms() + 200 * HEARTBEAT_MS / 100;
    let total = c.balance(&a);
    let mut lock = c.act(&a, Payload::Transfer, &[], &[]);
    lock.outputs = vec![TxOut {
        value: amt(total - MIN_FEE_MICRO),
        owner: a.commit(),
        lock: Some(Lock::Timelock {
            unlock_at_ms: opens,
        }),
    }];
    lock.sign(&a).unwrap();
    c.block(MIN_BLOCK_MS, &[lock]);
    let note = c.ledger.notes_of(&a.commit())[0].clone();
    assert!(note.lock.is_some());
    let val = note.value.micro();
    let out = |p: Payload| {
        let left = val - p.absorbs().micro() - MIN_FEE_MICRO;
        c.signed(
            p,
            vec![note.id],
            vec![(a.commit(), left)],
            MIN_FEE_MICRO,
            &[&a, &v],
        )
    };
    let paths = [
        out(Payload::Transfer),
        out(Payload::Bond {
            validator: v.commit(),
            owner: a.commit(),
            amount: bhram(1000),
            chain: c.chain_for(&v),
        }),
        out(Payload::Stake {
            owner: a.commit(),
            amount: bhram(20),
        }),
    ];
    for tx in &paths {
        assert_eq!(
            c.why(tx),
            Error::Spend(GateError::TooEarly),
            "{:?}",
            tx.kind()
        );
    }
    // `check_tx` and the block see block time, not the wall clock.
    let gap = opens - c.ledger.time_ms();
    let (none, refused) = c.build(gap - 1, &paths[..1]);
    assert!(refused.is_empty() && none.is_none_or(|b| b.txs.is_empty()));
    let (b, refused) = c.build(gap, &paths[1..2]);
    assert!(refused.is_empty(), "{refused:?}");
    c.push(b.unwrap());
    assert_eq!(c.ledger.supply().bonded, 1_000_000_000);
}

/// What a wallet does without trusting the node it talks to.
#[test]
fn a_wallet_can_check_a_note_from_a_header_and_a_commit() {
    let mut c = Chain::new(4, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 3);
    let tx = c.pay(&a, &b, 7);
    c.block(MIN_BLOCK_MS, &[tx]);
    c.until_epoch(2);
    let (block, commit) = c.blocks.last().unwrap();
    // The set travels as bytes and is the one the previous header named.
    let set = c.ledger.validators_at(block.header.height).unwrap();
    let parent = &c.blocks[c.blocks.len() - 2].0.header;
    let set = ValidatorSet::from_bytes(&set.to_bytes()).unwrap();
    assert_eq!(set.hash(), parent.next_validators);
    set.verify_commit(&c.net(), commit).unwrap();
    assert_eq!(commit.block, block.hash());

    // A payment and an epoch reward, both provable.
    let reward = c.ledger.notes_of(&key(2, 0).commit())[0].id;
    let paid = c.ledger.notes_of(&b.commit())[0].id;
    for id in [reward, paid] {
        let proof = c.ledger.prove_note(&id).unwrap();
        let bytes = proof.to_bytes();
        assert!(bytes.len() < 2_000, "{}", bytes.len());
        assert_eq!(
            NoteProof::from_bytes(&bytes)
                .unwrap()
                .verify(&block.header.state_root)
                .unwrap()
                .id,
            id
        );
        assert!(proof.verify(&parent.state_root).is_err());
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 1 << (i % 8);
            if let Ok(p) = NoteProof::from_bytes(&bad) {
                assert!(p.verify(&block.header.state_root).is_err(), "byte {i}");
            }
        }
    }
    // Once spent there is no proof under the new root.
    let old = c.ledger.prove_note(&paid).unwrap();
    let tx = c.signed(
        Payload::Transfer,
        vec![paid, c.ledger.notes_of(&a.commit())[0].id],
        vec![(a.commit(), {
            7 + c.ledger.notes_of(&a.commit())[0].value.micro() - MIN_FEE_MICRO
        })],
        MIN_FEE_MICRO,
        &[&a, &b],
    );
    c.block(MIN_BLOCK_MS, &[tx]);
    assert!(c.ledger.prove_note(&paid).is_none());
    assert!(old.verify(&c.ledger.state_root()).is_err());
}

/// Twenty years of daily epochs through real blocks with seven bonded
/// validators, so the whole validator share is really paid. Minutes of
/// signature work: `cargo test --release -- --ignored`.
#[test]
#[ignore = "takes minutes"]
fn twenty_years_of_blocks_follow_the_curve_and_stay_under_the_cap() {
    const DAY: u64 = 24 * 3600 * 1000;
    let mut c = Chain::new(1, DAY);
    for i in 0..7 {
        let (w, v, x) = (key(4, i), key(5, i), key(6, i));
        c.fund(&w, 10);
        c.fund(&x, 1);
        let tx = c.pay(&x, &w, MICRO_PER_BHRAM);
        c.block(MIN_BLOCK_MS, &[tx]);
        let tx = c.bond(&w, &v, bhram(1000));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v);
    }
    let last = key(5, 6);
    while !c.seated(&last) {
        c.block(DAY, &[]);
    }
    c.block(DAY, &[]);
    let mut issued = c.ledger.supply().issued;
    for day in 0..20 * 365 {
        // Only the last block is needed to build the next one.
        c.blocks.drain(..c.blocks.len() - 1);
        // From ten million minted on a bond must be 10,000. They have
        // earned it long before.
        let more: Vec<Tx> = if day == 100 {
            (0..7)
                .map(|i| c.bond(&key(4, i), &key(5, i), bhram(9_000)))
                .collect()
        } else {
            vec![]
        };
        let r = c.block(DAY, &more);
        let e = r.epoch.expect("every block opens an epoch");
        // The carried remainder is worth less than one micro-unit.
        let exact = emission::epoch_pool(issued, DAY, 0).unwrap().0;
        assert!(e.pool == exact || e.pool == exact + 1, "day {day}");
        // Nobody did duty: a fifth stays unissued.
        assert_eq!(e.issued, e.pool - e.pool / 5, "day {day}");
        issued += e.issued;
        assert_eq!(c.ledger.supply().issued, issued);
        assert!(issued <= SUPPLY_CAP_MICRO);
    }
    assert_eq!(c.ledger.min_bond(), 10_000 * MICRO_PER_BHRAM);
    println!(
        "issued after 20 years: {} of {} BHRAM",
        issued / MICRO_PER_BHRAM,
        SUPPLY_CAP_BHRAM
    );
}
