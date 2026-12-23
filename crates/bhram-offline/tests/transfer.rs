//! A whole payment over bad radios, and attacks on it.
use bhram_core::{Decode, Encode};
use bhram_offline::frames::{self, memory, Channel, Receiver, Sender};
use bhram_offline::session::{hello, invite, Hello, Invite, Message, Session, Waiting};
use bhram_offline::testbed::*;
use bhram_offline::*;
use zeroize::Zeroizing;

const P: Params = Params::V1;

fn open(a: &Phone, b: &Phone, now: u64, n: u8) -> (Session, Session) {
    let w: Waiting = invite(
        &GENESIS,
        &b.key,
        bhr(100),
        now,
        now + 60_000,
        &Zeroizing::new([n; 128]),
    )
    .unwrap();
    let inv = Invite::from_bytes(&w.invite().to_bytes()).unwrap();
    let (h, s) = hello(&GENESIS, &a.key, &inv, &Zeroizing::new([n + 1; 80])).unwrap();
    let r = w
        .finish(&GENESIS, &Hello::from_bytes(&h.to_bytes()).unwrap())
        .unwrap();
    (s, r)
}

/// Sends one bundle over all channels at once until it is there.
fn carry(
    key: &[u8; 32],
    stream: u64,
    bundle: &[u8],
    links: &mut [(memory::Lossy, memory::Lossy)],
) -> (Vec<u8>, usize) {
    let mut tx = Sender::new(key, stream, bundle).unwrap();
    let mut rx = Receiver::new(key, stream);
    let mut sent = 0;
    for _ in 0..100_000 {
        for (a, b) in links.iter_mut() {
            let p = tx.packet(a.mtu()).unwrap();
            sent += p.len();
            a.send(&p);
            while let Some(p) = b.receive() {
                if let Ok(Some(done)) = rx.packet(&p) {
                    return (done, sent);
                }
            }
        }
    }
    panic!("never arrived");
}
/// NFC, Bluetooth, Wi-Fi, UWB data, QR.
fn radios(seed: u64) -> Vec<(memory::Lossy, memory::Lossy)> {
    [255, 244, 1400, 240, 900]
        .into_iter()
        .zip([10u8, 80, 40, 200, 120])
        .enumerate()
        .map(|(i, (mtu, lose))| {
            let (mut a, b) = memory::pair(mtu, seed + i as u64 * 77);
            (a.lose, a.double, a.damage, a.delay) = (lose, 30, 20, 60);
            (a, b)
        })
        .collect()
}

#[test]
fn a_payment_over_five_bad_channels() {
    let mut w = World::new(P);
    let (a, b) = (Phone::new(1, true), Phone::new(2, false));
    w.join(&a, bhr(300));
    w.fund(&a.owner, bhr(100));
    w.wait(168 * HOUR);
    let note = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let clock = ReceiverClock {
        now_ms: now,
        last_sync_ms: now - HOUR,
    };
    let (mut sa, mut sb) = open(&a, &b, now, 1);
    assert_eq!(sa.words(), sb.words());
    assert_eq!(sa.uwb_key(), sb.uwb_key());
    let mut links = radios(5);
    let key = *sa.frame_key();
    assert_eq!(&key, sb.frame_key());
    let mut stream = 0;
    let mut send = |from: &mut Session, to: &mut Session, m: &Message| {
        let sealed = from.seal(m).unwrap();
        let (got, _) = carry(&key, stream, &sealed, &mut links);
        stream += 1;
        to.open(&got).unwrap()
    };
    // A pretends a proof as large as one from 100 validators.
    let mut held = HeldNote {
        note: ProvenLot {
            lot: note.clone(),
            proof: vec![7; 230_000],
        },
        hops: vec![],
        relays: vec![],
    };
    let offer = Message::Offer {
        held: Box::new(held.clone()),
        relay: None,
        warned: false,
    };
    let Message::Offer { held: seen, .. } = send(&mut sa, &mut sb, &offer) else {
        panic!()
    };
    let mut jb = Journal::new(b.id());
    let flags = FlagStore::default();
    let chain = jb
        .check_offer(
            &P,
            &GENESIS,
            &clock,
            &seen,
            &sb.giver.commit(),
            &TrustAll,
            &flags,
        )
        .unwrap();
    assert_eq!(seen.note.lot.value, sb.value());
    assert_eq!(send(&mut sb, &mut sa, &Message::Accept), Message::Accept);
    let mut ja = Journal::new(a.id());
    let hop = ja
        .pay(
            &GENESIS,
            &chain,
            &note.id,
            &note,
            &ladder_of(1),
            sa.invitation(),
            now,
            &a.key,
            a.signer(),
            &mut Disk::default(),
        )
        .unwrap();
    let Message::Deliver(got) = send(&mut sa, &mut sb, &Message::Deliver(Box::new(hop))) else {
        panic!()
    };
    held.hops.push(*got);
    let done = jb
        .accept(
            &P,
            &GENESIS,
            &clock,
            &held,
            sb.invitation(),
            &TrustAll,
            &flags,
            &mut Disk::default(),
        )
        .unwrap();
    let Accepted::New(at) = done else { panic!() };
    assert_eq!(
        send(&mut sb, &mut sa, &Message::Receipt(at.tip)),
        Message::Receipt(at.tip)
    );
    // B online: paid.
    let claim = jb
        .redeem(
            &GENESIS,
            &at,
            &note.id,
            b.owner,
            &b.key,
            None,
            &mut Disk::default(),
        )
        .unwrap();
    w.redeem(&note.id, &held.hops, Some(claim)).unwrap();
    w.wait(7 * HOUR);
    assert_eq!(w.balance(&b.owner), bhr(100).micro());
}

#[test]
fn a_session_belongs_to_its_two_phones() {
    let (a, b, m) = (
        Phone::new(1, false),
        Phone::new(2, false),
        Phone::new(3, false),
    );
    let now = START;
    let (mut sa, mut sb) = open(&a, &b, now, 1);
    let msg = sa.seal(&Message::Accept).unwrap();
    // Damaged, replayed, reflected, or from another session: refused.
    let mut bad = msg.clone();
    bad[0] ^= 1;
    assert!(sb.open(&bad).is_err());
    assert!(sa.open(&msg).is_err());
    sb.open(&msg).unwrap();
    assert!(sb.open(&msg).is_err());
    let (_, mut other) = open(&a, &b, now, 9);
    assert!(other.open(&msg).is_err());
    // A middleman gets two sessions, and two different numbers.
    let (left, right) = (open(&a, &m, now, 3).0, open(&m, &b, now, 5).0);
    assert_ne!(left.words(), right.words());
    assert_ne!(left.invitation().receiver, b.id());
    // Changing the invitation breaks it.
    let wait = invite(
        &GENESIS,
        &b.key,
        bhr(1),
        now,
        now + 1,
        &Zeroizing::new([1; 128]),
    )
    .unwrap();
    let mut inv = wait.invite().clone();
    inv.value = bhr(2);
    assert!(hello(&GENESIS, &a.key, &inv, &Zeroizing::new([2; 80])).is_err());
    let mut inv = wait.invite().clone();
    inv.keys = m.key.public().clone();
    assert!(hello(&GENESIS, &a.key, &inv, &Zeroizing::new([2; 80])).is_err());
    // A hello for one invitation does not fit another.
    let (h, _) = hello(&GENESIS, &a.key, wait.invite(), &Zeroizing::new([2; 80])).unwrap();
    let second = invite(
        &GENESIS,
        &b.key,
        bhr(1),
        now,
        now + 1,
        &Zeroizing::new([4; 128]),
    )
    .unwrap();
    assert!(second.finish(&GENESIS, &h).is_err());
    // Too long a window, and talking to oneself.
    assert!(invite(
        &GENESIS,
        &b.key,
        bhr(1),
        now,
        now + 601_000,
        &Zeroizing::new([4; 128])
    )
    .is_err());
    let own = invite(
        &GENESIS,
        &b.key,
        bhr(1),
        now,
        now + 1,
        &Zeroizing::new([4; 128]),
    )
    .unwrap();
    assert!(hello(&GENESIS, &b.key, own.invite(), &Zeroizing::new([2; 80])).is_err());
}

#[test]
fn any_mix_of_channels_and_little_overhead() {
    let bundle: Vec<u8> = (0..60_000u32).map(|i| (i * 7 % 251) as u8).collect();
    // Clean channel: just the headers on top.
    let (got, sent) = carry(&[1; 32], 3, &bundle, &mut [memory::pair(1400, 1)]);
    assert_eq!(got, bundle);
    assert!(sent < bundle.len() * 112 / 100, "{sent}");
    // Each alone, and all but one dead.
    for i in 0..5 {
        let mut one = vec![radios(9).swap_remove(i)];
        assert_eq!(carry(&[1; 32], 3, &bundle, &mut one).0, bundle);
        let mut links = radios(11);
        for (n, l) in links.iter_mut().enumerate() {
            if n != i {
                l.0.lose = 255;
            }
        }
        assert_eq!(carry(&[1; 32], 3, &bundle, &mut links).0, bundle);
    }
    for size in [1, 207, 208, 209, 416, 5_000] {
        let b = vec![9; size];
        assert_eq!(carry(&[1; 32], 3, &b, &mut radios(size as u64)).0, b);
    }
}

#[test]
fn foreign_packets_do_no_harm() {
    let bundle = vec![5u8; 5_000];
    let mut rx = Receiver::new(&[1; 32], 1);
    let mut wrong_key = Sender::new(&[2; 32], 1, &bundle).unwrap();
    let mut wrong_stream = Sender::new(&[1; 32], 2, &bundle).unwrap();
    let mut good = Sender::new(&[1; 32], 1, &bundle).unwrap();
    let mut out = None;
    while out.is_none() {
        assert!(rx.packet(&wrong_key.packet(1400).unwrap()).is_err());
        assert!(rx.packet(&wrong_stream.packet(1400).unwrap()).is_err());
        assert!(rx.packet(&[]).is_err());
        out = rx.packet(&good.packet(1400).unwrap()).unwrap();
    }
    assert_eq!(out.unwrap(), bundle);
    assert!(Sender::new(&[1; 32], 1, &[]).is_err());
    assert!(good.packet(frames::MIN_MTU - 1).is_err());
    assert_eq!(good.packet(frames::MIN_MTU).unwrap().len(), frames::MIN_MTU);
}

/// Whichever radio carries it, a hop is good in its own session only,
/// and the duplicate check asks for this session only.
#[test]
fn the_copy_check_is_tied_to_the_session_on_every_carrier() {
    let mut w = World::new(P);
    let (a, b) = (Phone::new(1, true), Phone::new(2, false));
    w.join(&a, bhr(300));
    w.fund(&a.owner, bhr(100));
    w.wait(168 * HOUR);
    let note = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
    let now = w.host.time_ms;
    let clock = ReceiverClock {
        now_ms: now,
        last_sync_ms: now,
    };
    let at = chain_of(&note, &[], &[]);
    for carrier in 0..5 {
        let (mut sa, mut sb) = open(&a, &b, now, 10 + carrier as u8 * 2);
        let (_, other) = open(&a, &b, now, 60 + carrier as u8 * 2);
        let hop = Journal::new(a.id())
            .pay(
                &GENESIS,
                &at,
                &note.id,
                &note,
                &ladder_of(1),
                sa.invitation(),
                now,
                &a.key,
                a.signer(),
                &mut Disk::default(),
            )
            .unwrap();
        let sealed = sa.seal(&Message::Deliver(Box::new(hop))).unwrap();
        let mut one = vec![radios(3).swap_remove(carrier)];
        let (got, _) = carry(sa.frame_key(), 0, &sealed, &mut one);
        let Message::Deliver(hop) = sb.open(&got).unwrap() else {
            panic!()
        };
        let held = HeldNote {
            note: ProvenLot {
                lot: note.clone(),
                proof: vec![],
            },
            hops: vec![*hop],
            relays: vec![],
        };
        let take = |s: &Session| {
            Journal::new(b.id()).accept(
                &P,
                &GENESIS,
                &clock,
                &held,
                s.invitation(),
                &TrustAll,
                &FlagStore::default(),
                &mut Disk::default(),
            )
        };
        assert!(
            take(&other).is_err(),
            "another session of the same two phones"
        );
        take(&sb).unwrap();
        // Duplicate check: both sides know the question, others do not.
        assert_eq!(sa.ask(&note.id), sb.ask(&note.id));
        assert_ne!(sb.ask(&note.id), other.ask(&note.id));
        let pocket = nearby::answer(&note.id, &sb.ask(&note.id), [9; 16], &a.key).unwrap();
        let see = |s: &Session| {
            nearby::judge(
                &note.id,
                &s.ask(&note.id),
                &s.giver,
                &s.givers_phone,
                std::slice::from_ref(&pocket),
            )
        };
        assert_eq!(see(&sb), nearby::Nearby::SecondPhone);
        assert_eq!(
            see(&other),
            nearby::Nearby::NothingSeen,
            "an answer from another session"
        );
    }
}

#[test]
fn only_a_passed_light_speed_check_says_near() {
    use bhram_offline::proximity::*;
    let (a, b) = (Phone::new(1, false), Phone::new(2, false));
    let now = START + 60_000;
    let (sa, sb) = open(&a, &b, now, 1);
    let (_, other) = open(&a, &b, now, 5);
    let good = Ranging {
        session: sb.id(),
        protection: Protection::SessionKey,
        double_sided: true,
        started_ms: now - 5_000,
        ended_ms: now - 1_000,
        samples_cm: vec![30; 20],
    };
    let see = |r: &Ranging| judge(&sb, Some(r), now);
    assert_eq!(see(&good), Distance::Near);
    assert_eq!(judge(&sa, Some(&good), now), Distance::Near);
    assert_eq!(judge(&sb, None, now), Distance::NotChecked);
    assert_eq!(
        judge(&other, Some(&good), now),
        Distance::NotChecked,
        "other session"
    );
    let with = |f: &dyn Fn(&mut Ranging)| {
        let mut r = good.clone();
        f(&mut r);
        see(&r)
    };
    assert_eq!(
        with(&|r| r.protection = Protection::TokenFromSession),
        Distance::Near
    );
    assert_eq!(
        with(&|r| r.protection = Protection::Weak),
        Distance::NotChecked
    );
    assert_eq!(with(&|r| r.double_sided = false), Distance::NotChecked);
    assert_eq!(with(&|r| r.samples_cm.truncate(15)), Distance::NotChecked);
    assert_eq!(
        with(&|r| r.samples_cm = vec![1; 2_000]),
        Distance::NotChecked
    );
    assert_eq!(with(&|r| r.started_ms = now - 16_000), Distance::NotChecked);
    assert_eq!(with(&|r| r.ended_ms = now + 1), Distance::NotChecked);
    assert_eq!(with(&|r| r.samples_cm = vec![1_200; 20]), Distance::Far);
    // A few forged short pulses among far ones do not make it near.
    assert_eq!(
        with(&|r| {
            r.samples_cm = vec![1_200; 20];
            r.samples_cm[..3].fill(0)
        }),
        Distance::Far
    );
    assert_eq!(
        with(&|r| r.samples_cm[..8].fill(1_200)),
        Distance::NotChecked,
        "unclear"
    );
    // The iPhone token goes through the session.
    let (mut sa, mut sb) = (sa, sb);
    let m = Message::RangingToken(vec![1; 200]);
    assert_eq!(sb.open(&sa.seal(&m).unwrap()).unwrap(), m);
}
