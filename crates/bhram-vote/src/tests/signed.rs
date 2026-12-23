//! With real keys: one payment from vote to record, a false signature,
//! a new vote key.

use super::*;
use crate::count::payee_accepts;
use crate::counter::Counter;
use crate::list::NewKey;
use crate::member::Member;
use crate::streams::Got;
use crate::vote::VoteMsg;
use bhram_core::{Decode, Encode, KeyPair, KeyRole, PublicKeys};

fn pair(i: u8) -> KeyPair {
    KeyPair::from_seed(&[i; 32], KeyRole::Validator).unwrap()
}

#[test]
fn from_vote_to_record_with_real_signatures() {
    let keys: Vec<KeyPair> = (1..5).map(pair).collect();
    let public: BTreeMap<OwnerCommit, PublicKeys> = keys
        .iter()
        .map(|k| (k.commit(), k.public().clone()))
        .collect();
    let g = GenesisHash([9; 32]);
    let seats = (0..4)
        .map(|i| Seat {
            bond: bond(i),
            vote_key: keys[i].commit(),
            weight: 1,
        })
        .collect();
    let first = MemberList::new(seats).unwrap();
    let mut r = Records::genesis(g, times(), first, RULES, T0);
    let x = slip(10, &[1], 0, 100, &[]);
    let mut counter = Counter::new();
    let mut msgs = Vec::new();
    for k in &keys[..3] {
        let mut m = Member::new(k.commit());
        m.turn(&r, T0, 0);
        m.slip(&r, x.clone(), true, true).unwrap();
        m.turn(&r, T0 + 10 * MIN, 0);
        let b = m.take().written().pop().unwrap();
        assert!(b.sign(&g, &keys[3]).is_err());
        let msg = VoteMsg::from_bytes(&b.sign(&g, k).unwrap().msg().to_bytes()).unwrap();
        let v = Arc::new(msg.clone().verify(&g, &public[&k.commit()], None).unwrap());
        let got = Got {
            packets: &b.packets,
            proofs: &[],
            shelf: &|_, _| Vec::new(),
        };
        counter.add(&r, v, got, |_| true).unwrap();
        msgs.push(msg);
    }
    // Another network, another member, another time: no.
    let bad = msgs[0].clone();
    let me = &public[&keys[0].commit()];
    assert!(bad.clone().verify(&GenesisHash([8; 32]), me, None).is_err());
    assert!(bad
        .clone()
        .verify(&g, &public[&keys[1].commit()], None)
        .is_err());
    let mut later = bad;
    later.signed.vote.time += 1;
    assert!(later.verify(&g, me, None).is_err());

    let n = counter.count(&r, std::slice::from_ref(&x), 1).unwrap();
    let find = |_: &PaymentId| Some(x.clone());
    let o = n.open(find, &r, |k| public.get(k)).unwrap();
    assert!(payee_accepts(&r, &o[0], T0).is_ok());
    // Too few votes: no signature is looked at.
    let mut few = n.clone();
    few.votes.truncate(2);
    few.payments[0].openings.truncate(2);
    assert!(few.open(find, &r, |_| panic!("asked for a key")).is_err());
    let mut forged = n;
    forged.votes[0].sig = sim::no_signature().unwrap();
    assert!(forged.open(find, &r, |k| public.get(k)).is_err());

    let streams = counter.streams(1).unwrap();
    let reports: Vec<Report> = counter
        .reports(1)
        .map(|v| streams.resolve(v.clone(), &|_, _| Vec::new()).unwrap())
        .collect();
    let good = |_: &PaymentId| Some(Judged::Good(x.clone()));
    let c = r.plan(&reports, &[], good, &Orders::default()).unwrap();
    assert_eq!(r.apply(c).unwrap().spent, vec![pid(10)]);
}

#[test]
fn m4_a_new_key_needs_the_bond_key() {
    let g = GenesisHash([9; 32]);
    let owner = KeyPair::from_seed(&[50; 32], KeyRole::Wallet).unwrap();
    let mut seats: Vec<Seat> = (0..4)
        .map(|i| Seat {
            bond: bond(i),
            vote_key: key(i),
            weight: 1,
        })
        .collect();
    seats[0].bond = owner.commit();
    let mut c = Chain::new(4, &[]);
    c.r = Records::genesis(g, times(), MemberList::new(seats).unwrap(), RULES, T0);
    let k = NewKey {
        bond: owner.commit(),
        old: key(0),
        new: key(8),
    };
    let sig = k.sign(&g, &owner).unwrap();
    let change = k.verify(&g, owner.public(), &sig).unwrap();
    let thief = NewKey { new: key(9), ..k };
    assert!(thief.verify(&g, owner.public(), &sig).is_err());
    let orders = Orders {
        changes: vec![change],
        ..Orders::default()
    };
    let three: &[(usize, &[usize])] = &[(1, &[]), (2, &[]), (3, &[])];
    c.close_with(three, &[], &orders);
    // Two epochs later; until then the old key is silent weight.
    let (two, new) = (c.r.list(2).unwrap(), c.r.list(3).unwrap());
    assert!(two.has(&key(0)) && !two.has(&key(8)));
    assert!(new.has(&key(8)) && !new.has(&key(0)));
    assert!(c.plan(three, &[], &orders).is_err());
}
