//! Eras (E1 to E4): marks leave memory, and nothing old comes back.

use super::*;
use crate::eras::ClaimProof;
use crate::records::BookError;

const N: u64 = 5;
type Tree = crate::map::Map<NoteKey, Mark, true>;

fn chain(week_ms: u64, slips: &[Arc<Slip>]) -> Chain {
    let mut c = Chain::new(4, slips);
    let t = Times {
        era_records: N,
        week_ms,
        week_records: 2,
        ..Times::default()
    };
    let four = list(&[(0, 1), (1, 1), (2, 1), (3, 1)]);
    c.r = Records::genesis(GenesisHash([9; 32]), t, four, RULES, T0);
    c
}
fn claiming(id: usize, n: usize, version: Version, until: Era) -> Arc<Slip> {
    let mut p = payment(&[n], version, 900, &[]);
    p.until = vec![until];
    Arc::new(Slip::checked(pid(id), p, &[key(0)], false).unwrap())
}
/// Keeps the trees of closed eras, as an archive does.
#[derive(Default)]
struct Archive(Vec<Tree>);
impl Archive {
    fn keep(&mut self, r: &Records) {
        if let Some(t) = r.closed_era(self.0.len() as u64) {
            self.0.push(t.clone());
        }
    }
    fn proof(&self, n: usize, from: u64, until: u64) -> ClaimProof {
        let eras = (from..until).rev();
        ClaimProof(eras.map(|e| self.0[e as usize].prove(&note(n))).collect())
    }
    /// Is there any proof at all for this claim?
    fn provable(&self, r: &Records, s: &Spend, n: usize, until: u64) -> bool {
        until <= self.0.len() as u64
            && (0..=until).any(|from| r.claim_holds(s, until, None, &self.proof(n, from, until)))
    }
}
fn go_to(c: &mut Chain, a: &mut Archive, record: u64) {
    while c.r.newest() < record {
        c.idle();
        a.keep(&c.r);
    }
}

#[test]
fn spent_marks_leave_memory_and_old_slips_stay_dead() {
    let x = claiming(10, 1, 0, 0);
    let mut c = chain(20 * MIN, &[]);
    let mut a = Archive::default();
    c.r.book(&count(&x, 1, &[0, 1, 2], T0)).unwrap();
    let old = count(&claiming(11, 1, 0, 0), 1, &[1, 2, 3], T0);
    let spend = x.payment().spends[0];
    for e in 1..8 * N {
        go_to(&mut c, &mut a, e);
        let era = e / N;
        assert_eq!(c.r.mark(e, &note(1)).is_some(), era <= 1, "record {e}");
        // Whatever the rival claims, it is not permitted or not true.
        for until in 0..=era + 1 {
            let y = claiming(11, 1, 0, until);
            let both = c.r.permits(e, &y) && a.provable(&c.r, &spend, 1, until);
            assert!(!both, "record {e}, until {until}");
        }
        assert!(c.r.book(&old).is_err());
    }
    assert_eq!(c.r.era_roots().len(), 7);
}

#[test]
fn a_sleeping_note_wakes_with_its_paths() {
    let mut c = chain(20 * MIN, &[]);
    let mut a = Archive::default();
    c.r.book(&count(&claiming(10, 1, 0, 0), 1, &[0, 1, 2], T0))
        .unwrap();
    go_to(&mut c, &mut a, 4 * N + 1);
    let e = c.r.newest();
    let x = claiming(20, 2, 0, 0);
    let spend = x.payment().spends[0];
    assert!(!c.r.permits(e, &x));
    assert_eq!(c.r.book_final(&x), Err(BookError::TooOld(note(2))));
    // Era 4 asks for all eras before 3.
    let x = claiming(20, 2, 0, 3);
    assert!(c.r.permits(e, &x) && !c.r.permits(e, &claiming(20, 2, 0, 2)));
    let holds = |s: &Spend, born, p: &ClaimProof| c.r.claim_holds(s, 3, born, p);
    assert!(holds(&spend, None, &a.proof(2, 0, 3)));
    // Made in era 2 or 3, and the rules know it.
    assert!(holds(&spend, Some(2), &a.proof(2, 2, 3)));
    assert!(holds(&spend, Some(3), &ClaimProof::default()));
    // Too few paths, too many, another version, a spent note.
    assert!(!holds(&spend, None, &a.proof(2, 1, 3)));
    assert!(!holds(&spend, Some(2), &a.proof(2, 0, 3)));
    let v1 = Spend {
        version: 1,
        ..spend
    };
    assert!(!holds(&v1, None, &a.proof(2, 0, 3)));
    let one = Spend {
        note: note(1),
        version: 0,
    };
    assert!(!holds(&one, None, &a.proof(1, 0, 3)));
    // It pays, and is known again.
    c.r.book(&count(&x, e + 1, &[0, 1, 2], c.now)).unwrap();
    c.idle();
    let m = c.r.mark(e + 1, &note(2)).unwrap();
    assert_eq!(m.state, State::Spent(pid(20)));
}

#[test]
fn a_freed_note_keeps_its_version_through_the_eras() {
    let (x, y) = (claiming(10, 1, 0, 0), claiming(11, 1, 0, 0));
    let mut c = chain(20 * MIN, &[x, y.clone()]);
    let mut a = Archive::default();
    c.close(&[(0, &[10]), (1, &[11]), (3, &[])], &[]);
    while c.idle().freed.is_empty() {
        a.keep(&c.r);
    }
    a.keep(&c.r);
    let era = c.r.newest() / N;
    assert_eq!(c.now_mark(1).version, 1);
    go_to(&mut c, &mut a, (era + 4) * N);
    let e = c.r.newest();
    assert_eq!(c.r.mark(e, &note(1)), None);
    let until = era + 3;
    let z = claiming(12, 1, 1, until);
    let paths = a.proof(1, era, until);
    assert!(c.r.claim_holds(&z.payment().spends[0], until, None, &paths));
    assert!(c.r.permits(e, &z));
    // The old version finds no proof.
    assert!(!a.provable(&c.r, &y.payment().spends[0], 1, until));
    // Claiming nothing is version 0, also in the first era.
    assert!(!c.r.permits(e, &claiming(13, 1, 1, 0)));
    assert!(!chain(1, &[]).r.permits(0, &claiming(13, 1, 1, 0)));
}

#[test]
fn a_held_note_goes_through_every_era() {
    let (x, y) = (claiming(10, 1, 0, 0), claiming(11, 1, 0, 0));
    let mut c = chain(u64::MAX, &[x.clone(), y]);
    let mut a = Archive::default();
    c.close(&[(0, &[10]), (1, &[11]), (3, &[])], &[]);
    go_to(&mut c, &mut a, 6 * N + 2);
    assert_eq!(c.state(1), held(&[10, 11]));
    // A count from the first epoch, shown now.
    c.r.book(&count(&x, 1, &[0, 2, 3], T0)).unwrap();
    assert_eq!(c.state(1), State::Spent(pid(10)));
}

/// Trap found by the Lean worker: a payment can be final on the word of
/// a record of the era before, with a claim that is too short for the
/// new era. It has to be held all the same, by C1 and by C3.
#[test]
fn a_payment_over_the_border_of_two_eras_is_held() {
    for steps in [1, 2] {
        // Era 2 is content with until = 1, era 3 is not.
        let x = claiming(10, 7, 0, 1);
        let y = claiming(11, 7, 0, 1);
        let mut c = chain(20 * MIN, &[x.clone(), y.clone()]);
        go_to(&mut c, &mut Archive::default(), 3 * N - 1);
        let e = c.r.newest() + steps;
        assert!(c.r.judge(&x, e, &voters(&[0, 1, 3])).is_ok());
        for _ in 1..steps {
            c.idle();
        }
        c.close(&[(0, &[10]), (2, &[]), (3, &[])], &[]);
        assert_eq!((c.r.newest(), c.r.newest() / N), (e, 3));
        assert_eq!(c.state(7), held(&[10]), "{steps}");
        assert!(!c.r.permits(e, &y));
        c.r.book(&count(&x, e, &[0, 1, 3], c.now)).unwrap();
        assert_eq!(c.state(7), State::Spent(pid(10)));
    }
}
