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
fn an_end_far_away_has_no_answer() {
    let c = Chain::new(4, &[]);
    let spends = [Spend {
        note: note(1),
        version: 0,
    }];
    assert_eq!(c.r.fate(&pid(1), 5_000, &spends), None);
    assert_eq!(c.r.fate(&pid(1), 4_032, &spends), Some(Fate::Waits));
}

/// **Open fault of the vote rules, found 23 Dec 2026.** Rivals on the same
/// notes cannot stretch a quarrel, but a chain can: each new payment takes
/// one note of the last link, still permitted by the record before, and one
/// fresh note. The quarrel "changes" every epoch and its week never starts.
/// One member with a bad mind and a small note of the payer's every ten
/// minutes hold the first payment for ever. This test states what happens
/// today; when the rule is repaired it must be turned round.
#[test]
fn open_fault_a_chain_of_new_notes_stretches_a_quarrel() {
    let mut all = vec![slip(10, &[1, 2], 0, 1, &[])];
    all.extend((11..240).map(|i| slip(i, &[i - 9, i - 8], 0, 2_000, &[])));
    let mut c = Chain::new(4, &all);
    let first = c.now;
    for i in 10..240 {
        // Six hours an epoch: the week is over after 28 of them.
        c.now += 350 * MIN;
        let r = c.close(&[(0, &[]), (1, &[]), (3, &[i])], &[]);
        assert!(r.freed.is_empty());
    }
    assert!(c.now - first > 8 * 7 * 24 * 60 * MIN);
    assert_eq!(fate(&c, 10), Fate::Waits);
}
