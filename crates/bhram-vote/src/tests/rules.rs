//! The rules one by one, where `planted` does not have them already.

use super::*;
use crate::bits::{Bits, Run};
use crate::count::Evidence;
use crate::counter::{AddError, Counter};
use crate::keeper::{KeepError, Keeper, KeeperEntry};
use crate::list::{Change, ListError};
use crate::member::{Ballot, Disk, Echo, LogEntry, Member, Refused};
use crate::records::{BookError, Refusal, Rule};
use crate::streams::{Got, StreamError};
use crate::vote::{Head, Packet, SignedHead, VoteMsg, MAX_PACKETS, ROOM};
use crate::wallet::{Purse, PurseEntry, PurseError};
use bhram_core::{Decode, Encode};
use proptest::prelude::*;

const ALL: &[(usize, &[usize])] = &[(0, &[]), (1, &[]), (2, &[]), (3, &[])];

fn open(c: &Chain, i: usize) -> Member {
    let mut m = Member::new(key(i));
    assert!(m.turn(&c.r, c.now, 0));
    let _ = m.take();
    m
}
fn ballot(m: &mut Member, c: &Chain, now: u64) -> Ballot {
    assert!(m.vote(&c.r, now));
    m.take().written().pop().unwrap()
}
fn no_shelf(_: &OwnerCommit, _: &OwnerCommit) -> Vec<Arc<Packet>> {
    Vec::new()
}
/// Adds a vote; every packer has signed what it names.
fn add(
    counter: &mut Counter,
    r: &Records,
    v: Arc<TrueVote>,
    packets: &[Arc<Packet>],
    has_slip: impl Fn(&PaymentId) -> bool,
) -> Result<Vec<PaymentId>, AddError> {
    let e = v.vote().epoch;
    let proofs: Vec<SignedHead> = v.heads().iter().map(|h| sim::signed_head(e, h)).collect();
    let got = Got {
        packets,
        proofs: &proofs,
        shelf: &no_shelf,
    };
    counter.add(r, v, got, has_slip)
}
fn vote(b: &Ballot) -> Arc<TrueVote> {
    Arc::new(sim::unsigned(b).unwrap())
}

#[test]
fn w1_one_payment_per_note_and_version() {
    let (x, y) = (slip(10, &[1], 0, 100, &[]), slip(11, &[1], 0, 100, &[]));
    let mut p = Purse::new();
    let step = p.pay(x.clone(), vec![1, 2]).unwrap();
    let entry = PurseEntry::from_bytes(&step.write().to_bytes()).unwrap();
    assert_eq!(step.written(), vec![1, 2]);
    // After a crash: the same bytes, and never a rival.
    let mut p = Purse::restore([entry]);
    assert_eq!(p.again().collect::<Vec<_>>(), vec![&[1u8, 2][..]]);
    assert_eq!(p.pay(x.clone(), vec![9]).unwrap().written(), vec![1, 2]);
    let spend = y.payment().spends[0];
    let no = PurseError::SignedAlready { spend, by: pid(10) };
    assert_eq!(p.pay(y.clone(), vec![3]), Err(no));
    // Another version is another note.
    assert!(p.pay(slip(12, &[1], 1, 100, &[]), vec![4]).is_ok());
    // From the 24 words: what the members say.
    let mut q = Purse::new();
    q.learn(spend, pid(10));
    assert_eq!(q.pay(y, vec![3]), Err(no));
    assert!(q.pay(x, vec![1]).is_ok());
}

#[test]
fn p4_a_count_is_kept_until_a_record_books_it() {
    let x = slip(10, &[1], 0, 100, &[]);
    let mut c = Chain::new(4, &[x.clone(), slip(11, &[1], 0, 100, &[])]);
    let mut p = Purse::new();
    let step = p.paid(x.clone(), 1, vec![5], 0).unwrap();
    let mut p = Purse::restore([PurseEntry::from_bytes(&step.write().to_bytes()).unwrap()]);
    // Nothing to show until a record shows a quarrel, or three have come
    // and none has booked it.
    let mut calm = Chain::new(4, &[]);
    for n in 1..=4 {
        calm.idle();
        assert_eq!(p.to_show(&calm.r).count(), usize::from(n == 4));
    }
    c.close(&[(0, &[10]), (1, &[11]), (3, &[])], &[]);
    assert!(p.settle(&c.r).is_empty());
    assert_eq!(p.to_show(&c.r).collect::<Vec<_>>(), vec![&[5u8][..]]);
    c.r.book(&count(&x, 1, &[0, 1, 2], T0)).unwrap();
    assert_eq!(p.settle(&c.r), vec![pid(10)]);
    assert_eq!(p.to_show(&c.r).count(), 0);
}

fn long_id(n: u32) -> PaymentId {
    let mut id = [0xEE; 32];
    id[..4].copy_from_slice(&n.to_be_bytes());
    PaymentId(Hash32(id))
}
/// Packets of member `who` in epoch 1 with these ids, `size` in each.
fn packets_of(who: usize, ids: &[PaymentId], size: usize) -> Vec<Arc<Packet>> {
    let packet = |(n, ids): (usize, &[PaymentId])| {
        Arc::new(Packet {
            epoch: 1,
            packer: key(who),
            number: n as u32,
            first: (n * size) as u32,
            ids: ids.to_vec(),
        })
    };
    ids.chunks(size).enumerate().map(packet).collect()
}

/// Found by the Lean worker: a crook sends each member another stream of
/// junk. All name it, and everybody has to be able to read all reports.
#[test]
fn a_stream_for_each_member_does_not_stop_the_records() {
    for junk in [257, ROOM as u32] {
        let mut c = Chain::new(4, &[]);
        let mut counter = Counter::new();
        let mut reports = Vec::new();
        for i in 0..3u32 {
            let mut m = open(&c, i as usize);
            let ids: Vec<PaymentId> = (0..junk).map(|n| long_id(n + (i << 16))).collect();
            let s = packets_of(3, &ids, 256);
            let v = vote_for(3, T0, std::slice::from_ref(&s), &[]);
            m.packets(&c.r, &v, &s).unwrap();
            m.turn(&c.r, T0 + 10 * MIN, 0);
            let b = m.take().written().remove(0);
            assert!(b.vote.report);
            let v = VoteMsg::from_bytes(&vote(&b).msg().to_bytes()).unwrap();
            let v = Arc::new(sim::verify_unsigned(v, None).unwrap());
            add(&mut counter, &c.r, v.clone(), &s, |_| false).unwrap();
            reports.push(
                counter
                    .streams(1)
                    .unwrap()
                    .resolve(v, &|_: &OwnerCommit, _: &OwnerCommit| s.clone())
                    .unwrap(),
            );
        }
        let p = c.r.plan(&reports, &[], |_| None, &Orders::default());
        c.r.apply(p.unwrap()).unwrap();
        assert_eq!(c.r.newest(), 1);
    }
}

/// Crooked voters name other streams of junk for each packer. With 33 of
/// them that filled 2 GB. Without the packer's signature nobody takes
/// them, and with it they are read once and forgotten.
#[test]
fn second_streams_do_not_fill_the_memory() {
    const PACKERS: usize = 10;
    let c = Chain::new(100, &[]);
    let mut counter = Counter::new();
    for voter in 96..100 {
        let mut junk: Vec<Vec<Arc<Packet>>> = Vec::new();
        for p in 0..PACKERS {
            let first = (voter * PACKERS + p) as u32 * ROOM as u32;
            let ids: Vec<PaymentId> = (first..first + ROOM as u32).map(long_id).collect();
            junk.push(packets_of(p, &ids, 256));
        }
        let mut b = ballot_for(voter, 1, T0, false, &junk, &[]);
        for (h, bits) in b.heads.iter_mut().zip(&mut b.bits) {
            bits.set(0..ROOM as u32, |_| true);
            h.open = bits.root();
        }
        b.vote = Vote::new(1, key(voter), T0, false, &b.heads, &[]);
        let v = VoteMsg::from_bytes(&vote(&b).msg().to_bytes()).unwrap();
        let v = Arc::new(sim::verify_unsigned(v, None).unwrap());
        let packets = junk.concat();
        let got = Got {
            packets: &packets,
            proofs: &[],
            shelf: &no_shelf,
        };
        let no = AddError::Stream(StreamError::NoProof { packer: key(0) });
        assert_eq!(counter.add(&c.r, v.clone(), got, |_| false), Err(no));
        add(&mut counter, &c.r, v.clone(), &packets, |_| false).unwrap();
        // Only the first stream of each packer stays.
        let s = counter.streams(1).unwrap();
        assert_eq!(s.held(), PACKERS * ROOM);
        assert_eq!(s.is_second(&key(0), &key(voter)), voter > 96);
        // Whoever has the packets can read his report again.
        let shelf = |_: &OwnerCommit, p: &OwnerCommit| {
            let own = packets.iter().filter(|q| q.packer == *p);
            own.cloned().collect::<Vec<_>>()
        };
        assert!(s.resolve(v, &shelf).unwrap().echoed().next().is_none());
    }
}

/// Members 0 and 1 each get another stream of the crooked packer 3; the
/// first `n` ids are the same.
fn two_streams(c: &Chain, n: usize) -> [(Member, Vec<Arc<Packet>>, Arc<TrueVote>); 2] {
    [0, 1].map(|i| {
        let mut ids: Vec<usize> = (100..100 + n).collect();
        ids.push(20 + i);
        let ids: Vec<PaymentId> = ids.iter().map(|i| pid(*i)).collect();
        let s = packets_of(3, &ids, 1);
        let v = vote_for(3, T0, std::slice::from_ref(&s), &[]);
        let mut m = open(c, i);
        m.packets(&c.r, &v, &s).unwrap();
        for id in &ids {
            let n = id.0 .0[0] as usize;
            m.slip(&c.r, slip(n, &[n], 0, 100, &[]), true, false)
                .unwrap();
        }
        (m, s, v)
    })
}

#[test]
fn a_second_stream_is_read_and_goes_on() {
    let c = Chain::new(4, &[]);
    let mut counter = Counter::new();
    let [(mut a, s, _), (mut b, t, _)] = two_streams(&c, 2);
    let one = vote(&ballot(&mut a, &c, T0));
    assert!(add(&mut counter, &c.r, one, &s, |_| true)
        .unwrap()
        .is_empty());
    let two = vote(&ballot(&mut b, &c, T0));
    // Two of four have the common beginning; the voter shows the proof.
    let proof = b.streams(1).unwrap().proof(&key(3)).unwrap();
    let proof = crate::vote::StreamProof::from_bytes(&proof.to_bytes()).unwrap();
    let proofs = [sim::verify_proof(&proof).unwrap()];
    let shelf = |_: &OwnerCommit, _: &OwnerCommit| t.clone();
    let got = Got {
        packets: &t,
        proofs: &proofs,
        shelf: &no_shelf,
    };
    // He echoes payments whose slips we lack: he has them.
    let no = AddError::Stream(StreamError::NoRoom { packer: key(3) });
    let lacks = |id: &PaymentId| *id != pid(21);
    assert_eq!(counter.add(&c.r, two.clone(), got, lacks), Err(no));
    counter.add(&c.r, two.clone(), got, |_| true).unwrap();
    assert_eq!(counter.weights(1, &pid(100)), (2, 0));
    assert_eq!(counter.weights(1, &pid(21)), (1, 0));
    let r = counter.streams(1).unwrap().resolve(two.clone(), &shelf);
    assert_eq!(r.unwrap().echoed().count(), 3);
    assert!(counter.streams(1).unwrap().resolve(two, &no_shelf).is_err());
    // The packer goes on with that stream: old packets from the shelf.
    let more = packets_of(3, &[pid(100), pid(101), pid(21), pid(22)], 1);
    let v = vote_for(3, T0, std::slice::from_ref(&more), &[]);
    b.packets(&c.r, &v, &more).unwrap();
    let next = ballot(&mut b, &c, T0 + 1);
    let proofs = [sim::signed_head(1, &next.heads[0])];
    let got = |packets| Got {
        packets,
        proofs: &proofs,
        shelf: &shelf,
    };
    assert!(counter
        .add(&c.r, vote(&next), got(&more[3..]), |_| true)
        .is_ok());
    // Taking back an echo is seen in a second stream too.
    let mut back = next.clone();
    back.bits[0].set([0], |_| true);
    back.heads[0].open = back.bits[0].root();
    back.vote = Vote::new(1, key(1), T0 + 2, false, &back.heads, &[]);
    assert!(matches!(
        counter.add(&c.r, vote(&back), got(&more), |_| true),
        Err(AddError::Backwards { .. })
    ));
}

/// A count that is handed over is read by everybody, whatever stream of
/// the crooked packer he saw first: each opening goes up to the signed
/// vote. Otherwise a payee could be paid from the first stream, and every
/// maker of a block who knows the second would refuse to book it.
#[test]
fn a_count_does_not_depend_on_the_stream_we_saw_first() {
    let mut c = Chain::new(4, &[]);
    let x = slip(10, &[1], 0, 100, &[]);
    let (s, t) = (stream(3, 1, &[&[10]]), stream(3, 1, &[&[11]]));
    let mut payee = Counter::new();
    for i in [0, 1, 3] {
        let v = vote_for(i, T0, std::slice::from_ref(&s), &[]);
        add(&mut payee, &c.r, v, &s, |_| true).unwrap();
    }
    let n = payee.count(&c.r, std::slice::from_ref(&x), 1).unwrap();
    // The maker saw the other one, and has it from member 2.
    let mut maker = Counter::new();
    let v = vote_for(2, T0, std::slice::from_ref(&t), &[]);
    add(&mut maker, &c.r, v, &t, |_| true).unwrap();
    let opened = sim::open_unsigned(&n, |_| Some(x.clone()), &c.r).unwrap();
    c.r.book(&opened[0]).unwrap();
    assert_eq!(c.state(1), State::Spent(pid(10)));
}

/// G4, and what an honest member does then: his echoes also stand in his
/// own stream, which everybody can read.
#[test]
fn who_signs_two_streams_is_caught() {
    let c = Chain::new(4, &[]);
    let [(mut a, s, v), (b, t, w)] = two_streams(&c, 2);
    let (p, q) = (v.stream_proof().unwrap(), w.stream_proof().unwrap());
    let e = Evidence::two_streams((&p, &s), (&q, &t)).unwrap();
    let e = Evidence::from_bytes(&e.to_bytes()).unwrap();
    assert_eq!(e.member(), key(3));
    let ok = |_: &crate::vote::SignedVote| Ok(());
    assert_eq!(e.verify_with(&c.r, |_| None, ok), Ok((key(3), 1)));
    // Nobody is caught by going on.
    let part = vote_for(3, T0, &[s[..2].to_vec()], &[])
        .stream_proof()
        .unwrap();
    assert!(Evidence::two_streams((&part, &s[..2]), (&p, &s)).is_none());
    // A member who sees it finds out by himself.
    let fork = StreamError::Fork { packer: key(3) };
    assert_eq!(a.packets(&c.r, &w, &t), Err(fork));
    let more = packets_of(3, &[pid(100), pid(101), pid(20), pid(22)], 1);
    let v = vote_for(3, T0, std::slice::from_ref(&more), &[]);
    assert_eq!(a.packets(&c.r, &v, &more), Err(fork));
    let x = ballot(&mut a, &c, T0);
    assert_eq!(x.heads.len(), 2);
    let mine: Vec<PaymentId> = x.packets.iter().flat_map(|p| p.ids.clone()).collect();
    assert_eq!(mine.len(), 3);
    drop(b);
}

/// The packer's signature is on the disk before a vote names his stream.
#[test]
fn after_a_stop_a_member_still_shows_the_signature() {
    let c = Chain::new(4, &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    let s = stream(3, 1, &[&[10], &[11]]);
    let v = vote_for(3, T0, std::slice::from_ref(&s), &[]);
    m.packets(&c.r, &v, &s).unwrap();
    let log: Vec<LogEntry> = m.take().write().to_vec();
    let at = |e: &LogEntry| matches!(e, LogEntry::Proof(_));
    assert!(at(log.last().unwrap()));
    for whole in [true, false] {
        // Without the last entry the packets are not proved: gone.
        let n = log.len() - usize::from(!whole);
        let log = log[..n]
            .iter()
            .map(|e| LogEntry::from_bytes(&e.to_bytes()).unwrap());
        let mut m = Member::restore(key(0), log, Disk::Newest, &c.r);
        let b = ballot(&mut m, &c, T0 + 1);
        assert_eq!(b.heads.len(), usize::from(whole));
        let p = m.streams(1).unwrap().proof(&key(3));
        assert_eq!(p.is_some(), whole);
        if !whole {
            assert_eq!(m.packets(&c.r, &v, &s).unwrap().len(), 2);
        }
    }
}

/// Found by the author of the vote rules: an owner signs another payment
/// of each of many notes for every member. Then the streams of all honest
/// packers are full of what others cannot echo, and nobody takes them any
/// more. An honest payment has to get through all the same.
#[test]
fn real_rivals_in_honest_streams_do_not_stop_a_payment() {
    let c = Chain::new(4, &[]);
    let mut counter = Counter::new();
    let all = ROOM as u32 + 1;
    let paying = |id: PaymentId, note: u32| {
        let mut p = payment(&[1], 0, 100, &[]);
        p.spends[0].note = NoteKey(long_id(note).0);
        Arc::new(Slip::checked(id, p, &[key(0)], false).unwrap())
    };
    let good = slip(10, &[1], 0, 100, &[]);
    let mut members: Vec<Member> = (0..3).map(|i| open(&c, i)).collect();
    let mut sent = Vec::new();
    for (i, m) in members.iter_mut().enumerate() {
        for n in 0..all {
            let mine = paying(long_id(n + ((i as u32 + 1) << 20)), n);
            m.slip(&c.r, mine, true, true).unwrap();
        }
        // The honest payment reaches one packer only, after the others.
        if i == 0 {
            m.slip(&c.r, good.clone(), true, true).unwrap();
        }
        let b = ballot(m, &c, T0);
        sent.push((vote(&b), b.packets));
    }
    for i in 0..3 {
        for (j, (v, packets)) in sent.iter().enumerate().filter(|(j, _)| *j != i) {
            let no = StreamError::NoRoom { packer: key(j) };
            assert_eq!(members[i].packets(&c.r, v, packets), Err(no));
            // He gets the slips: only one of them is any good to him.
            let ids = members[i].unknown(packets);
            assert_eq!(ids.contains(&pid(10)), j == 0);
            if j == 0 {
                members[i].slip(&c.r, good.clone(), true, false).unwrap();
            }
        }
    }
    let mut full = Vec::new();
    for t in [0, crate::member::PACK_AFTER_MS] {
        for m in &mut members {
            let b = ballot(m, &c, T0 + 1 + t);
            let mut packets = b.packets.clone();
            packets.extend(m.streams(1).unwrap().packets(m.key()).iter().cloned());
            full.extend(add(&mut counter, &c.r, vote(&b), &packets, |_| true).unwrap());
        }
    }
    assert_eq!(full, vec![pid(10)]);
    assert!(counter.count(&c.r, &[good], 1).is_ok());
}

/// Found by the Lean worker: one note signed again and again gives valid
/// slips for nothing. They are no delivery: his packer has little room in
/// the next epoch.
#[test]
fn rivals_of_one_note_do_not_make_room() {
    let c = Chain::new(4, &[]);
    let mut m = open(&c, 0);
    let ids: Vec<PaymentId> = (0..9 * 256).map(long_id).collect();
    let s = packets_of(3, &ids, 256);
    let part = |n: usize| vote_for(3, T0, &[s[..n].to_vec()], &[]);
    let new = m.packets(&c.r, &part(8), &s[..8]).unwrap();
    assert_eq!(new.len(), ROOM);
    for id in &ids[..ROOM] {
        let slip = Slip::checked(*id, payment(&[1], 0, 100, &[]), &[key(0)], false).unwrap();
        let _ = m.slip(&c.r, Arc::new(slip), true, false);
    }
    let no = StreamError::NoRoom { packer: key(3) };
    assert_eq!(m.packets(&c.r, &part(9), &s), Err(no));
    m.turn(&c.r, T0 + 10 * MIN, 0);
    let next: Vec<Arc<Packet>> = s[..2]
        .iter()
        .map(|p| {
            Arc::new(Packet {
                epoch: 2,
                ..(**p).clone()
            })
        })
        .collect();
    let v = vote(&ballot_for(
        3,
        2,
        T0,
        false,
        std::slice::from_ref(&next),
        &[],
    ));
    assert_eq!(m.packets(&c.r, &v, &next), Err(no));
}

/// Slips he keeps are no junk, but he has not echoed them either: together
/// they stay below the number that others accept in his vote.
#[test]
fn what_waits_counts_for_the_limit_of_a_vote() {
    let c = Chain::new(4, &[]);
    let mut m = open(&c, 0);
    let ids: Vec<PaymentId> = (0..ROOM as u32 + 4).map(long_id).collect();
    let s = packets_of(3, &ids, 4);
    let part = |n: usize| vote_for(3, T0, &[s[..n].to_vec()], &[]);
    m.packets(&c.r, &part(ROOM / 4), &s[..ROOM / 4]).unwrap();
    // Built on a payment that nobody has seen.
    for (n, id) in ids[..8].iter().enumerate() {
        let p = payment(&[n + 1], 0, 100, &[99]);
        let slip = Slip::checked(*id, p, &[key(0)], false).unwrap();
        let no = Err(Refused::Parent(pid(99)));
        assert_eq!(m.slip(&c.r, Arc::new(slip), false, false), no);
    }
    let no = StreamError::NoRoom { packer: key(3) };
    assert_eq!(m.packets(&c.r, &part(ROOM / 4 + 1), &s), Err(no));
    let v = vote(&ballot(&mut m, &c, T0));
    let v = VoteMsg::from_bytes(&v.msg().to_bytes()).unwrap();
    assert!(sim::verify_unsigned(v, None).is_ok());
}

/// A held payment can be booked as long as it is held, and so its parent
/// has to stay known.
#[test]
fn the_parent_of_a_held_payment_is_not_forgotten() {
    let (x, y) = (slip(10, &[1], 0, 100, &[]), slip(11, &[2], 0, 2_000, &[10]));
    let mut c = Chain::new(4, &[x, y.clone()]);
    c.close(&[(0, &[10]), (1, &[10]), (2, &[10])], &[]);
    while c.r.newest() < 999 {
        c.idle();
    }
    c.close(&[(0, &[11]), (1, &[]), (3, &[])], &[]);
    while c.r.newest() < 2_500 {
        c.idle();
    }
    assert_eq!(c.state(2), held(&[11]));
    c.r.book(&count(&y, 1_000, &[0, 1, 2], T0)).unwrap();
    assert_eq!(c.state(2), State::Spent(pid(11)));
}

/// Found by the Lean worker: the backup key pays also while its owner is
/// being recovered. So such a payment is no quarrel by itself: it could
/// become final in the last days of its week.
#[test]
fn a_payment_by_the_backup_key_is_not_over_in_a_recovery() {
    for by_backup in [true, false] {
        let slip = Slip::checked(pid(10), payment(&[1], 0, 900, &[]), &[key(0)], by_backup);
        let x = Arc::new(slip.unwrap());
        let mut c = Chain::new(4, &[x.clone()]);
        let bars = Bars {
            owners: BTreeSet::from([key(0)]),
            all: false,
        };
        let orders = Orders {
            bars: Some(bars),
            ..Orders::default()
        };
        c.close_with(&[(0, &[10]), (1, &[]), (2, &[])], &[], &orders);
        for _ in 0..12 {
            c.now += 24 * 60 * MIN;
            c.idle();
        }
        assert!(!c.r.in_quarrel(&x));
        assert_eq!(
            c.state(1),
            if by_backup {
                held(&[10])
            } else {
                State::Nothing
            }
        );
        assert_eq!(c.r.permits(c.r.newest(), &x), by_backup);
    }
}

/// The packer gets along with his packets however long the epoch lasts,
/// and loses no payment.
#[test]
fn a_packer_never_runs_out_of_packets() {
    let until = |passed| crate::vote::packets_until(passed, 10 * MIN);
    let mut last = 0;
    for t in (0..500)
        .map(|n| n * MIN)
        .chain([1 << 40, 1 << 62, u64::MAX])
    {
        assert!(until(t) >= last && until(t) < MAX_PACKETS, "{t}");
        last = until(t);
    }
    assert!((until(10 * MIN), until(20 * MIN)) == (3_072, 3_584));
    let c = Chain::new(4, &[]);
    let mut m = open(&c, 0);
    let packed = |m: &Member| -> usize {
        let s = m.streams(1).unwrap().packets(&key(0));
        s.iter().map(|p| p.ids.len()).sum()
    };
    for n in 0..100u32 {
        let mut p = payment(&[1], 0, 100, &[]);
        p.spends[0].note = NoteKey(long_id(n).0);
        let slip = Slip::checked(long_id(n), p, &[key(0)], false).unwrap();
        m.slip(&c.r, Arc::new(slip), true, true).unwrap();
        assert!(m.vote(&c.r, T0));
    }
    assert_eq!(packed(&m), 64);
    assert_eq!(m.streams(1).unwrap().packets(&key(0)).len(), 64);
    // After a stop the same, and later all of them.
    let log: Vec<LogEntry> = m.take().write().to_vec();
    let mut open = vec![LogEntry::Open {
        epoch: 1,
        since: T0,
    }];
    open.extend(log);
    let mut m = Member::restore(key(0), open, Disk::Newest, &c.r);
    assert!(m.vote(&c.r, T0 + MIN));
    assert_eq!(packed(&m), 100);
}

/// P4: three members store the count, the payee sleeps, a rival comes up,
/// and a keeper shows it.
#[test]
fn p4_a_keeper_shows_the_count_of_a_sleeping_payee() {
    let c0 = Chain::new(4, &[]);
    let (x, y) = (slip(10, &[1], 0, 100, &[]), slip(11, &[1], 0, 100, &[]));
    let s = stream(0, 1, &[&[10, 11]]);
    let mut counter = Counter::new();
    for i in 0..3 {
        let v = vote_for(i, T0, std::slice::from_ref(&s), &[11]);
        add(&mut counter, &c0.r, v, &s, |_| true).unwrap();
    }
    let n = counter.count(&c0.r, std::slice::from_ref(&x), 1).unwrap();
    let find = |_: &PaymentId| Some(x.clone());
    let opened = sim::open_unsigned(&n, find, &c0.r).unwrap();
    let mut p = Purse::new();
    let bytes = p.paid(x.clone(), 1, n.to_bytes(), 4).unwrap().written();
    let sender = Hash32([5; 32]);
    let mut keeper = Keeper::new();
    let step = keeper.keep(&c0.r, sender, &n, &opened).unwrap();
    // Nobody says "kept" before it is on the disk.
    let again = keeper.keep(&c0.r, sender, &n, &opened);
    assert_eq!(again.unwrap_err(), KeepError::OnItsWay);
    assert_eq!(keeper.written(step.clone()), vec![pid(10)]);
    let again = keeper.keep(&c0.r, sender, &n, &opened);
    assert_eq!(again.unwrap_err(), KeepError::NothingNew);
    let mut keeper = Keeper::restore([KeeperEntry::from_bytes(&step.write().to_bytes()).unwrap()]);
    let again = keeper.keep(&c0.r, sender, &n, &opened);
    assert_eq!(again.unwrap_err(), KeepError::NothingNew);
    for i in 0..4 {
        assert_eq!(p.to_keep().count(), 1, "{i}");
        p.kept(pid(10), key(i));
    }
    assert_eq!(p.to_keep().count(), 0);
    // The crooks have both payments held.
    let mut c = Chain::new(4, &[x.clone(), y]);
    c.close(&[(0, &[10]), (1, &[]), (3, &[11])], &[]);
    assert!(keeper.settle(&c.r).is_empty());
    let shown: Vec<Vec<u8>> = keeper.to_show(&c.r).map(<[u8]>::to_vec).collect();
    assert_eq!(shown, vec![bytes]);
    let n = crate::count::Count::from_bytes(&shown[0]).unwrap();
    c.r.book(&sim::open_unsigned(&n, find, &c.r).unwrap()[0])
        .unwrap();
    assert_eq!(c.state(1), State::Spent(pid(10)));
    assert_eq!(keeper.settle(&c.r), vec![pid(10)]);
    assert_eq!((keeper.bytes(), keeper.to_show(&c.r).count()), (0, 0));
}

#[test]
fn p4_a_keeper_has_room_for_each_sender_and_takes_only_valid_counts() {
    let mut c = Chain::new(4, &[]);
    let mut keeper = Keeper::new();
    let (a, b) = (Hash32([5; 32]), Hash32([6; 32]));
    // A count of the right size without any use for the paths.
    let sig = sim::no_signature().unwrap();
    let v = Vote::new(1, key(0), T0, false, &[], &[]);
    let signed = crate::vote::SignedVote { vote: v, sig };
    let big = crate::count::Count {
        epoch: 1,
        votes: vec![signed; 1_000],
        payments: vec![],
    };
    let one = |i: usize| [count(&slip(i, &[i], 0, 100, &[]), 1, &[0, 1, 2], T0)];
    let few = [count(&slip(9, &[9], 0, 100, &[]), 1, &[0, 1], T0)];
    let no = KeepError::Count(Refusal::NoQuorum);
    assert_eq!(keeper.keep(&c.r, a, &big, &few).unwrap_err(), no);
    let size = big.to_bytes().len();
    let fit = crate::keeper::MAX_PER_SENDER / size;
    for i in 0..fit {
        let _ = keeper.keep(&c.r, a, &big, &one(10 + i)).unwrap();
    }
    assert_eq!(
        keeper.keep(&c.r, a, &big, &one(50)).unwrap_err(),
        KeepError::Full
    );
    let _ = keeper.keep(&c.r, b, &big, &one(50)).unwrap();
    assert_eq!(keeper.bytes(), (fit + 1) * size);
    // Booked: the room is free again.
    c.r.book(&one(10)[0]).unwrap();
    assert_eq!(keeper.settle(&c.r), vec![pid(10)]);
    let _ = keeper.keep(&c.r, a, &big, &one(51)).unwrap();
}

/// P4: nobody showed the count, the week is over and the note is free.
/// Then the count is worth nothing, and the keeper forgets it.
#[test]
fn p4_a_keeper_forgets_after_the_week() {
    let (x, y) = (slip(10, &[1], 0, 900, &[]), slip(11, &[1], 0, 900, &[]));
    let mut c = Chain::new(4, &[x.clone(), y]);
    let mut keeper = Keeper::new();
    let empty = crate::count::Count {
        epoch: 1,
        votes: vec![],
        payments: vec![],
    };
    let o = [count(&x, 1, &[0, 1, 2], T0)];
    let _ = keeper.keep(&c.r, Hash32([5; 32]), &empty, &o).unwrap();
    c.close(&[(0, &[10]), (1, &[]), (3, &[11])], &[]);
    loop {
        assert_eq!(keeper.to_show(&c.r).count(), 1);
        c.now += 24 * 60 * MIN;
        let r = c.idle();
        if !r.freed.is_empty() {
            break;
        }
        assert!(keeper.settle(&c.r).is_empty());
    }
    assert_eq!(keeper.settle(&c.r), vec![pid(10)]);
    assert_eq!(keeper.to_show(&c.r).count(), 0);
}

/// The limit that keeps every vote readable holds in the streams.
#[test]
fn a_stream_has_no_more_packets_than_the_limit() {
    let mut s = crate::streams::Streams::new(1);
    let packet = |n: usize| {
        let mut id = [0xEE; 32];
        id[..8].copy_from_slice(&(n as u64).to_le_bytes());
        Arc::new(Packet {
            epoch: 1,
            packer: key(0),
            number: n as u32,
            first: n as u32,
            ids: vec![PaymentId(Hash32(id))],
        })
    };
    assert!((0..MAX_PACKETS).all(|n| s.push(packet(n))));
    assert!(!s.push(packet(MAX_PACKETS)));
}

#[test]
fn m1_first_payment_wins_and_is_logged_first() {
    let c = Chain::new(4, &[]);
    let mut m = open(&c, 0);
    let (x, y) = (slip(10, &[1, 2], 0, 100, &[]), slip(11, &[2], 0, 100, &[]));
    assert_eq!(m.slip(&c.r, x.clone(), true, true), Ok(Echo::New));
    assert_eq!(m.slip(&c.r, x, true, true), Ok(Echo::Known));
    assert_eq!(m.slip(&c.r, y, true, true), Err(Refused::Rival(pid(10))));
    m.vote(&c.r, T0);
    let step = m.take();
    // Echo, packet and how far the vote goes: all of it to disk first.
    assert_eq!(step.write().len(), 3);
    let b = step.written().pop().unwrap();
    let mut counter = Counter::new();
    add(&mut counter, &c.r, vote(&b), &b.packets, |_| true).unwrap();
    assert_eq!(counter.weights(1, &pid(10)), (1, 0));
    assert_eq!(counter.weights(1, &pid(11)), (0, 0));
}

#[test]
fn limits_of_a_payment() {
    let c = Chain::new(4, &[]);
    let mut m = open(&c, 0);
    let long = 2 + c.r.times().max_life_epochs;
    let mut t = |s| m.slip(&c.r, s, true, false);
    assert_eq!(t(slip(1, &[1], 0, 0, &[])), Err(Refused::RanOut));
    assert_eq!(t(slip(2, &[2], 0, long, &[])), Err(Refused::TooLong));
    assert_eq!(t(slip(3, &[3], 1, 9, &[])), Err(Refused::NotPermitted));
    let mut p = payment(&[4], 0, 9, &[]);
    p.rules = Hash32([8; 32]);
    let other = Slip::checked(pid(4), p, &[key(0)], false).unwrap();
    assert_eq!(t(Arc::new(other)), Err(Refused::Rules));
    // In the payment's last epoch it still counts, and not after it.
    let x = slip(5, &[5], 0, 1, &[]);
    assert!(c.r.judge(&x, 1, &voters(&[0, 1, 2])).is_ok());
    assert_eq!(c.r.judge(&x, 2, &voters(&[0, 1, 2])), Err(Refusal::RanOut));
}

#[test]
fn p1_c1_c3_and_the_two_thirds() {
    let x = slip(10, &[1], 0, 100, &[]);
    let mut c = Chain::new(3, &[x.clone()]);
    // Exactly two thirds are not enough.
    assert_eq!(c.r.judge(&x, 1, &voters(&[0, 1])), Err(Refusal::NoQuorum));
    assert_eq!(c.r.judge(&x, 1, &voters(&[0, 1, 2])), Ok(Rule::C1));
    // Epoch 2 without record 1: C3. With it: C1. Epoch 3: no list yet.
    assert_eq!(c.r.judge(&x, 2, &voters(&[0, 1, 2])), Ok(Rule::C3));
    assert_eq!(c.r.judge(&x, 3, &voters(&[0, 1, 2])), Err(Refusal::NoEpoch));
    c.close(&[(0, &[]), (1, &[]), (2, &[])], &[]);
    assert_eq!(c.r.judge(&x, 2, &voters(&[0, 1, 2])), Ok(Rule::C1));
    // Strangers weigh nothing.
    assert_eq!(
        c.r.judge(&x, 2, &voters(&[0, 1, 9])),
        Err(Refusal::NoQuorum)
    );
}

#[test]
fn s2_a_quorum_of_reports_is_a_count() {
    let (x, d) = (slip(10, &[1], 0, 100, &[]), slip(9, &[2], 0, 100, &[10]));
    let mut c = Chain::new(4, &[x, d]);
    let r = c.close(&[(0, &[10, 9]), (1, &[10, 9]), (2, &[10, 9])], &[]);
    assert_eq!(r.spent, vec![pid(9), pid(10)]);
    assert_eq!(c.state(1), State::Spent(pid(10)));
    assert_eq!(c.state(2), State::Spent(pid(9)));
}

/// Found by the Lean worker: with half of the members late, epoch 1 got
/// too few reports, and no record ever came.
#[test]
fn late_starters_do_not_stop_the_network() {
    let c = Chain::new(4, &[]);
    let mut counter = Counter::new();
    let mut early = open(&c, 0);
    early.turn(&c.r, T0 + 10 * MIN, 0);
    let mut reports = early.take().written();
    // The early one and the crook vote in epoch 2 already.
    let b = ballot(&mut early, &c, T0 + 10 * MIN);
    add(&mut counter, &c.r, vote(&b), &[], |_| true).unwrap();
    let b = ballot_for(3, 2, T0, false, &[], &[]);
    add(&mut counter, &c.r, vote(&b), &[], |_| true).unwrap();
    let front = counter.front(&c.r);
    assert_eq!(front, 2);
    for i in 1..3 {
        let mut m = Member::new(key(i));
        assert!(m.turn(&c.r, T0 + 11 * MIN, front));
        assert_eq!(m.epoch(), Some(1));
        assert!(m.turn(&c.r, T0 + 11 * MIN, front));
        assert_eq!(m.epoch(), Some(2));
        reports.extend(m.take().written());
    }
    assert!(reports.iter().all(|r| r.vote.report && r.vote.epoch == 1));
    assert_eq!(reports.len(), 3);
}

/// Found by the Lean worker: crooks who pack one payment in each packet
/// made the whole vote of every honest member too long to be read.
#[test]
fn a_whole_vote_can_always_be_read() {
    // The longest: every one stands alone, and just not raw.
    let ones = |n: u32| {
        let mut b = Bits::default();
        b.set((0..n).map(|i| i * 71), |_| true);
        b
    };
    let (worst, too_much) = (ones(ROOM as u32), ones(ROOM as u32 + 1));
    let whole = |bits: &Bits, streams: usize| {
        let heads: Vec<Head> = (0..streams)
            .map(|i| Head {
                packer: key(i),
                count: MAX_PACKETS as u32,
                root: Hash32::ZERO,
                open: bits.root(),
            })
            .collect();
        vote(&Ballot {
            vote: Vote::new(1, key(0), T0, true, &heads, &[]),
            bits: vec![bits.clone(); heads.len()],
            heads,
            packets: Vec::new(),
            parents: Vec::new(),
            missing: Vec::new(),
        })
    };
    let (two, v) = (whole(&worst, 2).msg().to_bytes(), whole(&worst, 3));
    let bytes = v.msg().to_bytes();
    // With as many streams as two lists of 100 can have, and once more
    // for changes since a vote with other ones.
    let one = bytes.len() - two.len();
    assert!(bytes.len() + 397 * one <= VoteMsg::MAX_BYTES, "{one}");
    std::println!("longest whole vote: {} bytes", bytes.len() + 197 * one);
    let msg = VoteMsg::from_bytes(&bytes).unwrap();
    assert_eq!(&sim::verify_unsigned(msg, None).unwrap(), &*v);
    // More is nobody's honest vote.
    assert!(sim::verify_unsigned(whole(&too_much, 1).msg(), None).is_err());
}

/// Who has no seat yet begins with the epoch in which he has one.
#[test]
fn a_newcomer_begins_where_he_has_a_seat() {
    let mut c = Chain::new(4, &[]);
    let new = Seat {
        bond: bond(7),
        vote_key: key(7),
        weight: 1,
    };
    let orders = Orders {
        changes: vec![Change::Join(new)],
        ..Orders::default()
    };
    c.close_with(ALL, &[], &orders);
    let mut m = Member::new(key(7));
    assert!(!m.turn(&c.r, c.now, 2));
    assert!(m.turn(&c.r, c.now, 3));
    assert_eq!(m.epoch(), Some(3));
}

/// W1: a payment that nobody ever saw does not lock the note for ever.
#[test]
fn a_payment_that_never_arrived_frees_its_note_in_the_wallet() {
    let mut c = Chain::new(4, &[]);
    let mut p = Purse::new();
    let _ = p.pay(slip(10, &[1], 0, 3, &[]), vec![1]).unwrap();
    let other = slip(11, &[1], 0, 50, &[]);
    for _ in 1..3 {
        c.idle();
        assert!(p.settle(&c.r).is_empty());
        assert!(p.pay(other.clone(), vec![2]).is_err());
    }
    c.idle();
    assert_eq!(p.settle(&c.r), vec![pid(10)]);
    assert!(p.pay(other, vec![2]).is_ok());
}

#[test]
fn lists_of_more_than_a_hundred_are_refused() {
    let seat = |i: usize| {
        let mut k = [1; 32];
        k[..8].copy_from_slice(&(i as u64).to_le_bytes());
        let k = OwnerCommit(k);
        Seat {
            bond: k,
            vote_key: k,
            weight: 1,
        }
    };
    assert!(MemberList::new((0..100).map(seat).collect()).is_ok());
    let long: Vec<Seat> = (0..101).map(seat).collect();
    assert_eq!(MemberList::new(long.clone()), Err(ListError::TooMany));
    assert_eq!(MemberList::new(Vec::new()), Err(ListError::Nobody));
    let bytes = MemberList::simulated(long).unwrap().to_bytes();
    assert!(MemberList::from_bytes(&bytes).is_err());
}

/// C1 for somebody without the records: the id of the record and a short
/// proof of what it says about the note, also that it says nothing.
#[test]
fn a_record_can_be_asked_about_one_note() {
    let x = slip(10, &[1], 0, 100, &[]);
    let mut c = Chain::new(4, &[x]);
    c.close(&[(0, &[10]), (1, &[]), (2, &[])], &[]);
    let one = c.r.id();
    c.close(&[(0, &[10]), (1, &[10]), (2, &[10])], &[]);
    let two = c.r.id();
    let back = Records::from_bytes(&c.r.to_bytes()).unwrap();
    assert!(back.prove(1, &note(1)).is_none());
    let both = [
        (&c.r, 1, one, two),
        (&c.r, 2, two, one),
        (&back, 2, two, one),
    ];
    for (r, record, id, wrong) in both {
        for n in [note(1), note(2)] {
            let p = r.prove(record, &n).unwrap();
            let p = crate::eras::MarkProof::from_bytes(&p.to_bytes()).unwrap();
            let mark = r.mark(record, &n);
            assert!(p.verify(&id, &n, mark.as_ref()));
            assert_eq!(p.verify(&id, &n, None), mark.is_none());
            assert!(!p.verify(&id, &n, Some(&NEW)));
            assert!(!p.verify(&wrong, &n, mark.as_ref()));
        }
    }
    assert_eq!(c.r.mark(1, &note(1)).unwrap().state, held(&[10]));
    // A follower does not take a record with a wrong root.
    let mut bytes = c.plan(ALL, &[], &Orders::default()).unwrap().to_bytes();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    let bad = Closing::from_bytes(&bytes).unwrap();
    assert_eq!(c.r.apply(bad), Err(CloseError::Marks));
}

/// Who follows the chain books what a final block names, and stands
/// where the others stand.
#[test]
fn a_follower_without_the_count_gets_the_same_records() {
    let (x, d) = (slip(10, &[1], 0, 100, &[]), slip(9, &[2], 0, 100, &[10]));
    let mut c = Chain::new(4, &[x.clone(), d.clone()]);
    let mut follower = c.r.clone();
    assert_eq!(follower.book_final(&d), Err(BookError::ParentOpen(pid(10))));
    c.r.book(&count(&x, 1, &[0, 1, 2], T0)).unwrap();
    follower.book_final(&x).unwrap();
    assert_eq!(follower.root(), c.r.root());
    let closing = c.plan(ALL, &[], &Orders::default()).unwrap();
    c.r.apply(closing.clone()).unwrap();
    follower.apply(closing).unwrap();
    assert_eq!(follower.root(), c.r.root());
    assert!(c.r.key_was_used(&key(0)) && !c.r.key_was_used(&key(8)));
}

#[test]
fn s2_a_quarrel_cannot_be_fed() {
    let slips: Vec<Arc<Slip>> = (10..100).map(|i| slip(i, &[1], 0, 1_000, &[])).collect();
    let mut c = Chain::new(4, &slips);
    c.close(&[(0, &[10]), (1, &[11]), (3, &[12])], &[]);
    // Record 0 permitted everything: epoch 2 may still add one each.
    c.close(&[(0, &[]), (1, &[]), (3, &[13])], &[]);
    assert_eq!(c.state(1), held(&[10, 11, 12, 13]));
    // From then on the crook's new rivals are air, and the week runs.
    let mut n = 14;
    loop {
        let r = c.close(&[(0, &[]), (1, &[]), (3, &[n])], &[]);
        n = if n == 99 { 14 } else { n + 1 };
        if !r.freed.is_empty() {
            break;
        }
        assert_eq!(c.state(1), held(&[10, 11, 12, 13]));
        assert!(r.number < 1_100);
    }
}

#[test]
fn a_report_with_rivals_is_refused() {
    let (x, y) = (slip(10, &[1], 0, 100, &[]), slip(11, &[1], 0, 100, &[]));
    let mut c = Chain::new(4, &[x, y]);
    let none = Orders::default();
    assert_eq!(
        c.plan(&[(0, &[]), (1, &[]), (3, &[10, 11])], &[], &none),
        Err(CloseError::Rivals {
            member: key(3),
            first: pid(10),
            second: pid(11)
        })
    );
    assert_eq!(
        c.plan(&[(0, &[]), (1, &[])], &[], &none),
        Err(CloseError::NoQuorum)
    );
    assert_eq!(
        c.plan(&[(0, &[]), (0, &[]), (1, &[])], &[], &none),
        Err(CloseError::Report(key(0)))
    );
    assert_eq!(
        c.plan(&[(0, &[]), (1, &[]), (9, &[])], &[], &none),
        Err(CloseError::Report(key(9)))
    );
    // A plan for other records is not booked.
    let old = c.plan(ALL, &[], &none).unwrap();
    c.close(ALL, &[]);
    assert_eq!(c.r.apply(old), Err(CloseError::Stale));
}

#[test]
fn a_payment_that_ran_out_comes_back() {
    let x = slip(10, &[1], 0, 3, &[]);
    let mut c = Chain::new(4, &[x.clone()]);
    c.close(&[(0, &[10]), (1, &[]), (3, &[])], &[]);
    let mut last = 0;
    loop {
        let r = c.idle();
        if !r.freed.is_empty() {
            assert_eq!(r.time, last + c.r.times().week_ms);
            break;
        }
        // h is the record of the last epoch, 3.
        if r.number == 5 {
            last = r.time;
        }
    }
    // The same note, version 1, pays; the old slip does not.
    let e = c.r.newest() + 1;
    let z = slip(12, &[1], 1, e + 5, &[]);
    c.r.book(&count(&z, e, &[0, 1, 2], c.now)).unwrap();
    assert_eq!(
        c.r.book(&count(&x, 1, &[0, 1, 2], T0)),
        Err(BookError::TooLate(note(1)))
    );
}

#[test]
fn s4_time_is_the_honest_middle() {
    let mut c = Chain::new(4, &[]);
    let reports =
        |t: [u64; 3]| -> Vec<Report> { (0..3).map(|i| report(i, 1, t[i], &[])).collect() };
    let bad = |_: &PaymentId| Some(Judged::Bad);
    for lie in [0, u64::MAX] {
        let p = c.r.plan(
            &reports([T0 + 5, T0 + 9, lie]),
            &[],
            bad,
            &Orders::default(),
        );
        let t = c.r.clone().apply(p.unwrap()).unwrap().time;
        assert!((T0 + 5..=T0 + 9).contains(&t));
    }
    // Never backwards.
    let p = c.r.plan(&reports([1, 2, 3]), &[], bad, &Orders::default());
    assert_eq!(c.r.apply(p.unwrap()).unwrap().time, T0);
}

#[test]
fn s4_lists_and_rules_two_epochs_later() {
    let mut c = Chain::new(4, &[]);
    let new = Hash32([8; 32]);
    let orders = Orders {
        changes: vec![
            Change::Leave { bond: bond(0) },
            Change::Weight {
                bond: bond(1),
                weight: 5,
            },
        ],
        rules: Some(new),
        bars: None,
    };
    c.close_with(ALL, &[], &orders);
    assert!(c.r.list(2).unwrap().has(&key(0)));
    assert!(!c.r.list(3).unwrap().has(&key(0)));
    assert_eq!(c.r.list(3).unwrap().weight(&key(1)), 5);
    assert_eq!((c.r.rules(2), c.r.rules(3)), (Some(&RULES), Some(&new)));
    // M4: an old key does not come back.
    let back = Change::Join(Seat {
        bond: bond(0),
        vote_key: key(0),
        weight: 1,
    });
    let orders = Orders {
        changes: vec![back],
        ..Orders::default()
    };
    assert_eq!(
        c.plan(ALL, &[], &orders),
        Err(CloseError::List(ListError::OldKey))
    );
}

#[test]
fn a_held_payment_finishes_under_its_own_rules() {
    let x = slip(10, &[1], 0, 100, &[]);
    let mut c = Chain::new(4, &[x.clone()]);
    let orders = Orders {
        rules: Some(Hash32([8; 32])),
        ..Orders::default()
    };
    c.close_with(ALL, &[], &orders);
    c.close(&[(0, &[10]), (1, &[]), (2, &[])], &[]);
    let mut m = open(&c, 0);
    assert_eq!(m.epoch(), Some(3));
    assert_eq!(m.slip(&c.r, x, true, false), Ok(Echo::New));
    assert_eq!(
        m.slip(&c.r, slip(11, &[2], 0, 100, &[]), true, false),
        Err(Refused::Rules)
    );
}

#[test]
fn bars_only_forbid() {
    let x = slip(10, &[1], 0, 1_000, &[]);
    let mut c = Chain::new(4, &[x.clone()]);
    let orders = Orders {
        bars: Some(Bars {
            owners: BTreeSet::from([x.owner()]),
            all: false,
        }),
        ..Orders::default()
    };
    c.close_with(&[(0, &[10]), (1, &[]), (2, &[])], &[], &orders);
    assert!(!c.r.permits(1, &x));
    let backup = Slip::checked(pid(10), x.payment().clone(), &[x.owner()], true).unwrap();
    assert!(c.r.permits(1, &backup));
    // What waits counts as run out: after the week it is free.
    while c.idle().freed.is_empty() {
        assert!(c.r.newest() < 1_100);
    }
    let all = Bars {
        all: true,
        ..Bars::default()
    };
    assert!(!all.permits(&slip(11, &[2], 0, 9, &[])));
}

#[test]
fn s1_who_slept_jumps_and_who_is_late_follows() {
    let mut c = Chain::new(4, &[]);
    let (mut late, mut sleeper) = (open(&c, 0), open(&c, 1));
    // Others are in epoch 2: he reports before his time is over.
    assert!(!late.turn(&c.r, T0 + 1, 1));
    assert!(late.turn(&c.r, T0 + 1, 2));
    assert!(late.take().written()[0].vote.report);
    // Epoch 3 needs record 1.
    assert!(!late.turn(&c.r, T0 + 99 * MIN, 3));
    for _ in 0..5 {
        c.idle();
    }
    assert!(sleeper.turn(&c.r, c.now, 0));
    assert_eq!(sleeper.epoch(), Some(6));
    assert!(sleeper.take().written().is_empty());
}

#[test]
fn counter_front_needs_more_than_a_third() {
    let c = Chain::new(4, &[]);
    let mut counter = Counter::new();
    for (i, front) in [(0, 0), (1, 2)] {
        let mut m = open(&c, i);
        m.turn(&c.r, T0 + 10 * MIN, 0);
        let _ = m.take();
        let b = ballot(&mut m, &c, T0 + 10 * MIN);
        add(&mut counter, &c.r, vote(&b), &b.packets, |_| true).unwrap();
        assert_eq!(counter.front(&c.r), front);
    }
}

/// Four members, one payment, real votes; then the count opens.
#[test]
fn packets_votes_and_count_together() {
    let c = Chain::new(4, &[]);
    let x = slip(10, &[1], 0, 100, &[]);
    let mut members: Vec<Member> = (0..4).map(|i| open(&c, i)).collect();
    let mut counter = Counter::new();
    members[0].slip(&c.r, x.clone(), true, true).unwrap();
    let first = ballot(&mut members[0], &c, T0);
    let v = vote(&first);
    // Without the packets the counter asks for them.
    assert_eq!(
        add(&mut counter, &c.r, v.clone(), &[], |_| true),
        Err(AddError::Stream(StreamError::Missing {
            packer: key(0),
            have: 0
        }))
    );
    assert_eq!(
        add(&mut counter, &c.r, v.clone(), &first.packets, |_| true),
        Ok(vec![])
    );
    let mut full = 0;
    for (i, m) in members.iter_mut().enumerate().skip(1) {
        assert_eq!(m.packets(&c.r, &v, &first.packets), Ok(vec![pid(10)]));
        // Not echoed yet: an exception.
        let b = ballot(m, &c, T0 + 1);
        assert_eq!(b.bits[0].runs(), vec![Run { from: 0, ones: 1 }]);
        assert_eq!(
            add(&mut counter, &c.r, vote(&b), &b.packets, |_| true),
            Ok(vec![])
        );
        m.slip(&c.r, x.clone(), true, false).unwrap();
        let b = ballot(m, &c, T0 + 2);
        assert!(b.bits[0].runs().is_empty());
        full += add(&mut counter, &c.r, vote(&b), &b.packets, |_| true)
            .unwrap()
            .len();
        assert_eq!(counter.weights(1, &pid(10)).0, i as u128 + 1);
    }
    assert_eq!(full, 1);
    let find = |id: &PaymentId| (*id == pid(10)).then(|| x.clone());
    let n = counter.count(&c.r, &[x.clone()], 1).unwrap();
    assert_eq!(n.votes.len(), 3);
    let o = sim::open_unsigned(&n, find, &c.r).unwrap();
    assert_eq!(crate::count::payee_accepts(&c.r, &o[0], T0), Ok(Rule::C1));
    // For another payment these paths prove nothing.
    let mut other = n.clone();
    other.payments[0].payment = pid(11);
    let y = slip(11, &[1], 0, 100, &[]);
    assert!(sim::open_unsigned(&other, |_| Some(y.clone()), &c.r).is_err());
    // The same vote twice is one vote.
    let mut twice = n.clone();
    twice.votes[1] = twice.votes[0].clone();
    assert!(sim::open_unsigned(&twice, find, &c.r).is_err());
    let mut twice = n;
    twice.payments[0].openings[1] = twice.payments[0].openings[0].clone();
    assert!(sim::open_unsigned(&twice, find, &c.r).is_err());
}

/// One count for many payments carries each vote once.
#[test]
fn one_count_for_many_payments() {
    let c = Chain::new(4, &[]);
    let slips: Vec<Arc<Slip>> = (10..30).map(|i| slip(i, &[i], 0, 100, &[])).collect();
    let ids: Vec<usize> = (10..30).collect();
    let s = stream(0, 1, &[&ids[..7], &ids[7..]]);
    let mut counter = Counter::new();
    for i in 0..4 {
        // Member i has not echoed payment 10 + i.
        let v = vote_for(i, T0, std::slice::from_ref(&s), &[10 + i]);
        add(&mut counter, &c.r, v, &s, |_| true).unwrap();
    }
    let n = counter.count(&c.r, &slips, 1).unwrap();
    assert!(n.votes.len() <= 4);
    let n = crate::count::Count::from_bytes(&n.to_bytes()).unwrap();
    let find = |id: &PaymentId| slips.iter().find(|s| s.id() == *id).cloned();
    let all = sim::open_unsigned(&n, find, &c.r).unwrap();
    assert_eq!(all.len(), 20);
    assert!(all
        .iter()
        .all(|o| c.r.judge(o.slip(), 1, &o.voters()).is_ok()));
    let first = &all[0].voters();
    assert!(!first.contains(&key(0)) && first.len() == 3);
}

/// A vote travels as what has changed; whoever has another vote before
/// it notices.
#[test]
fn votes_travel_as_changes() {
    let s = stream(0, 1, &[&[10, 11, 12, 13]]);
    let one = vote_for(1, T0, std::slice::from_ref(&s), &[11, 12]);
    let more = stream(0, 1, &[&[10, 11, 12, 13], &[14, 15]]);
    let two = vote_for(1, T0 + 1, std::slice::from_ref(&more), &[12, 15]);
    let msg = VoteMsg::from_bytes(&two.msg_since(&one).to_bytes()).unwrap();
    assert_eq!(msg.runs[0].len(), 2);
    let same = sim::verify_unsigned(msg.clone(), Some(&one)).unwrap();
    assert_eq!(&same, &*two);
    assert!(sim::verify_unsigned(msg.clone(), None).is_err());
    assert!(sim::verify_unsigned(msg, Some(&two)).is_err());
    let whole = VoteMsg::from_bytes(&two.msg().to_bytes()).unwrap();
    assert_eq!(&sim::verify_unsigned(whole, None).unwrap(), &*two);
}

fn stream(who: usize, epoch: Epoch, packets: &[&[usize]]) -> Vec<Arc<Packet>> {
    let mut next = 0;
    (0u32..)
        .zip(packets)
        .map(|(number, ids)| {
            let first = next;
            next += ids.len() as u32;
            Arc::new(Packet {
                epoch,
                packer: key(who),
                number,
                first,
                ids: ids.iter().map(|i| pid(*i)).collect(),
            })
        })
        .collect()
}
/// A vote in epoch 1 for the whole of the given streams.
fn vote_for(
    who: usize,
    time: u64,
    streams: &[Vec<Arc<Packet>>],
    except: &[usize],
) -> Arc<TrueVote> {
    vote(&ballot_for(who, 1, time, false, streams, except))
}
fn ballot_for(
    who: usize,
    epoch: Epoch,
    time: u64,
    report: bool,
    streams: &[Vec<Arc<Packet>>],
    except: &[usize],
) -> Ballot {
    let except: Vec<PaymentId> = except.iter().map(|i| pid(*i)).collect();
    let mut both: Vec<(Head, Bits)> = streams
        .iter()
        .map(|s| {
            let leaves: Vec<[u8; 32]> = s.iter().map(|p| p.leaf()).collect();
            let mut bits = Bits::default();
            for p in s {
                let open = (0..p.ids.len()).filter(|i| except.contains(&p.ids[*i]));
                bits.set(open.filter_map(|i| p.place(i)), |_| true);
            }
            let head = Head {
                packer: s[0].packer,
                count: s.len() as u32,
                root: bhram_core::merkle::merkle_root("vote-stream", &leaves),
                open: bits.root(),
            };
            (head, bits)
        })
        .collect();
    both.sort_by_key(|(h, _)| h.packer);
    let (heads, bits): (Vec<Head>, Vec<Bits>) = both.into_iter().unzip();
    Ballot {
        vote: Vote::new(epoch, key(who), time, report, &heads, &[]),
        heads,
        bits,
        packets: Vec::new(),
        parents: Vec::new(),
        missing: Vec::new(),
    }
}

#[test]
fn s6_g2_rivals_in_two_epochs() {
    let (x, y) = (slip(10, &[1], 0, 100, &[]), slip(11, &[1], 0, 100, &[]));
    let mut c = Chain::new(4, &[x.clone(), y.clone()]);
    let mut counter = Counter::new();
    let one = stream(3, 1, &[&[10]]);
    let two = stream(3, 2, &[&[11]]);
    let a = vote(&ballot_for(3, 1, T0, false, &[one.clone()], &[]));
    let b = vote(&ballot_for(3, 2, T0, false, &[two.clone()], &[]));
    add(&mut counter, &c.r, a.clone(), &one, |_| true).unwrap();
    add(&mut counter, &c.r, b.clone(), &two, |_| true).unwrap();
    // Before record 1 nobody can say that he did wrong.
    assert!(counter
        .evidence(&c.r, &a, &b, [&x, &y], &no_shelf)
        .is_none());
    let mut free = c.r.clone();
    let none = c.plan(ALL, &[], &Orders::default()).unwrap();
    free.apply(none).unwrap();
    // Record 1 permits y: all is well. It holds x: it costs his bond.
    assert!(counter
        .evidence(&free, &a, &b, [&x, &y], &no_shelf)
        .is_none());
    c.close(&[(0, &[10]), (1, &[]), (2, &[])], &[]);
    let e = counter.evidence(&c.r, &a, &b, [&x, &y], &no_shelf).unwrap();
    let find = |id: &PaymentId| [&x, &y].into_iter().find(|s| s.id() == *id).cloned();
    assert_eq!(e.verify_with(&c.r, find, |_| Ok(())), Ok((key(3), 2)));
    assert!(e.verify_with(&free, find, |_| Ok(())).is_err());
}

#[test]
fn a_report_is_not_lost_in_a_crash() {
    let mut c = Chain::new(4, &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    m.slip(&c.r, slip(10, &[1], 0, 100, &[]), true, true)
        .unwrap();
    m.turn(&c.r, T0 + 10 * MIN, 0);
    // Written, and the power goes before it is sent.
    let step = m.take();
    let log: Vec<LogEntry> = step
        .write()
        .iter()
        .map(|e| LogEntry::from_bytes(&e.to_bytes()).unwrap())
        .collect();
    let sent = step.written();
    let mut back = Member::restore(key(0), log.clone(), Disk::Newest, &c.r);
    assert_eq!(back.take().written(), sent);
    assert_eq!(back.streams(1).unwrap().packets(&key(0)).len(), 1);
    c.idle();
    let mut back = Member::restore(key(0), log, Disk::Newest, &c.r);
    assert!(back.take().is_empty());
}

#[test]
fn votes_never_go_back_after_a_restart() {
    let c = Chain::new(4, &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    let s = stream(1, 1, &[&[10, 11], &[12]]);
    m.packets(&c.r, &vote_for(1, T0, std::slice::from_ref(&s), &[]), &s)
        .unwrap();
    m.slip(&c.r, slip(11, &[1], 0, 100, &[]), true, false)
        .unwrap();
    m.vote(&c.r, T0);
    let step = m.take();
    let mut log = step.write().to_vec();
    let before = step.written().pop().unwrap();
    let mut back = Member::restore(key(0), log.clone(), Disk::Newest, &c.r);
    let after = ballot(&mut back, &c, T0);
    assert_eq!((&after.heads, &after.bits), (&before.heads, &before.bits));
    // A log with a hole: he does not vote, he gives up the key.
    log.retain(|e| !matches!(e, LogEntry::Packet(_)));
    let mut hole = Member::restore(key(0), log.clone(), Disk::Newest, &c.r);
    assert!(!hole.vote(&c.r, T0 + 3) && hole.is_retired());
    assert!(hole.take().written().is_empty());
}

/// A log without the echo, and his own vote that has it.
#[test]
fn his_own_vote_tells_him_that_an_echo_is_missing() {
    let c = Chain::new(4, &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    let s = stream(1, 1, &[&[10, 11]]);
    m.packets(&c.r, &vote_for(1, T0, std::slice::from_ref(&s), &[]), &s)
        .unwrap();
    m.slip(&c.r, slip(11, &[1], 0, 100, &[]), true, false)
        .unwrap();
    m.vote(&c.r, T0);
    let step = m.take();
    let mut log = step.write().to_vec();
    let sent = step.written().pop().unwrap();
    log.retain(|e| !matches!(e, LogEntry::Echo { .. }));
    let mut hole = Member::restore(key(0), log, Disk::Newest, &c.r);
    assert!(!hole.is_retired());
    hole.hears_himself(&vote(&sent));
    assert!(hole.is_retired());
}

#[test]
fn many_signatures_on_one_note_do_not_fill_the_waiting_room() {
    let c = Chain::new(4, &[]);
    let mut m = open(&c, 0);
    m.slip(&c.r, slip(10, &[1], 0, 100, &[]), true, false)
        .unwrap();
    for i in 11..15 {
        let e = m.slip(&c.r, slip(i, &[1], 0, 100, &[]), true, false);
        assert_eq!(e, Err(Refused::Rival(pid(10))));
    }
    for i in 15..99 {
        let e = m.slip(&c.r, slip(i, &[1], 0, 100, &[]), true, false);
        assert_eq!(e, Err(Refused::Full));
    }
    // Others are echoed at once, and wait if they must.
    let child = slip(20, &[2], 0, 100, &[99]);
    assert_eq!(
        m.slip(&c.r, child, false, false),
        Err(Refused::Parent(pid(99)))
    );
    m.slip(&c.r, slip(21, &[3], 0, 100, &[]), true, false)
        .unwrap();
}

#[test]
fn echoed_and_stopped_before_it_was_packed() {
    let c = Chain::new(4, &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    m.slip(&c.r, slip(10, &[1], 0, 100, &[]), true, true)
        .unwrap();
    let log = m.take().write().to_vec();
    let mut back = Member::restore(key(0), log, Disk::Newest, &c.r);
    assert_eq!(ballot(&mut back, &c, T0).packets.len(), 1);
}

#[test]
fn a_forked_stream_hurts_only_its_packer() {
    let c = Chain::new(4, &[]);
    let mut counter = Counter::new();
    let (a, b) = (stream(3, 1, &[&[10]]), stream(3, 1, &[&[11]]));
    let good = stream(0, 1, &[&[20]]);
    add(
        &mut counter,
        &c.r,
        vote_for(3, T0, &[a.clone()], &[]),
        &a,
        |_| true,
    )
    .unwrap();
    add(
        &mut counter,
        &c.r,
        vote_for(0, T0, &[good.clone()], &[]),
        &good,
        |_| true,
    )
    .unwrap();
    // Member 1 saw the other stream: his vote and his report can be read
    // all the same, once he has given its packets.
    let v = vote_for(1, T0, &[b.clone(), good.clone()], &[]);
    let first = StreamError::Missing {
        packer: key(3),
        have: 1,
    };
    assert_eq!(
        add(&mut counter, &c.r, v.clone(), &[], |_| true),
        Err(AddError::Stream(first))
    );
    add(&mut counter, &c.r, v.clone(), &b, |_| true).unwrap();
    for id in [10, 11] {
        assert_eq!(counter.weights(1, &pid(id)).0, 1);
    }
    assert_eq!(counter.weights(1, &pid(20)).0, 2);
    let r = counter.streams(1).unwrap().resolve(v, &no_shelf).unwrap();
    assert!(r.echoed().eq([pid(11), pid(20)].iter()));
    // Only one second stream per voter and packer.
    let third = stream(3, 1, &[&[12], &[13]]);
    assert!(matches!(
        add(
            &mut counter,
            &c.r,
            vote_for(1, T0 + 1, &[third.clone(), good], &[]),
            &third,
            |_| true
        ),
        Err(AddError::Stream(
            StreamError::Missing { .. } | StreamError::Fork { .. }
        ))
    ));
    // And bad packets are refused whole.
    let twice = stream(2, 1, &[&[30], &[30]]);
    assert_eq!(
        add(
            &mut counter,
            &c.r,
            vote_for(2, T0, &[twice.clone()], &[]),
            &twice,
            |_| { true }
        ),
        Err(AddError::Stream(StreamError::Shape { packer: key(2) }))
    );
    assert!(counter.streams(1).unwrap().packets(&key(2)).is_empty());
}

#[test]
fn s6_votes_that_go_back_and_evidence() {
    let (x, y) = (slip(10, &[1], 0, 100, &[]), slip(11, &[1], 0, 100, &[]));
    let c = Chain::new(4, &[]);
    let mut counter = Counter::new();
    let s = stream(0, 1, &[&[10, 11]]);
    add(
        &mut counter,
        &c.r,
        vote_for(0, T0, &[s.clone()], &[11]),
        &s,
        |_| true,
    )
    .unwrap();
    let one = vote_for(3, T0, &[s.clone()], &[11]);
    let two = vote_for(3, T0 + 1, &[s.clone()], &[10]);
    add(&mut counter, &c.r, one.clone(), &[], |_| true).unwrap();
    assert_eq!(
        add(&mut counter, &c.r, two.clone(), &[], |_| true),
        Err(AddError::Backwards {
            before: one.clone()
        })
    );
    let find = |id: &PaymentId| [&x, &y].into_iter().find(|s| s.id() == *id).cloned();
    let judge = |e: &Evidence, r: &Records| {
        assert_eq!(&Evidence::from_bytes(&e.to_bytes()).unwrap(), e);
        e.verify_with(r, find, |_| Ok(()))
    };
    // G1.
    let e = counter
        .evidence(&c.r, &one, &two, [&x, &y], &no_shelf)
        .unwrap();
    assert_eq!(judge(&e, &c.r), Ok((key(3), 1)));
    // One vote can do it alone. An honest pair of votes never does.
    let both = vote_for(3, T0, &[s.clone()], &[]);
    assert!(counter
        .evidence(&c.r, &both, &both, [&x, &y], &no_shelf)
        .is_some());
    assert!(counter
        .evidence(&c.r, &one, &one, [&x, &y], &no_shelf)
        .is_none());
    // G3: exception, short head, no head.
    let left = [
        ballot_for(3, 1, T0 + 2, true, &[s.clone()], &[10, 11]),
        ballot_for(3, 1, T0 + 2, true, &[], &[]),
    ];
    for r in left {
        let e = counter
            .evidence(&c.r, &one, &vote(&r), [], &no_shelf)
            .unwrap();
        assert!(matches!(e, Evidence::LeftOut { .. }));
        assert_eq!(judge(&e, &c.r), Ok((key(3), 1)));
    }
    let good = vote(&ballot_for(3, 1, T0 + 2, true, &[s], &[11]));
    assert!(counter.evidence(&c.r, &one, &good, [], &no_shelf).is_none());
    // An older vote is no crime.
    let old = vote_for(3, T0 - 1, &[], &[]);
    assert_eq!(
        add(&mut counter, &c.r, old, &[], |_| true),
        Err(AddError::Stale)
    );
}

#[test]
fn floods_are_bounded() {
    let c = Chain::new(4, &[]);
    let mut counter = Counter::new();
    // Strangers leave nothing behind.
    assert_eq!(
        add(&mut counter, &c.r, vote_for(9, T0, &[], &[]), &[], |_| true),
        Err(AddError::NotMember)
    );
    // A stream of payments that nobody can echo is a run of ones, and
    // stops nothing.
    let mut m = open(&c, 0);
    let ids: Vec<PaymentId> = (0..9 * 256).map(long_id).collect();
    let mut junk = packets_of(3, &ids, 256);
    // S7.5: 2,048 ids without a slip, and not one more.
    let no = StreamError::NoRoom { packer: key(3) };
    let v = vote_for(3, T0, std::slice::from_ref(&junk), &[]);
    assert_eq!(m.packets(&c.r, &v, &junk), Err(no));
    let too_much = add(&mut counter, &c.r, v, &junk, |_| false);
    assert_eq!(too_much, Err(AddError::Stream(no)));
    junk.pop();
    let v = vote_for(3, T0, std::slice::from_ref(&junk), &[]);
    assert_eq!(m.packets(&c.r, &v, &junk).unwrap().len(), ROOM);
    let b = ballot(&mut m, &c, T0);
    assert_eq!(
        b.bits[0].runs(),
        vec![Run {
            from: 0,
            ones: ROOM as u32
        }]
    );
    let good = stream(2, 1, &[&[10]]);
    m.packets(&c.r, &vote_for(2, T0, &[good.clone()], &[]), &good)
        .unwrap();
    m.slip(&c.r, slip(10, &[1], 0, 100, &[]), true, false)
        .unwrap();
    let b = ballot(&mut m, &c, T0);
    let v = vote(&b);
    let r = m.streams(1).unwrap().resolve(v, &no_shelf).unwrap();
    assert!(r.echoed().eq([pid(10)].iter()));
    // He did not deliver: one packet in the next epoch.
    m.turn(&c.r, T0 + 10 * MIN, 0);
    let two = |n: usize| -> Vec<Arc<Packet>> {
        let again = |p: &Arc<Packet>| {
            Arc::new(Packet {
                epoch: 2,
                ..(**p).clone()
            })
        };
        junk[..n].iter().map(again).collect()
    };
    for (n, answer) in [(2, Err(no)), (1, Ok(256))] {
        let s = two(n);
        let v = vote(&ballot_for(3, 2, T0, false, std::slice::from_ref(&s), &[]));
        assert_eq!(m.packets(&c.r, &v, &s).map(|ids| ids.len()), answer);
    }
}

#[test]
fn restore_gives_the_same_votes() {
    let c = Chain::new(4, &[]);
    let mut m = Member::new(key(0));
    m.turn(&c.r, T0, 0);
    let s = stream(3, 1, &[&[10], &[40, 41]]);
    m.packets(&c.r, &vote_for(3, T0, &[s.clone()], &[]), &s)
        .unwrap();
    m.slip(&c.r, slip(10, &[1], 0, 100, &[]), true, false)
        .unwrap();
    m.slip(&c.r, slip(12, &[2], 0, 100, &[]), true, true)
        .unwrap();
    m.vote(&c.r, T0);
    let step = m.take();
    let log = step.write().to_vec();
    let before = step.written().pop().unwrap();
    let mut back = Member::restore(key(0), log, crate::member::Disk::Newest, &c.r);
    back.hears_himself(&vote(&before));
    assert!(!back.is_retired());
    let after = ballot(&mut back, &c, T0);
    assert_eq!((after.vote, after.heads), (before.vote, before.heads));
    assert_eq!(
        back.slip(&c.r, slip(11, &[1], 0, 100, &[]), true, false),
        Err(Refused::Rival(pid(10)))
    );
}

proptest! {
    /// Bytes from outside: an error or a value, never a panic, and one
    /// encoding for each value.
    #[test]
    fn any_bytes_decode_safely(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        fn one<T: Encode + Decode>(bytes: &[u8]) {
            if let Ok(v) = T::from_bytes(bytes) {
                assert_eq!(v.to_bytes(), bytes);
            }
        }
        one::<Payment>(&bytes);
        one::<Slip>(&bytes);
        one::<Packet>(&bytes);
        one::<crate::vote::VoteMsg>(&bytes);
        one::<crate::count::Count>(&bytes);
        one::<crate::count::Evidence>(&bytes);
        one::<crate::member::LogEntry>(&bytes);
        one::<PurseEntry>(&bytes);
        one::<Closing>(&bytes);
        one::<Records>(&bytes);
        one::<MemberList>(&bytes);
    }

    /// A count with one bit turned never proves another payment, epoch
    /// or a member twice, and never panics.
    #[test]
    fn a_changed_count_proves_nothing_new(at in any::<proptest::sample::Index>(), bit in 0u8..8) {
        let c = Chain::new(4, &[]);
        let x = slip(10, &[1], 0, 100, &[]);
        let s = stream(0, 1, &[&[20], &[21, 10, 22], &[23]]);
        let mut counter = Counter::new();
        for i in 0..3 {
            let p = if i == 0 { &s[..] } else { &[] };
            add(&mut counter, &c.r, vote_for(i, T0, &[s.clone()], &[20, 23]), p, |_| true).unwrap();
        }
        let mut bytes = counter.count(&c.r, std::slice::from_ref(&x), 1).unwrap().to_bytes();
        let at = at.index(bytes.len());
        bytes[at] ^= 1 << bit;
        if let Ok(m) = crate::count::Count::from_bytes(&bytes) {
            let find = |id: &PaymentId| (*id == pid(10)).then(|| x.clone());
            for o in sim::open_unsigned(&m, find, &c.r).into_iter().flatten() {
                prop_assert_eq!((o.slip().id(), o.epoch()), (pid(10), 1));
                prop_assert!(o.voters().is_subset(&voters(&[0, 1, 2, 3])));
            }
        }
    }
}
