//! The faults of docs/models/joined.rs, "one rule broken at a time".
//! Each story runs on the real code up to the step where the broken rule
//! would let the thief through, and has to stop there.

use super::*;
use crate::count::{payee_accepts, NotPaid};
use crate::member::{Disk, LogEntry, Member, Refused};
use crate::records::{BookError, Refusal};
use crate::types::SlipError;

/// Note 1 signed twice: x (10) and y (11).
fn pair() -> (Arc<Slip>, Arc<Slip>) {
    (slip(10, &[1], 0, 100, &[]), slip(11, &[1], 0, 100, &[]))
}
const ALL: &[(usize, &[usize])] = &[(0, &[]), (1, &[]), (2, &[]), (3, &[])];

#[test]
fn c3_with_one_list_only() {
    let (x, y) = pair();
    let mut c = Chain::new(4, &[x.clone(), y.clone()]);
    // Member 0 leaves after epoch 2, member 4 comes in 3.
    let orders = Orders {
        changes: vec![
            crate::list::Change::Leave { bond: bond(0) },
            crate::list::Change::Join(Seat {
                bond: bond(4),
                vote_key: key(4),
                weight: 1,
            }),
        ],
        ..Orders::default()
    };
    c.close_with(ALL, &[], &orders);
    // x is final in epoch 2 with 0, 1 and the crook 3. In epoch 3 the
    // members 2, 4 and 3 are a quorum of the new list only.
    assert!(c.r.judge(&x, 2, &voters(&[0, 1, 3])).is_ok());
    assert_eq!(
        c.r.judge(&y, 3, &voters(&[2, 4, 3])),
        Err(Refusal::NeedRecord)
    );
    // With both lists it would be fine.
    assert!(c.r.judge(&y, 3, &voters(&[1, 2, 3, 4])).is_ok());
}

#[test]
fn payee_does_not_look_into_the_record() {
    let (x, y) = pair();
    let mut c = Chain::new(4, &[x.clone(), y.clone()]);
    c.close(&[(0, &[10]), (1, &[]), (3, &[])], &[]);
    assert_eq!(c.state(1), held(&[10]));
    let y = count(&y, 2, &[0, 1, 2, 3], c.now);
    // C3 has no record before the first epoch to fall back to... record 0.
    assert_eq!(payee_accepts(&c.r, &y, c.now), Err(NotPaid::Forbidden));
    c.close(ALL, &[]);
    let z = count(&y.slip, 3, &[0, 1, 2, 3], c.now);
    assert_eq!(payee_accepts(&c.r, &z, c.now), Err(NotPaid::Forbidden));
    assert_eq!(
        c.r.judge(&z.slip, 3, &voters(&[0, 1, 2, 3])),
        Err(Refusal::NotPermitted)
    );
}

#[test]
fn own_book_of_the_last_epoch_ignored() {
    let (x, y) = pair();
    let mut c = Chain::new(4, &[x.clone(), y.clone()]);
    let mut m = Member::new(key(0));
    assert!(m.turn(&c.r, T0, 0));
    m.slip(&c.r, x, true, false).unwrap();
    assert!(m.turn(&c.r, T0 + 10 * MIN, 0));
    assert_eq!(m.epoch(), Some(2));
    // Record 1 is not here: his own echo binds him.
    assert_eq!(
        m.slip(&c.r, y.clone(), true, false),
        Err(Refused::RivalBefore(pid(10)))
    );
    // Record 1 names x: still no.
    c.close(&[(0, &[10]), (1, &[]), (3, &[])], &[]);
    assert_eq!(
        m.slip(&c.r, y, true, false),
        Err(Refused::RivalBefore(pid(10)))
    );
}

#[test]
fn echo_after_the_report() {
    let (x, _) = pair();
    let c = Chain::new(4, &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    m.turn(&c.r, T0 + 10 * MIN, 0);
    let report = m.take().written().pop().unwrap();
    assert!(report.vote.report && report.vote.epoch == 1);
    m.slip(&c.r, x, true, true).unwrap();
    m.vote(&c.r, T0 + 10 * MIN);
    let step = m.take();
    assert!(step
        .write()
        .iter()
        .all(|e| !matches!(e, LogEntry::Echo { epoch: 1, .. })));
    assert!(step.written().iter().all(|b| b.vote.epoch == 2));
}

#[test]
fn record_forgets_what_it_saw() {
    let (x, y) = pair();
    let mut c = Chain::new(4, &[x.clone(), y.clone()]);
    // x is final with 0, 1, 3; the record hears 1, 2 and the crook,
    // who keeps quiet about it.
    c.close(&[(1, &[10]), (2, &[]), (3, &[])], &[]);
    assert_eq!(c.state(1), held(&[10]));
    assert!(!c.r.permits(1, &y));
}

#[test]
fn seen_alone_does_not_count_as_paid() {
    let (x, y) = pair();
    let mut c = Chain::new(4, &[x, y]);
    let r = c.close(&[(1, &[10]), (2, &[]), (3, &[])], &[]);
    assert_eq!(c.state(1), held(&[10]));
    assert!(r.spent.is_empty());
}

#[test]
fn disk_restored_and_votes_on() {
    let (x, y) = pair();
    let mut c = Chain::new(4, &[x.clone(), y.clone()]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    let mut old: Vec<LogEntry> = m.take().write().to_vec();
    m.slip(&c.r, x, true, true).unwrap();
    m.vote(&c.r, T0);
    let ballot = m.take().written().pop().unwrap();
    // The copy of the disk does not know x. He is silent, in this epoch
    // and in every later one, and makes no report.
    let mut back = Member::restore(key(0), old.clone(), Disk::Restored, &c.r);
    assert_eq!(
        back.slip(&c.r, y.clone(), true, false),
        Err(Refused::Silent)
    );
    assert_eq!(back.take().write(), &[LogEntry::Retired]);
    for i in 1..5 {
        c.idle();
        assert!(!back.turn(&c.r, T0 + i * 10 * MIN, 0));
        assert_eq!(
            back.slip(&c.r, y.clone(), true, false),
            Err(Refused::Silent)
        );
        assert!(!back.vote(&c.r, c.now));
    }
    assert!(back.take().is_empty());
    // That he gave up the key is in the log too.
    old.push(LogEntry::Retired);
    assert!(Member::restore(key(0), old.clone(), Disk::Newest, &c.r).is_retired());
    // If he believes the disk is the newest, his own vote tells him.
    old.pop();
    let mut fooled = Member::restore(key(0), old, Disk::Newest, &genesis(4));
    assert!(!fooled.is_retired());
    fooled.hears_himself(&sim::unsigned(&ballot).unwrap());
    assert!(fooled.is_retired());
}

/// Quarrel of x and y in record 1; returns the chain at record 1.
fn quarrel() -> (Chain, Arc<Slip>, Arc<Slip>) {
    let (x, y) = pair();
    let mut c = Chain::new(4, &[x.clone(), y.clone()]);
    c.close(&[(0, &[10]), (1, &[11]), (3, &[])], &[]);
    assert_eq!(c.state(1), held(&[10, 11]));
    (c, x, y)
}

#[test]
fn paid_and_shown_within_the_week() {
    let (mut c, x, y) = quarrel();
    for _ in 0..500 {
        c.idle();
        assert_eq!(c.state(1), held(&[10, 11]));
    }
    // An old count is good for a block, though not for a payee.
    let old = count(&x, 1, &[0, 2, 3], T0);
    assert!(payee_accepts(&c.r, &old, c.now).is_err());
    c.r.book(&old).unwrap();
    assert_eq!(c.state(1), State::Spent(pid(10)));
    assert_eq!(
        c.r.book(&count(&y, 1, &[1, 2, 3], T0)),
        Err(BookError::BoundBroken {
            note: note(1),
            other: pid(10)
        })
    );
    for _ in 0..600 {
        c.idle();
    }
    assert_eq!(c.state(1), State::Spent(pid(10)));
}

/// The price the paper names: whoever is paid from a quarrelled note and
/// tells nobody for the week loses the payment.
#[test]
fn paid_and_silent_for_the_week() {
    let (mut c, x, _) = quarrel();
    let mine = count(&x, 1, &[0, 2, 3], T0);
    assert!(payee_accepts(&genesis(4), &mine, T0).is_ok());
    while c.idle().freed.is_empty() {}
    assert_eq!(c.r.book(&mine), Err(BookError::TooLate(note(1))));
}

#[test]
fn votes_of_any_age() {
    let (x, _) = pair();
    let c = Chain::new(4, &[]);
    let day = c.r.times().day_ms;
    let n = count(&x, 1, &[0, 1, 2], T0);
    assert!(payee_accepts(&c.r, &n, T0 + day).is_ok());
    assert!(payee_accepts(&c.r, &n, T0 - day).is_ok());
    for now in [T0 + day + 1, T0 - day - 1] {
        assert_eq!(
            payee_accepts(&c.r, &n, now),
            Err(NotPaid::Count(Refusal::NoQuorum))
        );
    }
}

#[test]
fn the_week_starts_two_records_later() {
    let (mut c, ..) = quarrel();
    // h = 1, so the week is counted from record 3.
    let start = c.now + 20 * MIN;
    let week = c.r.times().week_ms;
    loop {
        let r = c.idle();
        if r.freed.is_empty() {
            assert!(r.time < start + week);
        } else {
            assert_eq!(r.time, start + week);
            break;
        }
    }
    let m = c.r.current(&note(1));
    assert_eq!((m.version, m.state), (1, State::Nothing));
}

#[test]
fn notes_of_a_quarrel_are_freed_together() {
    // P(1, 2) and Q(1): note 2 hangs on P.
    let (p, q) = (
        slip(10, &[1, 2], 0, 1_000, &[]),
        slip(11, &[1], 0, 1_000, &[]),
    );
    let mut c = Chain::new(4, &[p.clone(), q]);
    c.close(&[(0, &[10]), (1, &[11]), (3, &[])], &[]);
    assert_eq!(c.state(2), held(&[10]));
    let freed = loop {
        let r = c.idle();
        if !r.freed.is_empty() {
            break r.freed;
        }
    };
    assert_eq!(freed, vec![note(1), note(2)]);
    assert!(!c.r.is_waiting(&pid(10)));
    // The old slip is dead on both.
    assert!(!c.r.permits(c.r.newest(), &p));
    assert_eq!(
        c.r.book(&count(&p, 1, &[0, 2, 3], T0)),
        Err(BookError::TooLate(note(1)))
    );
}

#[test]
fn beaten_payment_is_struck() {
    let (p, q) = (slip(10, &[1, 2], 0, 100, &[]), slip(11, &[1], 0, 100, &[]));
    let mut c = Chain::new(4, &[p, q.clone()]);
    c.close(&[(0, &[10]), (1, &[11]), (3, &[])], &[]);
    c.r.book(&count(&q, 1, &[1, 2, 3], T0)).unwrap();
    // Note 2 waits for nobody and pays again, in the same version.
    assert_eq!(c.r.current(&note(2)), Mark::NEW);
    assert!(!c.r.is_waiting(&pid(10)));
    c.idle();
    assert!(c.r.permits(2, &slip(12, &[2], 0, 100, &[])));
}

#[test]
fn payment_built_on_a_payment_without_its_count() {
    let (x, _) = pair();
    let d = slip(20, &[2], 0, 100, &[10]);
    let mut c = Chain::new(4, &[x.clone(), d.clone()]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    assert_eq!(
        m.slip(&c.r, d.clone(), false, false),
        Err(Refused::Parent(pid(10)))
    );
    // A report that names d without the count of x is no report.
    c.now += 10 * MIN;
    let bad = c.plan(&[(0, &[20]), (1, &[]), (3, &[])], &[], &Orders::default());
    assert_eq!(
        bad,
        Err(CloseError::ParentOpen {
            member: key(0),
            payment: pid(20),
            parent: pid(10)
        })
    );
    // With it, both stand; and d alone is never booked before x.
    assert_eq!(
        c.r.book(&count(&d, 1, &[0, 1, 2], T0)),
        Err(BookError::ParentOpen(pid(10)))
    );
    c.close(
        &[(0, &[20]), (1, &[]), (3, &[])],
        &[count(&x, 1, &[0, 1, 2], T0)],
    );
    assert_eq!(c.state(1), State::Spent(pid(10)));
    assert_eq!(c.state(2), held(&[20]));
    c.idle();
    // Now a record names x as spent: the count is not needed.
    let mut m = Member::new(key(1));
    m.turn(&c.r, c.now, 0);
    m.slip(&c.r, d, false, false).unwrap();
}

#[test]
fn leaving_member_goes_on_for_one_epoch() {
    let mut c = Chain::new(4, &[]);
    let orders = Orders {
        changes: vec![crate::list::Change::Leave { bond: bond(0) }],
        ..Orders::default()
    };
    c.close_with(ALL, &[], &orders);
    let mut m = Member::new(key(0));
    m.turn(&c.r, c.now, 0);
    assert_eq!(m.epoch(), Some(2));
    m.turn(&c.r, c.now + 10 * MIN, 0);
    assert_eq!(m.take().written().len(), 1); // his report for 2
                                             // Epoch 3 has no seat for him, and he still echoes.
    assert_eq!(m.epoch(), Some(3));
    assert!(!c.r.list(3).unwrap().has(&key(0)));
    m.slip(&c.r, slip(10, &[1], 0, 100, &[]), true, true)
        .unwrap();
    assert!(m.vote(&c.r, c.now));
    assert_eq!(m.take().written().len(), 1);
    // No report for 3, and nothing at all in 4.
    c.idle();
    m.turn(&c.r, c.now + 30 * MIN, 0);
    assert_eq!(m.epoch(), Some(4));
    assert!(m.take().written().is_empty());
    assert_eq!(
        m.slip(&c.r, slip(11, &[2], 0, 100, &[]), true, true),
        Err(Refused::Silent)
    );
    assert!(!m.vote(&c.r, c.now));
}

#[test]
fn two_owners_in_one_payment() {
    let p = payment(&[1, 2], 0, 100, &[]);
    let (a, b) = (OwnerCommit([1; 32]), OwnerCommit([2; 32]));
    assert_eq!(
        Slip::checked(pid(1), p.clone(), &[a, b], false),
        Err(SlipError::TwoOwners)
    );
    assert_eq!(
        Slip::checked(pid(1), p.clone(), &[a], false),
        Err(SlipError::Owners)
    );
    assert!(Slip::checked(pid(1), p, &[a, a], false).is_ok());
}

/// Found with the Lean proof: an honest member who has record `e`
/// already while he is still in epoch `e` must ask record `e-1`, or his
/// two votes are evidence against him (G2).
#[test]
fn a_member_ahead_with_the_records_stays_innocent() {
    let x = slip(10, &[1, 2], 0, 100, &[]);
    let (y, z) = (slip(11, &[1], 0, 100, &[]), slip(12, &[2], 0, 100, &[]));
    let mut c = Chain::new(4, &[x.clone(), y.clone(), z.clone()]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    m.slip(&c.r, x, true, false).unwrap();
    m.turn(&c.r, T0 + 10 * MIN, 0);
    c.close(&[(0, &[10]), (1, &[]), (3, &[])], &[]);
    // z was echoed by 1, 2 and the crook in epoch 1.
    c.close(ALL, &[count(&z, 1, &[1, 2, 3], T0)]);
    assert!(c.r.permits(2, &y) && !c.r.permits(1, &y));
    assert_eq!(m.epoch(), Some(2));
    assert_eq!(
        m.slip(&c.r, y.clone(), true, false),
        Err(Refused::RivalBefore(pid(10)))
    );
    // In epoch 3 nothing is in the way any more.
    m.turn(&c.r, c.now, 0);
    assert_eq!(m.epoch(), Some(3));
    m.slip(&c.r, y, true, false).unwrap();
}
