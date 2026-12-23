//! What an honest phone does and refuses, and what can never be used
//! against its owner.
use bhram_core::{Decode, Encode, Hash32};
use bhram_offline::nearby::{answer, judge, own_hello, own_reply, Ask, Nearby};
use bhram_offline::number::{check_rung, digits, Ladder, LADDER_SLOTS};
use bhram_offline::params::*;
use bhram_offline::testbed::*;
use bhram_offline::*;

const DAY: u64 = 24 * HOUR;
const P: Params = FOUR_HOPS;

struct Scene {
    w: World,
    a: Phone,
    b: Phone,
    note: Lot,
    relay: Lot,
    now: u64,
}
/// A holds a note of 100 (secret 1), B a relay bond (secret 2).
fn scene() -> Scene {
    let mut w = World::new(P);
    let (a, b) = (Phone::new(1, true), Phone::new(2, true));
    w.join(&a, bhr(600));
    w.join(&b, bhr(300));
    w.fund(&a.owner, bhr(200));
    w.wait(7 * DAY);
    let note = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let relay = w.issue(&b, LotKind::Relay, bhr(100), 2).unwrap();
    let now = w.host.time_ms;
    Scene {
        w,
        a,
        b,
        note,
        relay,
        now,
    }
}
fn proven(l: &Lot) -> ProvenLot {
    ProvenLot {
        lot: l.clone(),
        proof: vec![],
    }
}
fn held(note: &Lot, hops: &[SignedHop], relays: &[&Lot]) -> HeldNote {
    HeldNote {
        note: proven(note),
        hops: hops.to_vec(),
        relays: relays.iter().map(|l| proven(l)).collect(),
    }
}
fn clock(now_ms: u64) -> ReceiverClock {
    ReceiverClock {
        now_ms,
        last_sync_ms: now_ms - HOUR,
    }
}
fn accept(j: &mut Journal, h: &HeldNote, inv: &Invitation, now: u64) -> Result<Accepted> {
    j.accept(
        &P,
        &GENESIS,
        &clock(now),
        h,
        inv,
        &TrustAll,
        &FlagStore::default(),
        &mut Disk::default(),
    )
}
#[allow(clippy::too_many_arguments)]
fn pay(
    j: &mut Journal,
    p: &Phone,
    at: &Chain,
    note: &Lot,
    lot: &Lot,
    n: u64,
    to: &Invitation,
    now: u64,
    d: &mut Disk,
) -> Result<SignedHop> {
    j.pay(
        &GENESIS,
        at,
        &note.id,
        lot,
        &ladder_of(n),
        to,
        now,
        &p.key,
        p.signer(),
        d,
    )
}

#[test]
fn a_phone_never_signs_the_same_note_to_two_people() {
    let s = scene();
    let c = Phone::new(3, false);
    let start = chain_of(&s.note, &[], &[]);
    let (mut j, mut disk) = (Journal::new(s.a.id()), Disk::default());
    let to_b = invitation(&s.b, 1, s.now);
    let h1 = pay(
        &mut j, &s.a, &start, &s.note, &s.note, 1, &to_b, s.now, &mut disk,
    )
    .unwrap();
    // The connection broke. B asks again, with a new nonce and later.
    let again = invitation(&s.b, 2, s.now + 90_000);
    let h2 = pay(
        &mut j,
        &s.a,
        &start,
        &s.note,
        &s.note,
        1,
        &again,
        s.now + 90_000,
        &mut disk,
    )
    .unwrap();
    assert_ne!(h1.hop, h2.hop);
    // Two signatures, and still nothing anyone could use against A.
    assert!(CopyProof::new(h1.clone(), h2.clone()).is_err());
    assert_eq!(
        find_copy(std::slice::from_ref(&h1), std::slice::from_ref(&h2)),
        None
    );
    // B gave up. A may not try C, nor claim on chain.
    let to_c = invitation(&c, 3, s.now);
    assert!(pay(&mut j, &s.a, &start, &s.note, &s.note, 1, &to_c, s.now, &mut disk).is_err());
    assert!(j
        .redeem(
            &GENESIS,
            &start,
            &s.note.id,
            s.a.owner,
            &s.a.key,
            s.a.signer(),
            &mut disk
        )
        .is_err());
    // Also not after a restart from disk.
    let mut j = Journal::from_bytes(&disk.bytes).unwrap();
    assert!(pay(&mut j, &s.a, &start, &s.note, &s.note, 1, &to_c, s.now, &mut disk).is_err());
    // B gets both; it is one payment.
    let mut jb = Journal::new(s.b.id());
    let first = accept(&mut jb, &held(&s.note, &[h1], &[]), &to_b, s.now).unwrap();
    assert!(matches!(first, Accepted::New(_)));
    let second = accept(&mut jb, &held(&s.note, &[h2], &[]), &again, s.now + 90_000).unwrap();
    assert!(matches!(second, Accepted::Again(_)));
}

#[test]
fn no_signature_leaves_before_it_is_stored() {
    let s = scene();
    let c = Phone::new(3, false);
    let start = chain_of(&s.note, &[], &[]);
    let (mut j, mut disk) = (
        Journal::new(s.a.id()),
        Disk {
            broken: true,
            ..Disk::default()
        },
    );
    let to_b = invitation(&s.b, 1, s.now);
    assert!(pay(&mut j, &s.a, &start, &s.note, &s.note, 1, &to_b, s.now, &mut disk).is_err());
    disk.broken = false;
    // Nothing got out, so A is free to pay somebody else.
    pay(
        &mut j,
        &s.a,
        &start,
        &s.note,
        &s.note,
        1,
        &invitation(&c, 2, s.now),
        s.now,
        &mut disk,
    )
    .unwrap();
}

/// A gang tries to make honest B sign twice: it gives B the same note a
/// second time after B has passed it on.
#[test]
fn an_honest_relay_cannot_be_framed_by_replay() {
    let s = scene();
    let (c, d) = (Phone::new(3, false), Phone::new(4, false));
    let start = chain_of(&s.note, &[], &[]);
    let i1 = invitation(&s.b, 1, s.now);
    let h1 = steal_from(&s, &start, &i1);
    let mut j = Journal::new(s.b.id());
    let mut disk = Disk::default();
    let at = match accept(
        &mut j,
        &held(&s.note, std::slice::from_ref(&h1), &[]),
        &i1,
        s.now,
    )
    .unwrap()
    {
        Accepted::New(c) => c,
        Accepted::Again(_) => panic!("new"),
    };
    let out = pay(
        &mut j,
        &s.b,
        &at,
        &s.note,
        &s.relay,
        2,
        &invitation(&c, 2, s.now),
        s.now,
        &mut disk,
    )
    .unwrap();
    // The gang signs the same note to B again, with a fresh invitation.
    let i2 = invitation(&s.b, 3, s.now);
    let h2 = steal_from(&s, &start, &i2);
    let again = held(&s.note, std::slice::from_ref(&h2), &[]);
    assert!(accept(&mut j, &again, &i2, s.now).is_err());
    let offered = held(&s.note, &[], &[]);
    let r = j.check_offer(
        &P,
        &GENESIS,
        &clock(s.now),
        &offered,
        &s.a.id(),
        &TrustAll,
        &FlagStore::default(),
    );
    assert!(r.is_err(), "refused before the giver even signs");
    // And if the app were tricked to pay anyway, the journal refuses.
    let at2 = chain_of(&s.note, &[h2], &[]);
    assert!(pay(
        &mut j,
        &s.b,
        &at2,
        &s.note,
        &s.relay,
        2,
        &invitation(&d, 4, s.now),
        s.now,
        &mut disk
    )
    .is_err());
    // But the note may honestly come back: C gives it to B.
    let hops = vec![h1, out];
    let c_lot = Lot {
        device: c.id(),
        id: Hash32([9; 32]),
        ladder: ladder_of(5).top(),
        chip: None,
        tier: Tier::Plain,
        ..s.relay.clone()
    };
    let at3 = chain_of(&s.note, &hops, &[&s.relay]);
    let i3 = invitation(&s.b, 5, s.now);
    let back = raw(&c, &at3, &s.note, &c_lot, 5, &i3, s.now);
    let full = held(&s.note, &[hops, vec![back]].concat(), &[&s.relay, &c_lot]);
    // C has no chip, so this 100 note is over C's limit.
    assert!(accept(&mut j, &full, &i3, s.now).is_err());
    // With a chip it works, and B may pass it on once more.
    let c = Phone::new(3, true);
    let c_lot = Lot {
        chip: c.chip.as_ref().map(|k| k.key()),
        tier: Tier::Chip,
        ..c_lot
    };
    let back = raw(&c, &at3, &s.note, &c_lot, 5, &i3, s.now);
    let full = held(
        &s.note,
        &[full.hops[..2].to_vec(), vec![back]].concat(),
        &[&s.relay, &c_lot],
    );
    let Accepted::New(at4) = accept(&mut j, &full, &i3, s.now).unwrap() else {
        panic!()
    };
    let lot2 = Lot {
        id: Hash32([8; 32]),
        ladder: ladder_of(6).top(),
        ..s.relay.clone()
    };
    let next = pay(
        &mut j,
        &s.b,
        &at4,
        &s.note,
        &lot2,
        6,
        &invitation(&d, 6, s.now),
        s.now,
        &mut disk,
    )
    .unwrap();
    // Twice by B, to two receivers, and still no copy: other places.
    assert!(CopyProof::new(next, full.hops[1].clone()).is_err());
}
fn steal_from(s: &Scene, at: &Chain, inv: &Invitation) -> SignedHop {
    raw(&s.a, at, &s.note, &s.note, 1, inv, s.now)
}
fn raw(
    p: &Phone,
    at: &Chain,
    note: &Lot,
    lot: &Lot,
    secret: u64,
    inv: &Invitation,
    now: u64,
) -> SignedHop {
    let slot = number::slot_at(lot.issued_ms, now).unwrap();
    let hop = Hop {
        note: note.id,
        index: at.next,
        prev: at.tip,
        to: Target::Pay {
            receiver: inv.receiver,
            nonce: inv.nonce,
            from_ms: inv.from_ms,
            until_ms: inv.until_ms,
            session: inv.session,
            lot: lot.id,
            slot,
            rung: ladder_of(secret).rung(slot).unwrap(),
            instead: None,
        },
    };
    SignedHop::sign_unchecked(&GENESIS, hop, &p.key, p.signer()).unwrap()
}

/// Two synced phones of one honest owner have two keys, so neither can
/// sign for the other's note and no proof can arise.
#[test]
fn two_honest_phones_of_one_owner_cannot_collide() {
    let s = scene();
    let second = Phone {
        owner: s.a.owner,
        ..Phone::new(50, false)
    };
    let start = chain_of(&s.note, &[], &[]);
    let mut j = Journal::new(second.id());
    let r = pay(
        &mut j,
        &second,
        &start,
        &s.note,
        &s.note,
        1,
        &invitation(&s.b, 1, s.now),
        s.now,
        &mut Disk::default(),
    );
    assert!(r.is_err());
    // Even signed by force it is worth nothing and proves nothing.
    let x = raw(
        &second,
        &start,
        &s.note,
        &s.note,
        1,
        &invitation(&s.b, 1, s.now),
        s.now,
    );
    let y = steal_from(&s, &start, &invitation(&Phone::new(3, false), 1, s.now));
    assert!(verify_chain(&P, &GENESIS, &s.note, std::slice::from_ref(&x), |_| None).is_err());
    assert!(CopyProof::new(x, y).is_err());
    // Their diaries do not warn either.
    assert!(Journal::new(s.a.id()).compare(&j.diary()).is_empty());
}

#[test]
fn receiver_rules_time_and_freshness() {
    let s = scene();
    let start = chain_of(&s.note, &[], &[]);
    let ok = |now: u64, last_sync_ms: u64| {
        Journal::new(s.b.id()).check_offer(
            &P,
            &GENESIS,
            &ReceiverClock {
                now_ms: now,
                last_sync_ms,
            },
            &held(&s.note, &[], &[]),
            &s.a.id(),
            &TrustAll,
            &FlagStore::default(),
        )
    };
    let t = s.note.issued_ms;
    ok(t, t - 24 * HOUR).unwrap();
    assert!(ok(t, t - 24 * HOUR - 1).is_err(), "stale");
    assert!(ok(t, t + 1).is_err(), "clock behind the last sync");
    ok(t + HOUR, t).unwrap();
    assert!(
        ok(t + HOUR + 60_000, t).is_err(),
        "100 is only good for an hour"
    );
    // Clock error up to two minutes is fine, more is refused, and none
    // of it ever makes a proof.
    for (skew, good) in [
        (0i64, true),
        (120_000, true),
        (-120_000, true),
        (181_000, false),
        (-181_000, false),
    ] {
        let theirs = (s.now as i64 + skew) as u64;
        let inv = invitation(&s.b, 1, theirs);
        let h = steal_from(&s, &start, &inv);
        let r = accept(
            &mut Journal::new(s.b.id()),
            &held(&s.note, &[h], &[]),
            &inv,
            theirs,
        );
        assert_eq!(r.is_ok(), good, "{skew}: {r:?}");
    }
    // Signed for another transfer or another person.
    let inv = invitation(&s.b, 1, s.now);
    let h = held(&s.note, &[steal_from(&s, &start, &inv)], &[]);
    assert!(accept(
        &mut Journal::new(s.b.id()),
        &h,
        &invitation(&s.b, 2, s.now),
        s.now
    )
    .is_err());
    assert!(accept(
        &mut Journal::new(Phone::new(9, false).id()),
        &h,
        &inv,
        s.now
    )
    .is_err());
}

#[test]
fn moving_number() {
    let l = Ladder::new([3; 32]);
    let top = l.top();
    for slot in [0, 1, 77, LADDER_SLOTS - 1] {
        check_rung(&top, slot, &l.rung(slot).unwrap()).unwrap();
    }
    // A number from before does not work later, nor for another lot.
    assert!(check_rung(&top, 78, &l.rung(77).unwrap()).is_err());
    assert!(check_rung(&Ladder::new([4; 32]).top(), 77, &l.rung(77).unwrap()).is_err());
    assert!(l.rung(LADDER_SLOTS).is_err());
    assert!(check_rung(&top, u16::MAX, &[0; 32]).is_err());
    let d = |b: u8, n: u8, s| digits(&Hash32([b; 32]), &Hash32([n; 32]), s, &l.rung(s).unwrap());
    assert_ne!(d(1, 1, 5), d(1, 1, 6));
    assert_ne!(d(1, 1, 5), d(2, 1, 5));
    assert_ne!(d(1, 1, 5), d(1, 2, 5));
}

#[test]
fn flags_travel_are_checked_and_stay_small() {
    let s = scene();
    let c = Phone::new(3, false);
    let start = chain_of(&s.note, &[], &[]);
    let x = steal_from(&s, &start, &invitation(&s.b, 1, s.now));
    let y = steal_from(&s, &start, &invitation(&c, 2, s.now));
    let flag = Flag {
        proof: find_copy(std::slice::from_ref(&x), std::slice::from_ref(&y)).unwrap(),
        lot: proven(&s.note),
    };
    let flag = Flag::from_bytes(&flag.to_bytes()).unwrap();
    let mut one = FlagStore::default();
    assert!(one.learn(&GENESIS, &TrustAll, flag.clone()).unwrap());
    assert!(
        !one.learn(&GENESIS, &TrustAll, flag.clone()).unwrap(),
        "known"
    );
    // Phone to phone.
    let mut two = FlagStore::default();
    for f in one.missing_from(&two.offer()) {
        two.learn(&GENESIS, &TrustAll, f.clone()).unwrap();
    }
    assert!(two.is_flagged(&s.a.owner) && two.is_flagged(&s.a.id()));
    assert!(one.missing_from(&two.offer()).is_empty());
    // The next receiver refuses this wallet's other notes too.
    let r = Journal::new(c.id()).check_offer(
        &P,
        &GENESIS,
        &clock(s.now),
        &held(&s.note, &[], &[]),
        &s.a.id(),
        &TrustAll,
        &two,
    );
    assert!(r.is_err());
    // A flag that names an innocent wallet, a wrong bond, or an unproven
    // bond is refused.
    struct Nobody;
    impl Anchor for Nobody {
        fn check(&self, _: &ProvenLot) -> Result<()> {
            Err(Error::Rule("unknown"))
        }
    }
    let mut three = FlagStore::default();
    assert!(three.learn(&GENESIS, &Nobody, flag.clone()).is_err());
    let mut f = flag.clone();
    f.lot = proven(&s.relay);
    assert!(three.learn(&GENESIS, &TrustAll, f).is_err());
    assert_eq!(three.full_len(), 0);
    // A restart: everything is still there, and still goes on to others.
    let kept = two.to_bytes();
    let mut two = FlagStore::from_bytes(&kept).unwrap();
    assert_eq!(two.to_bytes(), kept);
    assert_eq!(two.offer(), one.offer());
    assert!(two.is_flagged(&s.a.owner) && two.is_flagged(&s.a.id()));
    assert_eq!(two.missing_from(&[]).len(), 1);
    assert!(FlagStore::from_bytes(&kept[..kept.len() - 1]).is_err());
    // Once the chain knows, the full proof is dropped, the name stays.
    two.sync([s.a.owner]).unwrap();
    assert_eq!(two.full_len(), 0);
    assert!(two.is_flagged(&s.a.owner));
}

#[test]
fn flag_store_is_bounded() {
    let mut store = FlagStore::default();
    let (b, c) = (Phone::new(2, false), Phone::new(3, false));
    for i in 0..(proof::MAX_FULL_FLAGS as u64 + 20) {
        let p = Phone::new(1000 + i, false);
        let lot = Lot {
            id: Hash32([1; 32]),
            kind: LotKind::Note,
            tier: Tier::Plain,
            owner: p.owner,
            device: p.id(),
            chip: None,
            value: bhr(1),
            bond: bhr(5),
            issued_ms: START,
            beacon: Hash32::ZERO,
            ladder: ladder_of(1).top(),
        };
        let start = chain_of(&lot, &[], &[]);
        let x = raw(&p, &start, &lot, &lot, 1, &invitation(&b, 1, START), START);
        let y = raw(&p, &start, &lot, &lot, 1, &invitation(&c, 1, START), START);
        let flag = Flag {
            proof: CopyProof::new(x, y).unwrap(),
            lot: proven(&lot),
        };
        assert!(store.learn(&GENESIS, &TrustAll, flag).unwrap());
    }
    assert_eq!(store.full_len(), proof::MAX_FULL_FLAGS);
    assert!(
        store.is_flagged(&Phone::new(1000, false).owner),
        "the name outlives the proof"
    );
    assert!(store.missing_from(&[]).len() <= proof::MAX_PER_MEETING);
    let again = FlagStore::from_bytes(&store.to_bytes()).unwrap();
    assert_eq!(again.offer(), store.offer());
}

#[test]
fn a_second_phone_nearby_is_noticed_and_cannot_be_faked() {
    let s = scene();
    let ask = Ask::new(&s.note.id, [5; 32]);
    let giver = s.a.key.public();
    let mine = answer(&s.note.id, &ask, [1; 16], &s.a.key).unwrap();
    let pocket = answer(&s.note.id, &ask, [2; 16], &s.a.key).unwrap();
    let joker = answer(&s.note.id, &ask, [3; 16], &s.b.key).unwrap();
    let old = answer(
        &s.note.id,
        &Ask::new(&s.note.id, [6; 32]),
        [4; 16],
        &s.a.key,
    )
    .unwrap();
    let see = |a: &[_]| judge(&s.note.id, &ask, giver, &[1; 16], a);
    assert_eq!(see(&[]), Nearby::NothingSeen);
    assert_eq!(see(&[mine.clone(), joker, old]), Nearby::NothingSeen);
    assert_eq!(see(&[mine, pocket]), Nearby::SecondPhone);
    // Two questions about one note have nothing in common for a listener.
    let (q1, q2) = (ask.to_bytes(), Ask::new(&s.note.id, [6; 32]).to_bytes());
    assert_ne!(q1[..32], q2[..32]);
    assert_ne!(q1[32..], q2[32..]);
    assert!(!ask.is_about(&s.relay.id));
    assert!(answer(&s.relay.id, &ask, [1; 16], &s.a.key).is_err());
    // Own phones: hello and answer change with every nonce.
    assert_ne!(own_hello(&[1; 32], &[2; 32]), own_hello(&[1; 32], &[3; 32]));
    assert_ne!(
        own_reply(&[1; 32], &[2; 32], &[3; 32]),
        own_reply(&[1; 32], &[3; 32], &[2; 32])
    );
}

#[test]
fn the_thiefs_own_phone_notices() {
    let s = scene();
    let c = Phone::new(3, false);
    let start = chain_of(&s.note, &[], &[]);
    let mut disk = Disk::default();
    // The phone was cloned, key and all, before the first payment.
    let (mut one, mut two) = (Journal::new(s.a.id()), Journal::new(s.a.id()));
    pay(
        &mut one,
        &s.a,
        &start,
        &s.note,
        &s.note,
        1,
        &invitation(&s.b, 1, s.now),
        s.now,
        &mut disk,
    )
    .unwrap();
    pay(
        &mut two,
        &s.a,
        &start,
        &s.note,
        &s.note,
        1,
        &invitation(&c, 2, s.now),
        s.now,
        &mut disk,
    )
    .unwrap();
    let diary = Diary::from_bytes(&two.diary().to_bytes()).unwrap();
    assert_eq!(
        one.compare(&diary),
        vec![OwnWarning::SignedTwice(s.note.id)]
    );
    // Same for a note both clones received and hold.
    let i = invitation(&s.b, 1, s.now);
    let h = held(&s.note, &[steal_from(&s, &start, &i)], &[]);
    let (mut one, mut two) = (Journal::new(s.b.id()), Journal::new(s.b.id()));
    accept(&mut one, &h, &i, s.now).unwrap();
    accept(&mut two, &h, &i, s.now).unwrap();
    assert_eq!(
        one.compare(&two.diary()),
        vec![OwnWarning::HeldTwice(s.note.id)]
    );
    let at = chain_of(&s.note, &h.hops, &[]);
    pay(
        &mut two,
        &s.b,
        &at,
        &s.note,
        &s.relay,
        2,
        &invitation(&c, 2, s.now),
        s.now,
        &mut disk,
    )
    .unwrap();
    assert_eq!(
        one.compare(&two.diary()),
        vec![OwnWarning::SpentElsewhere(s.note.id)]
    );
}

#[test]
fn chains_are_bounded_and_every_link_is_checked() {
    let mut s = scene();
    s.w.host.time_ms = s.now;
    // Five phones in a row, each with a relay bond; the fifth hop is one
    // too many.
    let phones: Vec<Phone> = (10..16).map(|n| Phone::new(n, true)).collect();
    let lots: Vec<Lot> = phones
        .iter()
        .enumerate()
        .map(|(i, p)| Lot {
            id: Hash32([i as u8 + 20; 32]),
            device: p.id(),
            owner: p.owner,
            chip: p.chip.as_ref().map(|c| c.key()),
            ladder: ladder_of(i as u64 + 20).top(),
            ..s.relay.clone()
        })
        .collect();
    let find = |id: &Hash32| lots.iter().find(|l| l.id == *id);
    let mut hops = Vec::new();
    let mut at = chain_of(&s.note, &[], &[]);
    for i in 0..=MAX_HOPS {
        let inv = invitation(&phones[i], i as u64, s.now);
        let h = if i == 0 {
            raw(&s.a, &at, &s.note, &s.note, 1, &inv, s.now)
        } else {
            raw(
                &phones[i - 1],
                &at,
                &s.note,
                &lots[i - 1],
                i as u64 + 19,
                &inv,
                s.now,
            )
        };
        hops.push(h);
        let r = verify_chain(&P, &GENESIS, &s.note, &hops, find);
        if i < MAX_HOPS {
            at = r.unwrap();
        } else {
            assert!(r.is_err());
        }
    }
    hops.pop();
    let whole = held(&s.note, &hops, &lots[..3].iter().collect::<Vec<_>>());
    assert_eq!(verify_held(&P, &GENESIS, &whole, &TrustAll).unwrap(), at);
    println!(
        "a note after {MAX_HOPS} hops is {} bytes without lot proofs",
        whole.to_bytes().len()
    );
    // Take out, swap, or change anything: refused.
    let bad = |h: Vec<SignedHop>| assert!(verify_chain(&P, &GENESIS, &s.note, &h, find).is_err());
    bad(hops[1..].to_vec());
    bad([hops[0].clone(), hops[2].clone()].to_vec());
    bad([hops[1].clone(), hops[0].clone()].to_vec());
    let mut h = hops.clone();
    h[1].hop.index = 2;
    bad(h);
    let mut h = hops.clone();
    if let Target::Pay { receiver, .. } = &mut h[3].hop.to {
        *receiver = s.a.id();
    }
    bad(h);
    let mut h = hops.clone();
    h[2].chip = None;
    bad(h);
    let mut h = hops.clone();
    h[2].sig = h[1].sig.clone();
    bad(h);
    // Same bytes on another chain: nothing.
    let other = bhram_core::GenesisHash([8; 32]);
    assert!(verify_chain(&P, &other, &s.note, &hops, find).is_err());
}

#[test]
fn the_limit_halves_and_ends_at_zero() {
    let p = Params::V1;
    let full = bhr(100).micro();
    let at = |m: u64| p.age_limit(Tier::Chip, m * 60_000);
    assert_eq!((at(0), at(60)), (full, full));
    for n in 1..10 {
        assert_eq!(at(60 + 30 * n), full >> n, "{n} half-lives");
    }
    assert!(p.age_limit(Tier::Chip, 6 * HOUR - 1) > 0);
    assert_eq!(at(360), 0);
    assert_eq!(p.age_limit(Tier::Chip, u64::MAX), 0);
    // Without a chip: 25 for half an hour, then nothing.
    let plain = |ms: u64| p.age_limit(Tier::Plain, ms);
    assert_eq!(
        (plain(0), plain(1_799_999)),
        (bhr(25).micro(), bhr(25).micro())
    );
    assert_eq!((plain(1_800_000), plain(HOUR)), (0, 0));
    // Never rises, and is the real curve to within one part in 10,000.
    let mut last = full;
    for ms in (HOUR..6 * HOUR).step_by(1_009) {
        let got = p.age_limit(Tier::Chip, ms);
        assert!(got <= last);
        last = got;
        let real = full as f64 * 0.5f64.powf((ms - HOUR) as f64 / 1_800_000.0);
        assert!((got as f64 - real).abs() <= real / 10_000.0 + 1.0, "{ms}");
    }
}

/// The owner's rule: one hop, then somebody goes online.
#[test]
fn one_hop_is_all() {
    let mut w = World::new(Params::V1);
    let (a, b, c) = (
        Phone::new(1, true),
        Phone::new(2, true),
        Phone::new(3, false),
    );
    for p in [&a, &b] {
        w.join(p, bhr(300));
    }
    w.fund(&a.owner, bhr(100));
    w.wait(7 * DAY);
    assert!(w.issue(&b, LotKind::Relay, bhr(100), 2).is_err());
    let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let start = chain_of(&n, &[], &[]);
    let h1 = raw(&a, &start, &n, &n, 1, &invitation(&b, 1, now), now);
    let at = chain_of(&n, std::slice::from_ref(&h1), &[]);
    // B passes it on with a relay lot he made up.
    let lot = Lot {
        id: Hash32([5; 32]),
        kind: LotKind::Relay,
        device: b.id(),
        owner: b.owner,
        chip: b.chip.as_ref().map(|k| k.key()),
        ..n.clone()
    };
    let h2 = raw(&b, &at, &n, &lot, 1, &invitation(&c, 2, now), now);
    let two = [h1.clone(), h2];
    assert!(verify_chain(&FOUR_HOPS, &GENESIS, &n, &two, |_| Some(&lot)).is_ok());
    assert!(verify_chain(&Params::V1, &GENESIS, &n, &two, |_| Some(&lot)).is_err());
    // C's phone says no before B signs.
    let r = Journal::new(c.id()).check_offer(
        &Params::V1,
        &GENESIS,
        &clock(now),
        &held(&n, std::slice::from_ref(&h1), &[]),
        &b.id(),
        &TrustAll,
        &FlagStore::default(),
    );
    assert!(r.is_err());
    // On chain the one-hop note is claimed as always.
    w.redeem(&n.id, &[h1], Some(claim_sign(&b, &at, &n.id)))
        .unwrap();
    w.wait(7 * HOUR);
    assert_eq!(w.balance(&b.owner), bhr(100).micro());
}

/// Phones sign with the stronger wallet keys, never with validator keys.
#[test]
fn a_validator_key_cannot_pay() {
    use bhram_core::keys::{KeyPair, KeyRole};
    let s = scene();
    let v = Phone {
        owner: s.a.owner,
        key: KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap(),
        chip: None,
    };
    let lot = Lot {
        device: v.id(),
        chip: None,
        tier: Tier::Plain,
        value: bhr(25),
        ..s.note.clone()
    };
    let hop = raw(
        &v,
        &chain_of(&lot, &[], &[]),
        &lot,
        &lot,
        1,
        &invitation(&s.b, 1, s.now),
        s.now,
    );
    println!(
        "one signed hop is {} bytes with a validator key",
        hop.to_bytes().len()
    );
    assert!(verify_chain(&P, &GENESIS, &lot, &[hop], |_| None).is_err());
    let good = steal_from(
        &s,
        &chain_of(&s.note, &[], &[]),
        &invitation(&s.b, 1, s.now),
    );
    println!(
        "one signed hop is {} bytes with a wallet key and a P-256 chip",
        good.to_bytes().len()
    );
}
