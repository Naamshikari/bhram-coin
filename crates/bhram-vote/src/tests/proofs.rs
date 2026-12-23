//! S7: proofs that come after the vote.

use super::*;
use crate::member::{Ballot, Echo, Member};
use crate::streams::StreamError;

fn later(id: usize, n: usize) -> Arc<Slip> {
    let mut p = payment(&[n], 0, 500, &[]);
    p.proof_later = true;
    Arc::new(Slip::checked(pid(id), p, &[key(0)], false).unwrap())
}
fn bare_vote(who: usize, e: Epoch, time: u64, report: bool, missing: Vec<PaymentId>) -> TrueVote {
    let b = Ballot {
        vote: Vote::new(e, key(who), time, report, &[], &missing),
        heads: Vec::new(),
        bits: Vec::new(),
        packets: Vec::new(),
        parents: Vec::new(),
        missing,
    };
    let v = sim::unsigned(&b).unwrap();
    let msg = bhram_core::Encode::to_bytes(&v.msg());
    let msg = bhram_core::Decode::from_bytes(&msg).unwrap();
    assert_eq!(sim::verify_unsigned(msg, None).as_ref(), Ok(&v));
    v
}
/// Reports of members 0, 1, 2 for `ids`; those in `in_vain` say that the
/// proof of payment 10 is nowhere.
fn close(c: &mut Chain, ids: &[usize], in_vain: &[usize]) -> Record {
    c.now += 10 * MIN;
    let e = c.r.newest() + 1;
    let reports: Vec<Report> = (0..3)
        .map(|m| {
            let none = if in_vain.contains(&m) {
                vec![pid(10)]
            } else {
                vec![]
            };
            // Member 2 packed them at the lowest place.
            let at = (3 - m as u32, key(m));
            Report {
                vote: Arc::new(bare_vote(m, e, c.now, true, none)),
                echoed: ids.iter().map(|i| (pid(*i), at)).collect(),
            }
        })
        .collect();
    let find = |id: &PaymentId| Some(c.slips.get(id).cloned().map_or(Judged::Bad, Judged::Good));
    let p = c.r.plan(&reports, &[], find, &Orders::default()).unwrap();
    let p: Closing = bhram_core::Decode::from_bytes(&bhram_core::Encode::to_bytes(&p)).unwrap();
    c.r.apply(p).unwrap()
}

#[test]
fn late_only_when_a_quorum_asked_in_vain() {
    let mut c = Chain::new(3, &[later(10, 1)]);
    let grace = c.r.times().grace;
    close(&mut c, &[10], &[]);
    assert!(c.r.is_open(&pid(10)));
    assert_eq!((c.r.owing(&bond(2)), c.r.owing(&bond(0))), (1, 0));
    // Before the grace is over it means nothing.
    while c.r.newest() < grace {
        assert!(close(&mut c, &[], &[0, 1, 2]).late.is_empty());
    }
    // Two of three are no quorum; silence is no word.
    assert!(close(&mut c, &[], &[0, 1]).late.is_empty());
    assert!(close(&mut c, &[], &[]).late.is_empty());
    let r = close(&mut c, &[], &[0, 1, 2]);
    assert_eq!(r.late, vec![(pid(10), bond(2))]);
    // Once, and it stays on his account until the proof is there.
    assert!(close(&mut c, &[], &[0, 1, 2]).late.is_empty());
    let bytes = bhram_core::Encode::to_bytes(&c.r);
    let back: Records = bhram_core::Decode::from_bytes(&bytes).unwrap();
    assert_eq!((back.owing(&bond(2)), back.root()), (1, c.r.root()));
    c.r.book_proof(&pid(10));
    assert!(!c.r.is_open(&pid(10)) && c.r.owing(&bond(2)) == 0);
}

#[test]
fn a_proof_may_come_first_and_a_struck_payment_owes_none() {
    let y = slip(11, &[2], 0, 500, &[]);
    let mut c = Chain::new(3, &[later(10, 1), later(12, 2), y.clone()]);
    c.r.book_proof(&pid(10));
    close(&mut c, &[10], &[]);
    assert!(!c.r.is_open(&pid(10)));
    // 12 is only held, and then its note goes to 11.
    c.close(&[(0, &[12]), (1, &[]), (2, &[])], &[]);
    assert!(c.r.is_open(&pid(12)) && c.r.owing(&bond(0)) == 1);
    c.r.book_final(&y).unwrap();
    assert!(!c.r.is_open(&pid(12)) && c.r.owing(&bond(0)) == 0);
}

#[test]
fn a_member_packs_only_with_the_proof_and_says_what_is_missing() {
    let x = later(10, 1);
    let mut c = Chain::new(3, &[x.clone()]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, c.now, 0);
    assert_eq!(m.slip(&c.r, x.clone(), true, true), Ok(Echo::New));
    m.vote(&c.r, c.now);
    assert!(m.take().written()[0].packets.is_empty());
    m.proof(pid(10));
    assert_eq!(m.slip(&c.r, x, true, true), Ok(Echo::Known));
    m.vote(&c.r, c.now);
    assert_eq!(m.take().written()[0].packets.len(), 1);
    // Another member finds none, and says so when it is due.
    close(&mut c, &[10], &[]);
    let mut m = Member::new(key(1));
    let mut said = 0;
    for _ in 0..c.r.times().grace + 2 {
        m.turn(&c.r, c.now, 0);
        m.no_proof(pid(10));
        let due = c.r.is_due(m.epoch().unwrap(), &pid(10));
        m.turn(&c.r, c.now + 10 * MIN, 0);
        let reports = m.take().written();
        assert_eq!(reports[0].missing.len(), usize::from(due));
        said += usize::from(due);
        close(&mut c, &[], &[]);
    }
    assert!(said > 0);
}

#[test]
fn a_bond_with_too_many_open_payments_packs_no_more() {
    let mut c = Chain::new(3, &[later(10, 1), later(11, 2)]);
    let t = Times { room: 3, ..times() };
    let three = list(&[(0, 1), (1, 1), (2, 1)]);
    c.r = Records::genesis(GenesisHash([9; 32]), t, three, RULES, T0);
    assert_eq!(c.r.room(1, &key(2)), Some((bond(2), 1)));
    close(&mut c, &[10, 11], &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, c.now, 0);
    let mut ask = |who: usize| {
        let mut packer = Member::new(key(who));
        packer.turn(&c.r, c.now, 0);
        packer
            .slip(&c.r, slip(20 + who, &[20 + who], 0, 100, &[]), true, true)
            .unwrap();
        packer.vote(&c.r, c.now);
        let b = packer.take().written().pop().unwrap();
        m.packets(&c.r, &sim::unsigned(&b).unwrap(), &b.packets)
            .map(|ids| ids.len())
    };
    assert_eq!(ask(1), Ok(1));
    assert_eq!(ask(2), Err(StreamError::NoRoom { packer: key(2) }));
}
