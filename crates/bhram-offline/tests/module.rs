//! Bond, claim, settlement, copy, payout: the ledger side.
use bhram_core::{Hash32, OwnerCommit};
use bhram_offline::module::{self, Call};
use bhram_offline::testbed::*;
use bhram_offline::*;

const DAY: u64 = 24 * HOUR;

fn world() -> World {
    World::new(Params::V1)
}
/// A wallet with a phone, seven days old.
fn ready(w: &mut World, n: u64, chip: bool, deposit: u64) -> Phone {
    let p = Phone::new(n, chip);
    w.join(&p, bhr(deposit));
    p
}
fn free(w: &World, p: &Phone) -> u64 {
    module::account(&w.host, &p.owner)
        .unwrap()
        .unwrap()
        .free
        .micro()
}

#[test]
fn seven_days_limits_and_live_cap() {
    let mut w = world();
    let a = ready(&mut w, 1, true, 400);
    let b = ready(&mut w, 2, false, 400);
    for p in [&a, &b] {
        w.fund(&p.owner, bhr(1000));
    }
    assert!(w.issue(&a, LotKind::Note, bhr(10), 1).is_err(), "too young");
    w.wait(7 * DAY - 1);
    assert!(w.issue(&a, LotKind::Note, bhr(10), 1).is_err(), "too young");
    w.wait(1);
    // Chip: 100 at most, bond 3 times. No chip: 25 at most, 5 times.
    assert!(w.issue(&a, LotKind::Note, bhr(101), 1).is_err());
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    assert_eq!((n.tier, n.bond), (Tier::Chip, bhr(300)));
    assert_eq!(free(&w, &a), bhr(100).micro());
    // The live total is capped by the free deposit.
    assert!(w.issue(&a, LotKind::Note, bhr(34), 2).is_err());
    w.issue(&a, LotKind::Note, bhr(33), 2).unwrap();
    assert!(w.issue(&b, LotKind::Note, bhr(26), 3).is_err());
    let n = w.issue(&b, LotKind::Note, bhr(25), 3).unwrap();
    assert_eq!((n.tier, n.bond), (Tier::Plain, bhr(125)));
    // Locked bond cannot be taken out.
    let take = |amount| Call::Withdraw {
        owner: a.owner,
        amount,
    };
    assert!(w.run(&[a.owner], &a.owner, &take(bhr(2))).is_err());
    assert!(w.run(&[], &a.owner, &take(bhr(1))).is_err(), "not signed");
    w.run(&[a.owner], &a.owner, &take(bhr(1))).unwrap();
    // Old chip evidence no longer counts.
    w.wait(31 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(25), 4).unwrap();
    assert_eq!(n.tier, Tier::Plain);
}

#[test]
fn honest_payment_settles_and_the_bond_returns() {
    let mut w = world();
    let (a, b) = (ready(&mut w, 1, true, 300), Phone::new(2, false));
    w.fund(&a.owner, bhr(100));
    w.wait(7 * DAY);
    let all = w.host.total();
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let hop = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    let at = chain_of(&n, std::slice::from_ref(&hop), &[]);
    w.wait(HOUR);
    w.redeem(
        &n.id,
        std::slice::from_ref(&hop),
        Some(claim_sign(&b, &at, &n.id)),
    )
    .unwrap();
    assert!(
        w.redeem(&n.id, std::slice::from_ref(&hop), None).is_err(),
        "nothing new"
    );
    w.wait(6 * HOUR - 1);
    assert_eq!(w.balance(&b.owner), 0, "still settling");
    w.wait(120_000);
    assert_eq!(w.balance(&b.owner), bhr(100).micro());
    // Again after payment: refused, and nothing is paid twice.
    assert!(w
        .redeem(&n.id, &[hop], Some(claim_sign(&b, &at, &n.id)))
        .is_err());
    assert_eq!(free(&w, &a), 0, "bond still locked");
    w.wait(30 * HOUR);
    assert_eq!(free(&w, &a), bhr(300).micro());
    assert_eq!((w.host.burned, w.host.insurance), (0, 0));
    assert_eq!(w.host.total(), all);
    assert!(module::lot(&w.host, &n.id).unwrap().is_none(), "cleaned up");
    assert!(!w.flagged(&a.owner) && !w.flagged(&b.owner));
}

#[test]
fn unspent_note_goes_back_and_state_is_clean() {
    let mut w = world();
    let a = ready(&mut w, 1, false, 125);
    w.fund(&a.owner, bhr(25));
    w.wait(7 * DAY);
    let empty = w.host.records.len();
    let n = w.issue(&a, LotKind::Note, bhr(25), 1).unwrap();
    // The issuer takes it back himself after a while.
    let start = chain_of(&n, &[], &[]);
    w.redeem(&n.id, &[], Some(claim_sign(&a, &start, &n.id)))
        .unwrap();
    w.wait(7 * HOUR);
    assert_eq!(w.balance(&a.owner), bhr(25).micro());
    // Another one is simply forgotten.
    w.wait(2 * DAY);
    w.issue(&a, LotKind::Note, bhr(25), 2).unwrap();
    w.wait(3 * DAY);
    assert_eq!(free(&w, &a), bhr(150).micro());
    assert!(
        w.host.records.len() <= empty + 1,
        "only the time cursor is new"
    );
}

#[test]
fn copy_is_caught_flagged_and_paid_by_the_bond() {
    let mut w = world();
    let a = ready(&mut w, 1, true, 600);
    w.fund(&a.owner, bhr(200));
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let to_b = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    let to_c = steal_sign(&a, &start, &n, &n, 1, c.id(), 2, now);
    let (at_b, at_c) = (
        chain_of(&n, std::slice::from_ref(&to_b), &[]),
        chain_of(&n, std::slice::from_ref(&to_c), &[]),
    );
    w.redeem(&n.id, &[to_b], Some(claim_sign(&b, &at_b, &n.id)))
        .unwrap();
    w.wait(3 * HOUR);
    w.redeem(&n.id, &[to_c], Some(claim_sign(&c, &at_c, &n.id)))
        .unwrap();
    // What a wallet reads out of proven records.
    let raw = |k: Hash32| w.host.records.get(&k).unwrap().clone();
    let bytes = raw(module::account_key(&a.owner));
    assert_eq!(module::account_from(&bytes).unwrap().free, bhr(300));
    let bytes = raw(module::state_key(&n.id));
    assert!(module::state_from(&bytes).unwrap().contested);
    assert!(
        module::account_from(&bytes).is_err(),
        "another kind of record"
    );
    let bytes = raw(module::device_key(&a.id()));
    assert_eq!(module::device_from(&bytes).unwrap().owner, a.owner);
    // What a node needs for its index.
    assert_eq!(n.id, module::lot_id(&a.owner, 1));
    assert_eq!(
        module::account(&w.host, &a.owner).unwrap().unwrap().issued,
        1
    );
    // At once: penalty gone, wallet flagged.
    assert_eq!(w.host.insurance, bhr(100).micro());
    assert!(w.flagged(&a.owner) && w.flagged(&a.id()));
    assert!(!w.flagged(&b.owner) && !w.flagged(&c.owner));
    assert!(
        w.issue(&a, LotKind::Note, bhr(10), 9).is_err(),
        "never again"
    );
    w.wait(100 * DAY);
    assert!(
        w.issue(&a, LotKind::Note, bhr(10), 9).is_err(),
        "never again"
    );
    // Both harmed receivers are whole.
    assert_eq!(w.balance(&b.owner), bhr(100).micro());
    assert_eq!(w.balance(&c.owner), bhr(100).micro());
    assert_eq!(
        free(&w, &a),
        bhr(300).micro(),
        "the second bond was not touched"
    );
}

#[test]
fn copy_found_after_settlement_still_costs_the_bond() {
    let mut w = world();
    let a = ready(&mut w, 1, false, 125);
    w.fund(&a.owner, bhr(25));
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(25), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let to_b = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    let to_c = steal_sign(&a, &start, &n, &n, 1, c.id(), 2, now);
    let at_b = chain_of(&n, std::slice::from_ref(&to_b), &[]);
    w.redeem(&n.id, &[to_b], Some(claim_sign(&b, &at_b, &n.id)))
        .unwrap();
    w.wait(20 * HOUR);
    assert_eq!(w.balance(&b.owner), bhr(25).micro());
    // C comes late, shown by somebody else and without a claim.
    w.redeem(&n.id, &[to_c], None).unwrap();
    w.wait(20 * HOUR);
    assert_eq!(w.balance(&c.id()), bhr(25).micro());
    assert_eq!(w.balance(&b.owner), bhr(25).micro(), "not paid twice");
    assert_eq!(w.host.insurance, bhr(100).micro());
    assert_eq!(w.host.bucket, 0);
}

/// A passes to B, B passes on to C and D: B's bond pays, A is clean.
#[test]
fn a_relay_answers_with_his_own_bond() {
    let mut w = World::new(FOUR_HOPS);
    let a = ready(&mut w, 1, true, 300);
    let b = ready(&mut w, 2, true, 300);
    w.fund(&a.owner, bhr(100));
    let (c, d) = (Phone::new(3, false), Phone::new(4, false));
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let relay = w.issue(&b, LotKind::Relay, bhr(100), 2).unwrap();
    let now = w.host.time_ms;
    let h0 = steal_sign(&a, &chain_of(&n, &[], &[]), &n, &n, 1, b.id(), 1, now);
    let at_b = chain_of(&n, std::slice::from_ref(&h0), &[]);
    let to_c = steal_sign(&b, &at_b, &n, &relay, 2, c.id(), 2, now);
    let to_d = steal_sign(&b, &at_b, &n, &relay, 2, d.id(), 3, now);
    // B also claims for himself: a third receiver, the chain.
    w.redeem(
        &n.id,
        std::slice::from_ref(&h0),
        Some(claim_sign(&b, &at_b, &n.id)),
    )
    .unwrap();
    for (to, who) in [(to_c, &c), (to_d, &d)] {
        let hops = [h0.clone(), to];
        let at = chain_of(&n, &hops, &[&relay]);
        w.redeem(&n.id, &hops, Some(claim_sign(who, &at, &n.id)))
            .unwrap();
    }
    assert!(w.flagged(&b.owner) && !w.flagged(&a.owner));
    w.wait(3 * DAY);
    assert_eq!(w.balance(&c.owner), bhr(100).micro());
    assert_eq!(w.balance(&d.owner), bhr(100).micro());
    assert_eq!(w.balance(&b.owner), 0);
    assert_eq!(free(&w, &a), bhr(300).micro());
    assert_eq!(free(&w, &b), 0);
}

/// Someone shows an old state of the note; the real holder still wins.
#[test]
fn an_out_of_date_history_harms_nobody() {
    let mut w = World::new(FOUR_HOPS);
    let a = ready(&mut w, 1, true, 300);
    let b = ready(&mut w, 2, true, 300);
    w.fund(&a.owner, bhr(100));
    let c = Phone::new(3, false);
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let relay = w.issue(&b, LotKind::Relay, bhr(100), 2).unwrap();
    let now = w.host.time_ms;
    let h0 = steal_sign(&a, &chain_of(&n, &[], &[]), &n, &n, 1, b.id(), 1, now);
    let at_b = chain_of(&n, std::slice::from_ref(&h0), &[]);
    let h1 = steal_sign(&b, &at_b, &n, &relay, 2, c.id(), 2, now);
    w.redeem(&n.id, std::slice::from_ref(&h0), None).unwrap();
    w.wait(29 * HOUR);
    w.redeem(&n.id, &[h0, h1], None).unwrap();
    w.wait(3 * DAY);
    assert_eq!(w.balance(&c.id()), bhr(100).micro());
    assert_eq!(w.balance(&b.id()), 0);
    assert!(!w.flagged(&a.owner) && !w.flagged(&b.owner));
    assert_eq!(
        (free(&w, &a), free(&w, &b)),
        (bhr(300).micro(), bhr(300).micro())
    );
}

#[test]
fn a_free_proof_works_once_and_needs_the_real_history() {
    let mut w = world();
    let a = ready(&mut w, 1, true, 300);
    w.fund(&a.owner, bhr(100));
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    let stranger = ready(&mut w, 5, false, 1);
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let nobody = OwnerCommit([1; 32]);
    // A stranger signs two hops about a note he never had.
    for index in [0u8, 1] {
        let fake = Chain {
            holder: stranger.id(),
            tip: n.id,
            next: index,
            last_ms: now,
        };
        let x = steal_sign(&stranger, &fake, &n, &n, 1, b.id(), 1, now);
        let y = steal_sign(&stranger, &fake, &n, &n, 1, c.id(), 2, now);
        let proof = Box::new(CopyProof::new(x.clone(), y).unwrap());
        for history in [vec![], vec![x]] {
            let r = w.run(
                &[],
                &nobody,
                &Call::CopyProof {
                    proof: proof.clone(),
                    history,
                },
            );
            assert!(r.is_err());
        }
    }
    let s = module::lot_state(&w.host, &n.id).unwrap().unwrap();
    assert!(!s.contested && !w.flagged(&stranger.owner));
    // The issuer really copies.
    let start = chain_of(&n, &[], &[]);
    let x = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    let y = steal_sign(&a, &start, &n, &n, 1, c.id(), 2, now);
    let proof = Box::new(CopyProof::new(y, x).unwrap());
    let call = Call::CopyProof {
        proof,
        history: vec![],
    };
    assert_eq!(module::may_flag(&call), vec![a.id()]);
    w.run(&[], &nobody, &call).unwrap();
    assert!(w.flagged(&a.owner));
    let after = w.host.records.clone();
    assert!(w.run(&[], &nobody, &call).is_err(), "known already");
    assert_eq!(after, w.host.records);
    // Nobody claims: everything ends in insurance and fire.
    w.wait(3 * DAY);
    assert_eq!(w.host.insurance + w.host.burned, bhr(400).micro());
}

/// More claims than one block can pay.
#[test]
fn many_copies_are_paid_in_bounded_steps() {
    let mut w = world();
    let a = ready(&mut w, 1, false, 125);
    w.fund(&a.owner, bhr(25));
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(25), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let victims: Vec<Phone> = (100..180).map(|i| Phone::new(i, false)).collect();
    for (i, v) in victims.iter().enumerate() {
        let h = steal_sign(&a, &start, &n, &n, 1, v.id(), i as u64, now);
        w.redeem(&n.id, &[h], None).unwrap();
    }
    w.host.time_ms += 24 * HOUR + 31 * 60_000;
    let mut blocks = 0;
    while victims.iter().any(|v| w.balance(&v.id()) == 0) {
        let before = w.host.wallets.len();
        w.block();
        w.audit();
        assert!(w.host.wallets.len() - before <= params::MAX_STEPS_PER_BLOCK as usize);
        blocks += 1;
        assert!(blocks < 50);
    }
    assert!(blocks > 2);
    // Five would be whole; of eighty each gets one part of 76.
    let share = bhr(25).micro() / 76;
    assert!(victims.iter().all(|v| w.balance(&v.id()) == share));
    w.wait(3 * DAY);
    assert_eq!(w.host.bucket, 0);
}

#[test]
fn a_chip_phone_must_use_its_chip() {
    let mut w = world();
    let mut a = ready(&mut w, 1, true, 300);
    w.fund(&a.owner, bhr(100));
    let b = Phone::new(2, false);
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    // The software key was stolen, the chip was not.
    a.chip = None;
    let h = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    assert!(w.redeem(&n.id, std::slice::from_ref(&h), None).is_err());
    a.chip = Some(SoftChip::new(77));
    let wrong = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    assert!(w.redeem(&n.id, std::slice::from_ref(&wrong), None).is_err());
    let c = steal_sign(&a, &start, &n, &n, 1, Phone::new(3, false).id(), 1, now);
    let proof = Box::new(CopyProof::new(wrong, c).unwrap());
    let call = Call::CopyProof {
        proof,
        history: vec![],
    };
    assert!(
        w.run(&[], &b.owner, &call).is_err(),
        "the thief cannot frame the owner"
    );
    assert!(!w.flagged(&a.owner));
    // Nor can the chip be dropped or exchanged later.
    let call = Call::Device {
        owner: a.owner,
        device: a.id(),
        evidence: None,
    };
    assert!(w.run(&[a.owner, a.id()], &a.owner, &call).is_err());
}

#[test]
fn default_rules_give_nobody_the_chip_limit() {
    let mut w = world();
    w.rules = module::Offline::default();
    let p = Phone::new(1, false);
    w.join(&p, bhr(1000));
    let chip = SoftChip::new(1);
    let evidence = Some(attest::Evidence::Apple {
        attestation: vec![1, 2, 3],
        key: chip.key(),
    });
    let call = Call::Device {
        owner: p.owner,
        device: p.id(),
        evidence,
    };
    assert!(w.run(&[p.owner, p.id()], &p.owner, &call).is_err());
    w.fund(&p.owner, bhr(100));
    w.wait(7 * DAY);
    assert!(w.issue(&p, LotKind::Note, bhr(26), 1).is_err());
    assert_eq!(
        w.issue(&p, LotKind::Note, bhr(25), 1).unwrap().tier,
        Tier::Plain
    );
}

/// Both kinds of chip key do the same job, and only the registered one.
#[test]
fn a_post_quantum_chip_works_like_the_other() {
    let mut w = world();
    let mut a = Phone::new(1, true);
    a.chip = Some(SoftChip::post_quantum(1));
    w.join(&a, bhr(300));
    w.fund(&a.owner, bhr(100));
    let b = Phone::new(2, false);
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    assert_eq!(n.tier, Tier::Chip);
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let good = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    assert!(matches!(good.chip, Some(ChipSig::MlDsa65(_))));
    // The old kind of signature, another chip of the new kind, none.
    for chip in [
        Some(SoftChip::new(1)),
        Some(SoftChip::post_quantum(2)),
        None,
    ] {
        a.chip = chip;
        let bad = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
        assert!(w.redeem(&n.id, &[bad], None).is_err());
    }
    // A forged chip signature alone is worth nothing: without the
    // holder's own two signatures there is no payment.
    let mut forged = good.clone();
    forged.sig = steal_sign(&b, &start, &n, &n, 1, b.id(), 1, now).sig;
    assert!(w.redeem(&n.id, &[forged], None).is_err());
    w.redeem(&n.id, &[good], None).unwrap();
}

#[test]
fn too_late_is_too_late() {
    let mut w = world();
    let a = ready(&mut w, 1, true, 300);
    w.fund(&a.owner, bhr(100));
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let x = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    let y = steal_sign(&a, &start, &n, &n, 1, c.id(), 2, now);
    w.wait(30 * HOUR);
    assert!(w.redeem(&n.id, std::slice::from_ref(&x), None).is_err());
    w.wait(7 * HOUR);
    // Bond and value are back with the issuer, but the flag still lands.
    assert_eq!(free(&w, &a), bhr(400).micro());
    let proof = Box::new(CopyProof::new(x, y).unwrap());
    w.run(
        &[],
        &b.owner,
        &Call::CopyProof {
            proof,
            history: vec![],
        },
    )
    .unwrap();
    assert!(w.flagged(&a.owner));
}

/// The shorter life of a note without a chip is a rule of the chain, not
/// only of the receiver's phone.
#[test]
fn a_note_without_a_chip_dies_after_half_an_hour() {
    let mut w = world();
    let a = ready(&mut w, 1, false, 250);
    w.fund(&a.owner, bhr(50));
    let b = Phone::new(2, false);
    w.wait(7 * DAY);
    for (minutes, good) in [(29, true), (30, false)] {
        let n = w.issue(&a, LotKind::Note, bhr(25), minutes).unwrap();
        w.wait(minutes * 60_000);
        let start = chain_of(&n, &[], &[]);
        let h = steal_sign(&a, &start, &n, &n, minutes, b.id(), 1, w.host.time_ms);
        assert_eq!(
            w.redeem(&n.id, &[h], None).is_ok(),
            good,
            "{minutes} minutes"
        );
    }
    w.wait(2 * DAY);
    assert_eq!(w.balance(&b.id()), bhr(25).micro());
    assert_eq!(
        free(&w, &a),
        bhr(275).micro(),
        "bonds and the unused note are back"
    );
}

/// The history with the passed-on hop arrives first, the relay's own
/// claim after it. His bond must go in this order too.
#[test]
fn a_relay_who_claims_after_passing_on_loses_his_bond() {
    for claim_first in [true, false] {
        let mut w = World::new(FOUR_HOPS);
        let a = ready(&mut w, 1, true, 300);
        let b = ready(&mut w, 2, true, 300);
        w.fund(&a.owner, bhr(100));
        let c = Phone::new(3, false);
        w.wait(7 * DAY);
        let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
        let relay = w.issue(&b, LotKind::Relay, bhr(100), 2).unwrap();
        let now = w.host.time_ms;
        let h0 = steal_sign(&a, &chain_of(&n, &[], &[]), &n, &n, 1, b.id(), 1, now);
        let at_b = chain_of(&n, std::slice::from_ref(&h0), &[]);
        let h1 = steal_sign(&b, &at_b, &n, &relay, 2, c.id(), 2, now);
        let claim = claim_sign(&b, &at_b, &n.id);
        if claim_first {
            w.redeem(&n.id, std::slice::from_ref(&h0), Some(claim))
                .unwrap();
            w.redeem(&n.id, &[h0, h1], None).unwrap();
        } else {
            w.redeem(&n.id, &[h0.clone(), h1], None).unwrap();
            w.redeem(&n.id, &[h0], Some(claim)).unwrap();
        }
        assert!(w.flagged(&b.owner) && !w.flagged(&a.owner));
        w.wait(4 * DAY);
        assert_eq!(free(&w, &b), 0, "claim first: {claim_first}");
        assert_eq!(free(&w, &a), bhr(300).micro());
        assert_eq!(w.balance(&c.id()), bhr(100).micro());
        assert_eq!(w.balance(&b.owner), 0);
    }
}

/// Many notes fall due in one minute, more than one block can settle.
/// A copy shown right then must not find a note half paid, or its harmed
/// receivers would lose the bond.
#[test]
fn a_copy_shown_while_payouts_queue_up_still_pays_the_harmed() {
    const N: u64 = 40;
    let mut w = world();
    let a = ready(&mut w, 1, false, 5 * N);
    w.fund(&a.owner, bhr(N));
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    w.wait(7 * DAY);
    let mut notes = Vec::new();
    // The last one is copied at once. It has two claims, so the steps of
    // a block do not come out even for the others.
    for i in 0..N {
        let n = w.issue(&a, LotKind::Note, bhr(1), i).unwrap();
        let start = chain_of(&n, &[], &[]);
        let now = w.host.time_ms;
        let to_b = steal_sign(&a, &start, &n, &n, i, b.id(), 1, now);
        let to_c = steal_sign(&a, &start, &n, &n, i, c.id(), 2, now);
        let at = chain_of(&n, std::slice::from_ref(&to_b), &[]);
        w.redeem(&n.id, &[to_b], Some(claim_sign(&b, &at, &n.id)))
            .unwrap();
        if i == N - 1 {
            w.redeem(&n.id, &[to_c], None).unwrap();
        } else {
            notes.push((n, to_c));
        }
    }
    w.host.time_ms += 6 * HOUR + 60_000;
    w.block();
    let paid = w.balance(&b.owner) / bhr(1).micro();
    assert!(0 < paid && paid < N, "one block pays a part: {paid}");
    for (n, to_c) in notes {
        w.redeem(&n.id, &[to_c], None).unwrap();
    }
    w.wait(2 * DAY);
    assert_eq!(w.balance(&b.owner), bhr(N).micro());
    assert_eq!(w.balance(&c.id()), bhr(N).micro());
    assert_eq!(free(&w, &a), 0);
}

/// The owner lost his phone and recovered his wallet. What the old phone
/// paid stays paid; everything else is the new wallet's.
#[test]
fn a_recovered_wallet_keeps_its_word_and_its_deposit() {
    let mut w = world();
    let a = ready(&mut w, 1, true, 600);
    w.fund(&a.owner, bhr(200));
    let b = Phone::new(2, false);
    let new = Phone::new(7, true);
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    // A second note stays in the lost phone and is never claimed.
    w.issue(&a, LotKind::Note, bhr(50), 2).unwrap();
    // The recovery takes effect while both notes are out.
    w.host.heirs.insert(a.owner, new.owner);
    let now = w.host.time_ms;
    let hop = steal_sign(&a, &chain_of(&n, &[], &[]), &n, &n, 1, b.id(), 1, now);
    let at = chain_of(&n, std::slice::from_ref(&hop), &[]);
    w.redeem(&n.id, &[hop], Some(claim_sign(&b, &at, &n.id)))
        .unwrap();
    // The old keys open nothing.
    let take = |amount| Call::Withdraw {
        owner: a.owner,
        amount,
    };
    assert!(w.run(&[a.owner], &a.owner, &take(bhr(1))).is_err());
    assert!(w.issue(&a, LotKind::Note, bhr(50), 3).is_err());
    let another = Phone::new(8, false);
    let name = |id| Call::Device {
        owner: a.owner,
        device: id,
        evidence: None,
    };
    let old_keys = [a.owner, another.id()];
    assert!(w.run(&old_keys, &a.owner, &name(another.id())).is_err());
    w.wait(2 * DAY);
    assert_eq!(w.balance(&b.owner), bhr(100).micro(), "paid in full");
    // The new wallet has the deposit, both bonds and the unused note.
    assert_eq!(free(&w, &a), bhr(650).micro());
    w.run(&[new.owner], &new.owner, &take(bhr(150))).unwrap();
    assert_eq!(w.balance(&new.owner), bhr(150).micro());
    // It can name a phone for the old account and pay from it at once.
    let ok = [new.owner, another.id()];
    w.run(&ok, &new.owner, &name(another.id())).unwrap();
    let issue = Call::Issue {
        owner: a.owner,
        device: another.id(),
        kind: LotKind::Note,
        value: bhr(25),
        ladder: ladder_of(9).top(),
    };
    w.run(&[new.owner], &new.owner, &issue).unwrap();
    assert!(!w.flagged(&a.owner) && !w.flagged(&new.owner));
}

/// The thief who has the old phone copies a note. The old name is flagged
/// for good, the owner's new wallet is not, and nobody can use the old
/// account for new notes.
#[test]
fn a_copy_by_a_lost_phone_flags_the_old_name_only() {
    let mut w = world();
    let a = ready(&mut w, 1, true, 600);
    w.fund(&a.owner, bhr(100));
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    let new = Phone::new(7, true);
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    w.host.heirs.insert(a.owner, new.owner);
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    for (to, i) in [(&b, 1), (&c, 2)] {
        let hop = steal_sign(&a, &start, &n, &n, 1, to.id(), i, now);
        w.redeem(&n.id, &[hop], None).unwrap();
    }
    assert!(w.flagged(&a.owner) && w.flagged(&a.id()));
    assert!(!w.flagged(&new.owner));
    w.wait(2 * DAY);
    assert_eq!(w.balance(&b.id()), bhr(100).micro());
    assert_eq!(w.balance(&c.id()), bhr(100).micro());
    // The bond of that note is gone, the rest of the deposit is not.
    assert_eq!(free(&w, &a), bhr(300).micro());
    let issue = |owner, device| Call::Issue {
        owner,
        device,
        kind: LotKind::Note,
        value: bhr(25),
        ladder: ladder_of(9).top(),
    };
    let by = [new.owner];
    w.fund(&new.owner, bhr(25));
    let old = w.run(&by, &new.owner, &issue(a.owner, a.id()));
    assert_eq!(old, Err(Error::Rule("this wallet is flagged for good")));
    let all = Call::Withdraw {
        owner: a.owner,
        amount: bhr(300),
    };
    w.run(&by, &new.owner, &all).unwrap();
    // A fresh start under the new name, with the wait of a new wallet.
    w.join(&new, bhr(75));
    assert!(w.run(&by, &new.owner, &issue(new.owner, new.id())).is_err());
    w.wait(7 * DAY);
    w.run(&by, &new.owner, &issue(new.owner, new.id())).unwrap();
}

/// The cheat's own names among the "harmed": his second phone, and a
/// claim paid out to his wallet. They get nothing, and their share does
/// not go to the others either.
#[test]
fn the_flagged_wallet_gets_no_compensation() {
    let mut w = world();
    let a = ready(&mut w, 1, false, 125);
    w.fund(&a.owner, bhr(25));
    let second = Phone {
        owner: a.owner,
        ..Phone::new(4, false)
    };
    let register = Call::Device {
        owner: a.owner,
        device: second.id(),
        evidence: None,
    };
    w.run(&[a.owner, second.id()], &a.owner, &register).unwrap();
    // A stranger's phone, but the money is to go to the cheat's wallet.
    let helper = Phone {
        owner: a.owner,
        ..Phone::new(5, false)
    };
    let b = Phone::new(2, false);
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(25), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    for (i, p) in [&b, &second, &helper].into_iter().enumerate() {
        let hop = steal_sign(&a, &start, &n, &n, 1, p.id(), i as u64, now);
        let at = chain_of(&n, std::slice::from_ref(&hop), &[]);
        let claim = claim_sign(p, &at, &n.id);
        w.redeem(&n.id, &[hop], Some(claim)).unwrap();
    }
    w.wait(2 * DAY);
    // The bond covers three claims, and only one of them is paid.
    let share = bhr(25).micro();
    assert_eq!(w.balance(&b.owner), share);
    assert_eq!(w.balance(&a.owner) + w.balance(&second.id()), 0);
    assert_eq!(w.host.insurance, bhr(150).micro() - share);
}

/// Before 22 Dec 2026 a cheat could pay with any number of notes, let the
/// emergency lock come before his payees were online, and have every value
/// and every bond back: goods for nothing. Now the payees are paid.
#[test]
fn the_lock_takes_nothing_from_a_payee() {
    let mut w = world();
    let a = ready(&mut w, 1, false, 125 * 4);
    w.fund(&a.owner, bhr(25 * 4));
    let shop = ready(&mut w, 2, false, 1);
    w.wait(7 * DAY);
    let mut shown = Vec::new();
    for i in 0..4 {
        let n = w.issue(&a, LotKind::Note, bhr(25), i).unwrap();
        let start = chain_of(&n, &[], &[]);
        let now = w.host.time_ms;
        shown.push((
            n.id,
            steal_sign(&a, &start, &n, &n, i, shop.id(), i, now),
            n,
        ));
    }
    w.host.locked = true;
    w.wait(20 * HOUR);
    for (id, hop, n) in &shown[..3] {
        let at = chain_of(n, std::slice::from_ref(hop), &[]);
        let signed = claim_sign(&shop, &at, id);
        assert!(w
            .redeem(id, std::slice::from_ref(hop), Some(signed))
            .is_err());
        w.redeem(id, std::slice::from_ref(hop), None).unwrap();
    }
    w.wait(2 * DAY);
    // To the wallet of the shop's phone, whose backup key counts.
    assert_eq!(w.balance(&shop.owner), bhr(75).micro());
    // The one that nobody showed in its time, and the bonds, are back.
    assert_eq!(free(&w, &a), bhr(500 + 25).micro());
    assert!(!w.flagged(&a.owner));
}

/// Two receivers of one note under the lock. A proof of a copy counts no
/// more, but the issuer does not get his money back either: `k` copies cost
/// him note and bond as before, only that they wait for the next release.
#[test]
fn copies_shown_under_the_lock_bring_the_issuer_nothing() {
    for before in [false, true] {
        let mut w = world();
        let a = ready(&mut w, 1, true, 300);
        w.fund(&a.owner, bhr(100));
        let (b, c) = (Phone::new(2, false), Phone::new(3, false));
        w.wait(7 * DAY);
        let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
        let now = w.host.time_ms;
        let start = chain_of(&n, &[], &[]);
        let x = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
        let y = steal_sign(&a, &start, &n, &n, 1, c.id(), 2, now);
        w.host.locked = !before;
        w.redeem(&n.id, std::slice::from_ref(&x), None).unwrap();
        w.host.locked = true;
        w.redeem(&n.id, std::slice::from_ref(&y), None).unwrap();
        let known = w.redeem(&n.id, std::slice::from_ref(&y), None);
        assert_eq!(known, Err(Error::Rule("nothing new")));
        w.wait(5 * DAY);
        // Who was shown before the lock is sure and is paid.
        let sure = if before { bhr(100).micro() } else { 0 };
        assert_eq!((w.balance(&b.id()), w.balance(&c.id())), (sure, 0));
        assert_eq!(free(&w, &a), 0, "neither value nor bond is back");
        assert_eq!(w.host.bucket, bhr(400).micro() - sure);
        assert!(
            !w.flagged(&a.owner),
            "no sentence on signatures that may be forged"
        );
        assert!(module::lot_state(&w.host, &n.id).unwrap().unwrap().doubt);
    }
}

/// Paid before the lock, a second receiver appears after it: the bond stays.
#[test]
fn a_second_receiver_under_the_lock_holds_the_bond() {
    let mut w = world();
    let a = ready(&mut w, 1, true, 300);
    w.fund(&a.owner, bhr(100));
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    w.wait(7 * DAY);
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let x = steal_sign(&a, &start, &n, &n, 1, b.id(), 1, now);
    let y = steal_sign(&a, &start, &n, &n, 1, c.id(), 2, now);
    let at = chain_of(&n, std::slice::from_ref(&x), &[]);
    w.redeem(&n.id, &[x], Some(claim_sign(&b, &at, &n.id)))
        .unwrap();
    w.wait(7 * HOUR);
    assert_eq!(w.balance(&b.owner), bhr(100).micro());
    w.host.locked = true;
    w.redeem(&n.id, &[y], None).unwrap();
    w.wait(5 * DAY);
    assert_eq!((free(&w, &a), w.host.bucket), (0, bhr(300).micro()));
}
