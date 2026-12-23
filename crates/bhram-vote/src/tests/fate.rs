//! `Records::fate`: for each course of a payment, never `Dead` while it can
//! still become final, and never changed once decided.
use super::*;
use crate::fate::Fate;

const ALL: &[(usize, &[usize])] = &[(0, &[]), (1, &[]), (2, &[])];
fn fate(c: &Chain, id: usize) -> Fate {
    let p = c.slips[&pid(id)].payment().clone();
    c.r.fate(&pid(id), p.last, &p.spends).unwrap()
}

#[test]
fn unseen_is_dead_only_with_the_record_of_the_last_epoch() {
    let mut c = Chain::new(4, &[slip(10, &[1, 2], 0, 3, &[])]);
    for _ in 0..3 {
        assert_eq!(fate(&c, 10), Fate::Waits);
        c.close(ALL, &[]);
    }
    assert_eq!(fate(&c, 10), Fate::Dead);
}

#[test]
fn a_count_or_a_rival_decides_at_once() {
    let mut c = Chain::new(
        4,
        &[slip(10, &[1, 2], 0, 9, &[]), slip(11, &[2], 0, 9, &[])],
    );
    c.close(&[(0, &[10]), (1, &[10]), (2, &[10])], &[]);
    assert_eq!((fate(&c, 10), fate(&c, 11)), (Fate::Final, Fate::Dead));
    for _ in 0..20 {
        c.close(ALL, &[]);
        assert_eq!((fate(&c, 10), fate(&c, 11)), (Fate::Final, Fate::Dead));
    }
}

/// One member echoed it in its last epoch; a count may be hidden.
#[test]
fn held_waits_for_the_week_or_for_the_count() {
    for shown in [false, true] {
        let s = slip(10, &[1], 0, 1, &[]);
        let mut c = Chain::new(4, &[s.clone()]);
        let at = c.now;
        c.close(&[(0, &[10]), (1, &[]), (3, &[])], &[]);
        for n in 0..1_100 {
            assert_eq!(fate(&c, 10), Fate::Waits);
            if shown && n == 900 {
                c.close(ALL, &[count(&s, 1, &[0, 2, 3], at)]);
                break;
            }
            if !c.close(ALL, &[]).freed.is_empty() {
                break;
            }
        }
        let end = if shown { Fate::Final } else { Fate::Dead };
        assert_eq!(fate(&c, 10), end);
        c.close(ALL, &[]);
        assert_eq!(fate(&c, 10), end);
    }
}

#[test]
fn too_early_and_too_late_have_no_answer() {
    let mut c = Chain::new(4, &[slip(10, &[1], 0, 1, &[])]);
    let mine = [Spend {
        note: note(1),
        version: 0,
    }];
    let other = [Spend {
        note: note(2),
        version: 0,
    }];
    let life = c.r.times().max_life_epochs;
    assert_eq!(c.r.fate(&pid(1), life + 1, &other), None);
    assert_eq!(c.r.fate(&pid(1), life, &other), Some(Fate::Waits));
    // A final payment is never called dead, also when the eras have
    // forgotten its mark.
    c.close(&[(0, &[10]), (1, &[10]), (2, &[10])], &[]);
    let mut last_words = None;
    while c.r.newest() < 4 * life {
        c.close(ALL, &[]);
        let f = c.r.fate(&pid(10), 1, &mine);
        assert!(f.is_none() || f == Some(Fate::Final));
        assert!(last_words.is_some() || c.r.newest() > 1 + life || f.is_some());
        if f.is_none() {
            last_words = Some(c.r.newest());
        }
    }
    assert!(last_words.is_some());
    assert_eq!(c.r.fate(&pid(1), 1, &other), None);
}

/// Found while reading for the offline notes: a payer with one crooked
/// member signs a chain, each payment on one note of the last and one
/// fresh note. It moved the week of the first for ever.
#[test]
fn a_chain_of_new_notes_moves_no_week() {
    let mut all = vec![slip(10, &[1, 2], 0, 1, &[])];
    all.extend((11..240).map(|i| slip(i, &[i - 9, i - 8], 0, 1_000, &[])));
    let mut c = Chain::new(4, &all);
    let day = 24 * 60 * MIN;
    let first = c.now;
    let mut end = [None; 240];
    for i in 10..240 {
        // Six hours an epoch: the week is over after 28 of them.
        c.now += 350 * MIN;
        c.close(&[(0, &[]), (1, &[]), (3, &[i])], &[]);
        for (j, end) in end.iter_mut().enumerate().take(i + 1).skip(10) {
            if end.is_none() && fate(&c, j) == Fate::Dead {
                *end = Some(c.now);
            }
        }
    }
    // One week and two records after it was stuck, each of them.
    for (j, end) in end.iter().enumerate().take(200).skip(10) {
        let named = first + (j as u64 - 9) * day / 4;
        assert!(end.unwrap() <= named + 8 * day, "{j}");
    }
    for _ in 0..40 {
        c.now += 350 * MIN;
        c.close(ALL, &[]);
    }
    assert_eq!(c.r.waiting().count(), 0);
}

/// Found by the random networks: a payment that lost one note to the week
/// keeps its place on the others until their own week is over. If it were
/// struck there and the version stayed, a rival could get a second count
/// for the same version.
#[test]
fn a_dead_payment_leaves_no_note_in_its_old_version() {
    let p = slip(10, &[1, 2, 3], 0, 1_000, &[]);
    let (q, r) = (slip(11, &[1], 0, 1_000, &[]), slip(12, &[2], 0, 1_000, &[]));
    let mut c = Chain::new(4, &[p.clone(), q, r.clone()]);
    c.close(&[(0, &[10]), (1, &[11]), (3, &[])], &[]);
    c.close(&[(0, &[]), (1, &[]), (3, &[12])], &[]);
    assert_eq!(c.state(2), held(&[10, 12]));
    let mut all = Vec::new();
    while all.len() < 3 {
        c.now += 350 * MIN;
        let rec = c.close(ALL, &[]);
        all.extend(rec.freed);
        for s in [&p, &r] {
            assert!(!c.r.permits(c.r.newest(), s));
        }
    }
    // Note 3 was blocked by note 1 from the start, note 2 as well: none
    // waited for the other.
    assert_eq!(all, vec![note(1), note(2), note(3)]);
    assert_eq!(c.r.waiting().count(), 0);
    for n in 1..4 {
        assert_eq!((c.now_mark(n).version, c.state(n)), (1, State::Nothing));
    }
    assert_eq!((fate(&c, 10), fate(&c, 12)), (Fate::Dead, Fate::Dead));
}
