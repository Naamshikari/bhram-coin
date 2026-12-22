//! One test per finding of docs/reviews/DESIGN-CHECK-1.md, section 2.
//! Each fails when its fix is taken out (docs/SELFNAME.md, section 7).
mod common;
use bhram_core::encoding::Encode;
use bhram_selfname::circuit::Shape;
use bhram_selfname::hash;
use bhram_selfname::note::{challenge, Opening, Tap, PAIRS};
use bhram_selfname::rules;
use bhram_selfname::state::Event;
use bhram_selfname::Error;
use common::*;

/// S1: a claim seen on its way is worth nothing to anybody else.
#[test]
fn s1_only_the_payee_can_claim_and_only_it_is_paid() {
    let mut w = World::new(1);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, 25 * COIN, 0);
    let (payee, mallory) = (who(1), who(66));
    let req = w.request(payee);
    let tap = payer.pay(&note.id(), &req).unwrap();
    // Mallory relays P's claim as her own, then with herself in it.
    assert!(w.claim(mallory, &note.id(), &req, &tap).is_err());
    let mut hers = req.clone();
    hers.payee = mallory;
    assert!(w.claim(mallory, &note.id(), &hers, &tap).is_err());
    w.claim(payee, &note.id(), &req, &tap).unwrap();
    w.pass(7 * HOUR);
    assert_eq!(w.paid(payee), 25 * COIN);
    assert_eq!(w.paid(mallory), 0);
}

/// S1 again, with a request ground to the same challenge: only the note's
/// own key makes it a payment. Modelled by a tap whose opening is right.
#[test]
fn s1_a_ground_request_is_not_signed_by_the_payer() {
    let mut w = World::new(2);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, COIN, 0);
    let req = w.request(who(1));
    let good = payer.pay(&note.id(), &req).unwrap();
    let theirs = w.request(who(66));
    // As if 2^77 tries had found an opening that fits `theirs`.
    let opening = forge(&payer.s, &good.opening, challenge(&note, &req), challenge(&note, &theirs));
    let tap = Tap { opening, ..good };
    assert_eq!(
        w.claim(who(66), &note.id(), &theirs, &tap),
        Err(Error::BadTapKey)
    );
}

/// Turn an opening for `from` into one for `to`, as anybody can once `s`
/// is public.
fn forge(s: &[u8; 32], o: &Opening, from: u128, to: u128) -> Opening {
    let mut out = o.clone();
    for i in 0..PAIRS {
        let (a, b) = ((from >> i) & 1, (to >> i) & 1);
        if a == b {
            continue;
        }
        let x = o.revealed[i];
        out.hidden[i] = hash::leaf(&x, i as u32, a as u32);
        out.revealed[i] = if a == 0 { hash::add(&x, s) } else { hash::sub(&x, s) };
    }
    out
}

/// S2: a refund is built by the pool from an owner and the note's own
/// value. The record has no place for a finished commitment, whose value
/// nobody could see, and no owner serves two notes.
#[test]
fn s2_a_refund_is_worth_the_note_and_nothing_else() {
    let mut w = World::new(3);
    let mut payer = w.bonded();
    let before = w.host.taken;
    let note = w.arm(&mut payer, COIN, 0);
    assert_eq!(w.host.taken - before, u128::from(COIN));
    w.pass(31 * HOUR);
    assert_eq!(
        w.host.refunds,
        vec![(note.refund_owner, COIN, note.refund_blinding())]
    );
    let mut fresh = w.rng.fresh();
    let slot = |w: &mut World, p: &mut Wallet, f, s| {
        let record = p.prepare(COIN, (rules::epoch_of(w.now), s), f).unwrap();
        let a = bhram_selfname::wallet::Arming {
            record,
            bond_root: w.state.root(),
            proof: bhram_selfname::proof::Proof(vec![]),
        };
        w.state.arm(&mut w.host, &a, w.now)
    };
    let owner = fresh.refund_owner;
    slot(&mut w, &mut payer, fresh, 0).unwrap();
    fresh = w.rng.fresh();
    fresh.refund_owner = owner;
    assert!(slot(&mut w, &mut payer, fresh, 1).is_err());
}

/// S3: with `s` public, an outsider opens the note for as many requests
/// as he likes, and gets nothing; the victim is paid in full.
#[test]
fn s3_forged_claims_do_not_dilute_the_victim() {
    let mut w = World::new(4);
    let mut thief = w.bonded();
    let note = w.arm(&mut thief, 100 * COIN, 0);
    let mut twin = copy_of(&thief);
    let (r1, r2) = (w.request(who(1)), w.request(who(2)));
    let (t1, t2) = (
        thief.pay(&note.id(), &r1).unwrap(),
        twin.pay(&note.id(), &r2).unwrap(),
    );
    w.claim(who(1), &note.id(), &r1, &t1).unwrap();
    w.claim(who(2), &note.id(), &r2, &t2).unwrap();
    let (_, bond, s) = w.state.flagged[0];
    assert_eq!(s, thief.s);
    for i in 0..200u32 {
        let req = w.request(who(100 + (i % 100) as u8));
        let opening = forge(&s, &t1.opening, challenge(&note, &r1), challenge(&note, &req));
        assert_eq!(opening.root(challenge(&note, &req)), Some(note.r), "the forgery is real");
        let tap = Tap { opening, ..t1.clone() };
        let signer = req.payee;
        assert!(w.claim(signer, &note.id(), &req, &tap).is_err());
    }
    w.pass(48 * HOUR);
    assert_eq!(w.paid(who(1)), 100 * COIN);
    assert_eq!(w.paid(who(2)), 100 * COIN);
    assert!((100..200u8).all(|i| w.paid(who(i)) == 0));
    assert!(w.state.bonds[&bond].flag.as_ref().unwrap().closed);
}

/// S3: the thief himself can still make claims, with the tap key. The one
/// that proved the copy comes first; his later ones share the rest, and
/// he never gets the penalty back.
#[test]
fn s3_the_claim_that_proved_the_copy_is_paid_first() {
    let mut w = World::new(5);
    let mut thief = w.bonded();
    let note = w.arm(&mut thief, 100 * COIN, 0);
    let pay = |w: &mut World, t: &Wallet, to: u8| {
        let req = w.request(who(to));
        let tap = copy_of(t).pay(&note.id(), &req).unwrap();
        w.claim(who(to), &note.id(), &req, &tap)
    };
    pay(&mut w, &thief, 1).unwrap();
    pay(&mut w, &thief, 2).unwrap();
    for i in 10..210 {
        pay(&mut w, &thief, i).unwrap();
    }
    w.pass(60 * HOUR);
    assert_eq!(w.paid(who(2)), 100 * COIN);
    let his: u64 = (10..210).map(|i| w.paid(who(i))).sum();
    let p = rules::Params::V1;
    let open = rules::bond_amount(&p) - rules::penalty(&p);
    assert!(his <= open - 100 * COIN);
    assert!(his < rules::bond_amount(&p));
    thief.journal = Default::default();
}

/// S4: the arming proof has the pool prover's size: 8,192 rows at rate
/// 1/16, which is about 600 MB (measured by `arm_probe`).
#[test]
fn s4_arming_fits_the_memory_of_a_pool_payment() {
    let s = Shape::V1;
    assert_eq!(s.pairs, PAIRS);
    assert_eq!(s.depth, rules::BOND_DEPTH);
    let main_table = (2 * s.rows() * (1 << s.log_blowup) * bhram_selfname::circuit::col::WIDTH * 4) as u64;
    assert!(main_table <= 400 << 20, "{} MB", main_table >> 20);
}

/// S5: other people's comings and goings do not spoil a proof being made,
/// and a bond that leaves stays locked while a root with it can arm.
#[test]
fn s5_roots_expire_by_time_and_unbonding_waits_for_them() {
    let mut w = World::new(6);
    let mut honest = w.bonded();
    let mut leaver = w.bonded();
    let thief = {
        let mut t = w.bonded();
        let n = w.arm(&mut t, COIN, 0);
        (t, n)
    };
    let root = w.state.root();
    // Someone unbonds, someone is cut, while `honest` makes its proof.
    let left = hash::bond_id(&leaver.s);
    let owner = w.state.bonds[&left].owner;
    w.host.signer = Some(owner);
    let t0 = w.now;
    w.state.unbond(&mut w.host, &left, w.now).unwrap();
    for to in [1, 2] {
        let req = w.request(who(to));
        let tap = copy_of(&thief.0).pay(&thief.1.id(), &req).unwrap();
        w.claim(who(to), &thief.1.id(), &req, &tap).unwrap();
    }
    assert_ne!(root, w.state.root());
    w.pass(rules::ROOT_LIFE_MS / 2);
    w.arm_under(&mut honest, COIN, 0, root).unwrap();
    // The leaver can still arm too, up to the last moment of that root,
    // so his bond must outlast that note.
    w.now = t0 + rules::ROOT_LIFE_MS;
    w.tick();
    let slot = 1;
    let note = w.arm_under(&mut leaver, COIN, slot, root).unwrap();
    // The cut one cannot, though the root still contains him.
    let mut t = thief.0;
    assert_eq!(w.arm_under(&mut t, COIN, 1, root).unwrap_err(), Error::Flagged);
    w.now += 1;
    w.tick();
    assert!(w.arm_under(&mut honest, COIN, 1, root).is_err(), "expired");
    // Last moment of the note's claim time: the bond is still here to cut.
    w.now = rules::deadline(&rules::Params::V1, t0 + rules::ROOT_LIFE_MS);
    w.host.signer = Some(owner);
    assert!(w.state.withdraw(&mut w.host, &left, w.now).is_err());
    for to in [3, 4] {
        let req = w.request(who(to));
        let tap = copy_of(&leaver).pay(&note.id(), &req).unwrap();
        w.claim(who(to), &note.id(), &req, &tap).unwrap();
    }
    assert!(w.state.bonds[&left].flag.is_some());
}

/// S5: the money waits for the roots to expire and then for the last note
/// armed under them. With today's numbers the settlement time alone would
/// cover it; this holds the rule if they change.
#[test]
fn s5_a_leaving_bond_waits_for_roots_and_notes() {
    let mut w = World::new(14);
    let a = w.bonded();
    let id = hash::bond_id(&a.s);
    let owner = w.state.bonds[&id].owner;
    w.host.signer = Some(owner);
    let t0 = w.now;
    w.state.unbond(&mut w.host, &id, t0).unwrap();
    let last = t0 + rules::ROOT_LIFE_MS + rules::drain_ms(&rules::Params::V1);
    assert!(w.state.withdraw(&mut w.host, &id, last).is_err());
    w.state.withdraw(&mut w.host, &id, last + 1).unwrap();
}

/// S6: only an owner with a hardware-bound device gets a bond.
#[test]
fn s6_no_bond_without_hardware() {
    let mut w = World::new(7);
    let owner = who(9);
    w.host.signer = Some(owner);
    w.host.no_hardware.insert(owner);
    let r = w.state.deposit(&mut w.host, [1; 32], owner, w.now);
    assert!(r.is_err());
}

/// S6: an older copy of the disk (snapshot, system restore, folder sync)
/// never opens a note again, so it cannot frame its owner.
#[test]
fn s6_a_rolled_back_disk_opens_nothing() {
    let mut w = World::new(8);
    let mut payer = w.bonded();
    let (a, b) = (w.arm(&mut payer, COIN, 0), w.arm(&mut payer, COIN, 1));
    let snapshot = (payer.journal.clone(), payer.vault.clone());
    let r1 = w.request(who(1));
    let t1 = payer.pay(&a.id(), &r1).unwrap();
    w.claim(who(1), &a.id(), &r1, &t1).unwrap();
    // Same machine, same hardware, yesterday's disk.
    (payer.journal, payer.vault) = snapshot;
    let r2 = w.request(who(2));
    assert_eq!(payer.pay(&a.id(), &r2), Err(Error::RolledBack));
    assert_eq!(payer.pay(&b.id(), &r2), Err(Error::RolledBack));
    // It gives the old notes up and works again with new ones.
    payer.abandon_armed().unwrap();
    w.pass(6 * HOUR);
    let c = w.arm(&mut payer, COIN, 0);
    let r3 = w.request(who(3));
    payer.pay(&c.id(), &r3).unwrap();
    assert!(!w.state.events.iter().any(|e| matches!(e, Event::Slashed { .. })));
}

/// S7: due work is bounded per block, and a removed bond's place is used
/// again.
#[test]
fn s7_bounded_work_and_reused_places() {
    let mut w = World::new(9);
    let mut ids = vec![];
    for i in 0..100u8 {
        let owner = who(i);
        w.host.signer = Some(owner);
        let id = hash::bond_id(&w.rng.digest());
        w.state.deposit(&mut w.host, id, owner, w.now).unwrap();
        ids.push((id, owner));
    }
    w.now += 7 * 24 * HOUR;
    let placed = |w: &World| ids.iter().filter(|(i, _)| w.state.place(i).is_some()).count();
    for blocks in 1..=4 {
        w.now += 1000;
        w.tick();
        assert_eq!(placed(&w), (32 * blocks).min(100));
    }
    let (gone, owner) = ids[7];
    let place = w.state.place(&gone).unwrap().0;
    w.host.signer = Some(owner);
    w.state.unbond(&mut w.host, &gone, w.now).unwrap();
    let new = w.bonded();
    assert_eq!(w.state.place(&hash::bond_id(&new.s)).unwrap().0, place);
}

/// Found while fixing S5: a bond taken out and put back under the same id
/// must wait its seven days again.
#[test]
fn a_returning_bond_waits_seven_days_again() {
    let mut w = World::new(10);
    let owner = who(1);
    let id = hash::bond_id(&[7; 32]);
    w.host.signer = Some(owner);
    w.state.deposit(&mut w.host, id, owner, w.now).unwrap();
    let first = w.now;
    w.state.unbond(&mut w.host, &id, w.now).unwrap();
    w.pass(40 * HOUR);
    w.state.withdraw(&mut w.host, &id, w.now).unwrap();
    w.state.deposit(&mut w.host, id, owner, w.now).unwrap();
    w.pass(first + 7 * 24 * HOUR + HOUR - w.now);
    assert!(w.state.place(&id).is_none());
    w.pass(40 * HOUR);
    assert!(w.state.place(&id).is_some());
}

/// Sizes that travel at the tap.
#[test]
fn sizes() {
    let mut w = World::new(11);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, COIN, 0);
    let req = w.request(who(1));
    let tap = payer.pay(&note.id(), &req).unwrap();
    let (n, r, o, t) = (note.to_bytes().len(), req.to_bytes().len(), tap.opening.to_bytes().len(), tap.to_bytes().len());
    println!("note record {n}, request {r}, opening {o}, whole tap {t} bytes");
    assert_eq!(o, 64 * PAIRS);
    // Wallet keys are ML-DSA-87 now, 2 KB more than when this was 8 KB.
    assert!(t < 13 * 1024);
}

/// Found by the S5 test: the root a block starts with is used by its own
/// transactions, so a removal in that block must not erase it.
#[test]
fn a_root_survives_a_removal_in_its_own_block() {
    let mut w = World::new(12);
    let mut a = w.bonded();
    let b = w.bonded();
    let root = w.state.root();
    let gone = hash::bond_id(&b.s);
    w.host.signer = Some(w.state.bonds[&gone].owner);
    w.state.unbond(&mut w.host, &gone, w.now).unwrap();
    w.arm_under(&mut a, COIN, 0, root).unwrap();
}

/// S8, found while finishing S4: with few pairs a cheat who paid a shop
/// looks for a friend's request with the same challenge. One opening then
/// serves both, the friend claims first, the shop is refused and nobody
/// is named. This counts what the search costs. It fails for 35 pairs.
#[test]
fn s8_no_second_request_with_the_same_challenge() {
    let mut w = World::new(13);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, COIN, 0);
    let shop = w.request(who(1));
    let c = challenge(&note, &shop);
    // The search itself, on the low 16 bits only: it works.
    let mut friend = w.request(who(66));
    let mut tries = 0u32;
    while (challenge(&note, &friend) ^ c) & 0xffff != 0 {
        tries += 1;
        assert!(tries < 2_000_000);
        friend.nonce[..4].copy_from_slice(&tries.to_le_bytes());
    }
    println!("16 bits after {tries} tries");
    // The whole challenge, by a hundred graphics cards that make 10^10
    // SHA3 a second each, for all the time a note can be claimed. What
    // they could win is one note of 100.
    let seconds = rules::deadline(&rules::Params::V1, 0) / 1000;
    let tries = 100u128 * 10_000_000_000 * u128::from(seconds);
    assert!(tries * 1000 < 1 << PAIRS, "chance over 1 in 1000");
}
