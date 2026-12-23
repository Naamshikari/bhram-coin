//! Journals, restarts, restored copies, and what a till believes.
mod common;
use bhram_core::{Decode, Encode, Hash32, OwnerCommit};
use bhram_island::journal::Persist;
use bhram_island::keeper::{Answer, Keeper};
use bhram_island::payee::{Status, Till};
use bhram_island::payer::Purse;
use bhram_island::*;
use common::*;

struct Setup {
    keys: Vec<Key>,
    payer: Key,
    lock: Lock,
    roster: Roster,
}
fn setup() -> Setup {
    let keys: Vec<Key> = (0..7).map(Key::keeper).collect();
    let payer = Key::toy(20);
    let island = Hash32([5; 32]);
    Setup {
        lock: Lock {
            id: Hash32([1; 32]),
            island,
            roster: 1,
            owner: payer.id(),
            spend_key: payer.id(),
            seal: seal_of(&OPENING),
            value: bhr(10),
            bond: bhr(50),
            locked_ms: T0,
            bonded_until_ms: T0 + 30 * MIN,
            spend_until_ms: T0 + DAY,
            claim_until_ms: T0 + 4 * DAY,
        },
        roster: Roster {
            island,
            version: 1,
            keys: std::array::from_fn(|i| keys[i].keys().clone()),
        },
        keys,
        payer,
    }
}
fn pay(s: &Setup, n: u8) -> Spend {
    spend(&s.payer, &s.lock, OwnerCommit([n; 32]), n).0
}
fn vote(a: Answer) -> Vote {
    match a {
        Answer::Vote(v) => *v,
        x => panic!("{x:?}"),
    }
}

#[test]
fn first_payment_only_and_the_same_bytes_after_a_restart() {
    let s = setup();
    let mut d = Disk::default();
    let mut k = keeper(&s.keys[0], s.lock.island, 0, &mut d);
    let (a, b) = (pay(&s, 1), pay(&s, 2));
    let v = vote(
        k.answer(&Toy, &s.lock, &s.roster, &a, T0 + 5, &mut d)
            .unwrap(),
    );
    v.verify(&Toy, &G, s.keys[0].keys()).unwrap();
    let no = k
        .answer(&Toy, &s.lock, &s.roster, &b, T0 + 6, &mut d)
        .unwrap();
    assert_eq!(no, Answer::Conflict(Box::new(a.clone())));
    let (mut k, good) =
        Keeper::open(G, s.lock.island, 0, &d.bytes, d.mark, key_of(&s.keys[0])).unwrap();
    assert_eq!(good, d.bytes.len());
    // Even long after t1: it was decided before.
    let again = k
        .answer(&Toy, &s.lock, &s.roster, &a, T0 + 9 * DAY, &mut d)
        .unwrap();
    assert_eq!(vote(again), v);
    assert!(matches!(
        k.answer(&Toy, &s.lock, &s.roster, &b, T0, &mut d).unwrap(),
        Answer::Conflict(_)
    ));
}

/// Cut the write at every byte: a payment is remembered, or it was never
/// signed.
#[test]
fn a_power_cut_at_any_byte_never_leads_to_two_votes() {
    let s = setup();
    let (a, b) = (pay(&s, 1), pay(&s, 2));
    let mut fresh = Disk::default();
    let _ = keeper(&s.keys[0], s.lock.island, 0, &mut fresh);
    let whole = {
        let mut d = fresh.clone();
        let (mut k, _) =
            Keeper::open(G, s.lock.island, 0, &d.bytes, d.mark, key_of(&s.keys[0])).unwrap();
        k.answer(&Toy, &s.lock, &s.roster, &a, T0, &mut d).unwrap();
        d.bytes.len() - fresh.bytes.len()
    };
    for cut in (0..=whole).step_by(7).chain([whole - 1, whole]) {
        let mut d = fresh.clone();
        let (mut k, _) =
            Keeper::open(G, s.lock.island, 0, &d.bytes, d.mark, key_of(&s.keys[0])).unwrap();
        d.cut = Some(cut);
        assert!(k.answer(&Toy, &s.lock, &s.roster, &a, T0, &mut d).is_err());
        assert!(
            k.answer(&Toy, &s.lock, &s.roster, &b, T0, &mut d).is_err(),
            "stopped"
        );
        let (mut k, good) =
            Keeper::open(G, s.lock.island, 0, &d.bytes, d.mark, key_of(&s.keys[0])).unwrap();
        d.bytes.truncate(good);
        d.mark(k.records()).unwrap();
        let r = k.answer(&Toy, &s.lock, &s.roster, &b, T0, &mut d).unwrap();
        // The whole record reached the disk: the first payment stands.
        assert_eq!(matches!(r, Answer::Conflict(_)), cut == whole);
        Keeper::open(G, s.lock.island, 0, &d.bytes, d.mark, key_of(&s.keys[0])).unwrap();
    }
}

#[test]
fn a_lost_damaged_or_older_journal_retires_the_key() {
    let s = setup();
    let mut d = Disk::default();
    let mut k = keeper(&s.keys[0], s.lock.island, 0, &mut d);
    let backup = d.bytes.clone();
    k.answer(&Toy, &s.lock, &s.roster, &pay(&s, 1), T0, &mut d)
        .unwrap();
    let open = |log: &[u8], mark| {
        Keeper::open(G, s.lock.island, 0, log, mark, key_of(&s.keys[0])).map(|_| ())
    };
    open(&d.bytes, d.mark).unwrap();
    assert!(open(&[], d.mark).is_err(), "lost");
    assert!(open(&backup, d.mark).is_err(), "restored from a backup");
    assert!(
        open(&backup, 0).is_err(),
        "nobody can say whether it is old"
    );
    assert!(open(&d.bytes, 0).is_err());
    assert!(Keeper::open(G, Hash32([6; 32]), 0, &d.bytes, d.mark, key_of(&s.keys[0])).is_err());
    for i in 0..d.bytes.len() {
        let mut bad = d.bytes.clone();
        bad[i] ^= 1 << (i % 8);
        assert!(open(&bad, d.mark).is_err(), "byte {i}");
    }
}

#[test]
fn a_keeper_signs_only_for_its_own_notes_in_time() {
    let s = setup();
    let mut d = Disk::default();
    let mut k = keeper(&s.keys[0], s.lock.island, 0, &mut d);
    let a = pay(&s, 1);
    let size = d.bytes.len();
    let mut other = s.lock;
    other.island = Hash32([6; 32]);
    assert!(k.answer(&Toy, &other, &s.roster, &a, T0, &mut d).is_err());
    let mut newer = s.roster.clone();
    newer.version = 2;
    assert!(k.answer(&Toy, &s.lock, &newer, &a, T0, &mut d).is_err());
    let mut seats = s.roster.clone();
    seats.keys.swap(0, 1);
    assert!(k.answer(&Toy, &s.lock, &seats, &a, T0, &mut d).is_err());
    assert!(k
        .answer(&Toy, &s.lock, &s.roster, &a, T0 + DAY, &mut d)
        .is_err());
    // Nobody but the payer can use up a note.
    let mut forged = a.clone();
    forged.challenge = Hash32([9; 32]);
    assert!(k
        .answer(&Toy, &s.lock, &s.roster, &forged, T0, &mut d)
        .is_err());
    assert_eq!((k.notes(), d.bytes.len()), (0, size));
}

#[test]
fn an_honest_wallet_signs_once_even_after_a_restore() {
    let s = setup();
    let mut d = Disk::default();
    let mut p = Purse::create(G, &mut d).unwrap();
    let old = d.bytes.clone();
    let (c1, c2) = (Hash32([1; 32]), Hash32([2; 32]));
    let first = p.pay(&s.payer, &s.lock, c1, OPENING, &mut d).unwrap();
    assert_eq!(
        p.pay(&s.payer, &s.lock, c1, OPENING, &mut d).unwrap(),
        first
    );
    assert!(p.pay(&s.payer, &s.lock, c2, OPENING, &mut d).is_err());
    let (mut p, _) = Purse::open(G, &d.bytes, d.mark).unwrap();
    assert!(p.pay(&s.payer, &s.lock, c2, OPENING, &mut d).is_err());
    assert_eq!(
        p.pay(&s.payer, &s.lock, c1, OPENING, &mut d).unwrap(),
        first
    );
    assert!(Purse::open(G, &old, d.mark).is_err());
    assert!(Purse::open(G, &[], d.mark).is_err());
}

#[test]
fn a_till_says_final_only_with_five_and_bonded_only_in_time() {
    let s = setup();
    let mut disks: Vec<Disk> = vec![Disk::default(); 7];
    let mut ks: Vec<Keeper> = (0..7)
        .map(|i| keeper(&s.keys[i], s.lock.island, i as u8, &mut disks[i]))
        .collect();
    let till = |n: u8| Till::new(G, OwnerCommit([n; 32]), [n; 32]);
    let spend_for = |t: &Till| {
        let mut d = Disk::default();
        let mut p = Purse::create(G, &mut d).unwrap();
        p.pay(&s.payer, &s.lock, t.request().challenge(), OPENING, &mut d)
            .unwrap()
    };
    let (mut a, mut b) = (till(1), till(2));
    let (pa, pb) = (spend_for(&a), spend_for(&b));
    assert!(
        a.receive(&Toy, &s.lock, &s.roster, pb.clone(), T0).is_err(),
        "for the other till"
    );
    a.receive(&Toy, &s.lock, &s.roster, pa.clone(), T0).unwrap();
    b.receive(&Toy, &s.lock, &s.roster, pb.clone(), T0).unwrap();
    let mut ask = |i: usize, p: &Spend, at: u64| match ks[i]
        .answer(&Toy, &s.lock, &s.roster, p, at, &mut disks[i])
        .unwrap()
    {
        Answer::Vote(v) => Message::Vote(v),
        Answer::Conflict(c) => Message::Conflict(c),
    };
    for i in 0..4 {
        let m = ask(i, &pa, T0);
        // Junk: another seat's number, another sale, twice.
        if let Message::Vote(v) = &m {
            let mut w = v.clone();
            w.seat = 6;
            assert!(a.hear(&Toy, Message::Vote(w), T0).is_err());
            assert!(b.hear(&Toy, m.clone(), T0).is_err());
        }
        a.hear(&Toy, m.clone(), T0).unwrap();
        a.hear(&Toy, m, T0).unwrap();
        assert_eq!(a.status(), Status::Waiting { votes: i + 1 });
    }
    // Four votes: the bond, if fresh and in time.
    assert!(a.accept_bonded(&Params::V1, T0 + 30 * MIN, T0).is_err());
    assert!(a.accept_bonded(&Params::V1, T0, T0 - DAY - 1).is_err());
    assert!(
        a.accept_bonded(&Params::V1, T0, T0 + 1).is_err(),
        "clock behind"
    );
    a.accept_bonded(&Params::V1, T0 + 30 * MIN - 1, T0).unwrap();
    assert!(matches!(a.status(), Status::Bonded { votes: 4, .. }));
    let fifth = ask(4, &pa, T0);
    a.hear(&Toy, fifth, T0).unwrap();
    assert_eq!(
        a.status(),
        Status::IslandFinal {
            settle_by_ms: T0 + 4 * DAY
        }
    );
    // The second till gets a proof from the first keeper it reaches.
    let no = ask(0, &pb, T0);
    b.hear(&Toy, no, T0).unwrap();
    assert_eq!(b.status(), Status::Copy);
    b.copy_proof().unwrap().verify(&Toy, &G, &s.lock).unwrap();
    assert!(b.accept_bonded(&Params::V1, T0, T0).is_err());
    assert_eq!(a.missing(), vec![5, 6]);
}

/// Most of five clocks say t1 is over: no certificate, whatever the
/// till's own clock says.
#[test]
fn votes_signed_too_late_make_no_certificate() {
    let s = setup();
    let a = pay(&s, 1);
    let mut lock = s.lock;
    lock.spend_until_ms = T0 + 10 * DAY;
    let mut t = Till::new(G, OwnerCommit([1; 32]), [1; 32]);
    t.receive(&Toy, &s.lock, &s.roster, a.clone(), T0).unwrap();
    let mut last = Ok(());
    for i in 0..5usize {
        let mut d = Disk::default();
        let mut k = keeper(&s.keys[i], s.lock.island, i as u8, &mut d);
        let at = if i < 3 { T0 + 2 * DAY } else { T0 };
        let v = vote(k.answer(&Toy, &lock, &s.roster, &a, at, &mut d).unwrap());
        last = t.hear(&Toy, Message::Vote(Box::new(v)), T0);
    }
    assert!(last.is_err());
    assert!(t.certificate().is_none());
}

#[test]
fn sizes() {
    let s = setup();
    let a = pay(&s, 1);
    println!(
        "payment {} bytes, vote {}, certificate {}, roster {}, lock {}",
        a.to_bytes().len(),
        bhram_core::HybridSig::VALIDATOR_BYTES + 73,
        <Certificate as bhram_core::Decode>::MAX_BYTES,
        s.roster.to_bytes().len(),
        s.lock.to_bytes().len()
    );
}

/// The short form is the same payment, and only with the right keys.
#[test]
fn a_short_payment_needs_the_payers_keys() {
    let s = setup();
    let a = pay(&s, 1);
    let bytes = Message::Short(Box::new(ShortSpend::from(&a))).to_bytes();
    println!("short payment {} bytes", bytes.len());
    let Message::Short(x) = Message::from_bytes(&bytes).unwrap() else {
        panic!()
    };
    assert_eq!(x.clone().with(a.keys.clone()), a);
    let wrong = x.with(Key::toy(21).0.public().clone());
    assert!(wrong.verify(&Toy, &G, &s.lock).is_err());
}
