//! The whole way of a new note, with real proofs: asked for, paid in,
//! found, prepared, paid at the tap, checked by the payee, booked by the
//! vote, proven, found again by both. A stand-in answers for the second
//! verifier, which does not exist yet.
use super::*;
use crate::onetime::{pay, Now, Paid, Prepared, Request};
use crate::state::{meta, on_block, MemoryStore, Meta, ANCHOR_MS};
use crate::{PoolWallet, SpendingKey};
use bhram_core::{GenesisHash, Mnemonic};
use bhram_slip::note::commitment;
use bhram_slip::payment::{Asked, Outside};
use bhram_slip::pen::{Book, Pen};
use bhram_slip::{Intake, NoteTag, Refusal, Verdict};

const NET: GenesisHash = GenesisHash([4; 32]);
const RULES: [u8; 32] = [0; 32];

#[derive(Default)]
struct Disk(Vec<(Spent, SlipId)>);
impl Book for Disk {
    fn kept(&self) -> Vec<(Spent, SlipId)> {
        self.0.clone()
    }
    fn keep(&mut self, e: &[(Spent, SlipId)]) -> bhram_core::Result<()> {
        self.0.extend_from_slice(e);
        Ok(())
    }
}
fn pen() -> Pen<Disk> {
    Pen::new(Disk::default())
}
fn key(account: u32) -> SpendingKey {
    let words = Mnemonic::from_entropy(&[7; 32]).unwrap();
    SpendingKey::from_mnemonic(&words, "", account)
}
fn amt(v: u64) -> Amount {
    Amount::from_micro(v).unwrap()
}
fn same_as_first(s: &Statement2, a: &[u8], b: &[u8]) -> bool {
    halves::explain(s, &Proof(a.to_vec()), &Proof(b.to_vec())).is_ok()
}
fn no(_: &Statement2, _: &[u8], _: &[u8]) -> bool {
    false
}
fn minute(store: &mut MemoryStore) -> Meta {
    let m = meta(store).unwrap();
    on_block(store, m.since_height + 1, (m.minute + 1) * ANCHOR_MS).unwrap();
    meta(store).unwrap()
}

/// A pool in which `who` got notes on tags of his own, as a shielding
/// payment would make them.
fn funded(who: &SpendingKey, values: &[u64]) -> (MemoryStore, PoolWallet) {
    let mut store = MemoryStore::default();
    let mut w = PoolWallet::for_new_keys(who.viewing_key().clone()).with_one_time(who);
    for (i, v) in values.iter().enumerate() {
        let c = paid_in(who, &Request::new(who, &[i as u8; 16]), *v);
        let moves = Moves {
            into_pool: amt(*v),
            out_of_pool: Amount::ZERO,
        };
        state::add_leaves(&mut store, &c, &moves).unwrap();
        w.apply_compact(&c);
    }
    assert!(w.settle(&minute(&mut store)));
    (store, w)
}
fn paid_in(who: &SpendingKey, to: &Request, value: u64) -> Compact {
    let mut r = [9; 24];
    r[..16].copy_from_slice(&to.salt);
    let secret = crate::sealed::NoteSecret { value, blinding: r };
    let address = crate::PoolAddress {
        owner: to.tag.0,
        ..who.address()
    };
    let mut rng = <rand_chacha::ChaCha20Rng as rand_core::SeedableRng>::seed_from_u64(value);
    let mut seal = |s| Sealed::seal(&address, s, &mut rng).unwrap();
    let none = crate::sealed::NoteSecret {
        value: 0,
        blinding: r,
    };
    Compact {
        nullifiers: [[value as u8; 32], [value as u8 ^ 255; 32]],
        commitments: [commitment(&to.tag, value, &r), commitment(&to.tag, 0, &r)],
        sealed: [seal(&secret), seal(&none)],
    }
}
fn now() -> Now {
    Now {
        network: NET,
        rules: RULES,
        fee: amt(10_000),
        last_epoch: 100,
        record: 1,
    }
}
fn prepare(w: &PoolWallet, k: &SpendingKey, amount: u64) -> Prepared {
    let notes = w.choose_one_time(amt(amount), &Default::default()).unwrap();
    let ids: Vec<_> = notes.iter().map(|n| n.nullifier).collect();
    w.prepare(k, &ids, &[1; 32]).unwrap()
}
fn go(k: &SpendingKey, p: &Prepared, to: &Request, amount: u64) -> Paid {
    pay(k, p, to, amt(amount), &now(), [0, 0], &mut pen(), &[2; 32]).unwrap()
}
fn counted(p: &Pay) -> Counted {
    Counted::by_vote(p.draft().id())
}

struct Payee;
impl Outside for Payee {
    fn proof(&self, p: &Payment, proof: &[u8]) -> bool {
        let e = Evidence::from_bytes(proof).unwrap();
        halves::explain(&Statement2::from(p), &e.spend, &e.tap).is_ok()
    }
    fn count(&self, slip: &SlipId, count: &[u8]) -> bool {
        count == slip.0
    }
    fn tag_used(&self, _: &NoteTag) -> bool {
        false
    }
}

#[test]
fn from_one_wallet_to_the_other() {
    let (ana, ben) = (key(0), key(1));
    let (mut store, mut wa) = funded(&ana, &[700_000, 300_000]);
    assert_eq!(wa.balance().unwrap(), amt(1_000_000));
    // The old way does not touch them.
    assert!(wa.choose(amt(1), &Default::default()).is_none());

    let ask = Request::new(&ben, &[8; 16]);
    let prepared = prepare(&wa, &ana, 900_000);
    let paid = go(&ana, &prepared, &ask, 900_000);
    let bytes = paid.pay.to_bytes();
    assert_eq!(bytes.len(), Pay::MAX_BYTES);
    assert_eq!(Pay::from_bytes(&bytes).unwrap(), paid.pay);
    let beside = paid.evidence.to_bytes();
    println!("body {} bytes, beside it {}", bytes.len(), beside.len());
    assert_eq!(Evidence::from_bytes(&beside).unwrap(), paid.evidence);

    // Member: the slip alone. Payee: everything.
    let slip = paid.pay.vote_form(&paid.evidence).unwrap();
    slip.check(1).unwrap();
    let asked = Asked {
        tag: ask.tag,
        value: 900_000,
        network: NET.0,
        rules: RULES,
    };
    let open = |a: &Asked| Intake::open(a, paid.pay.payment.clone(), &paid.offer, &slip, 1, &Payee);
    let mut intake = open(&asked).unwrap();
    intake.proof(&beside, &Payee);
    assert_eq!(intake.count(&slip.draft.id().0, &Payee), Verdict::Paid);
    let more = Asked {
        value: 900_001,
        ..asked
    };
    assert_eq!(open(&more).unwrap_err(), Refusal::NotToMe);

    // The vote books it; no money moves yet.
    let before = meta(&store).unwrap();
    book(&mut store, &paid.pay, counted(&paid.pay), &NET.0, &RULES).unwrap();
    assert_eq!(meta(&store).unwrap(), before);
    assert!(
        prove(&store, &paid.pay, &paid.evidence).is_err(),
        "switched off"
    );
    let proven = prove_with(&store, &paid.pay, &paid.evidence, same_as_first).unwrap();
    enter(&mut store, &proven).unwrap();
    assert_eq!(meta(&store).unwrap().balance, 990_000);
    // Once.
    assert!(enter(&mut store, &proven).is_err());
    assert!(prove_with(&store, &paid.pay, &paid.evidence, same_as_first).is_err());
    let again = book(&mut store, &paid.pay, counted(&paid.pay), &NET.0, &RULES);
    assert_eq!(again, Err(PoolError::Spent));

    // Both find their money, the payee also from his words alone.
    let mut wb = PoolWallet::for_new_keys(ben.viewing_key().clone()).with_one_time(&ben);
    let mut blind = PoolWallet::for_new_keys(ben.viewing_key().clone());
    for (i, v) in [700_000, 300_000].into_iter().enumerate() {
        let c = paid_in(&ana, &Request::new(&ana, &[i as u8; 16]), v);
        wb.apply_compact(&c);
        blind.apply_compact(&c);
    }
    let record = minute(&mut store);
    for w in [&mut wa, &mut wb, &mut blind] {
        w.apply_compact(&paid.pay.compact());
        assert!(w.settle(&record));
    }
    assert_eq!(wa.balance().unwrap(), amt(90_000));
    assert_eq!(wb.balance().unwrap(), amt(900_000));
    // A viewing key alone does not see such notes.
    assert_eq!(blind.balance().unwrap(), Amount::ZERO);

    // Saved, loaded, and the money can be spent on.
    let saved = wb.to_bytes();
    let wb = PoolWallet::from_bytes(&saved, ben.viewing_key().clone())
        .unwrap()
        .with_one_time(&ben);
    assert_eq!(*wb.to_bytes(), *saved);
    let p = prepare(&wb, &ben, 100_000);
    let on = go(&ben, &p, &Request::new(&ana, &[77; 16]), 100_000);
    book(&mut store, &on.pay, counted(&on.pay), &NET.0, &RULES).unwrap();
    let proven = prove_with(&store, &on.pay, &on.evidence, same_as_first).unwrap();
    enter(&mut store, &proven).unwrap();
}

#[test]
fn the_ledger_refuses_what_does_not_hold() {
    let (ana, ben) = (key(0), key(1));
    let (store, wa) = funded(&ana, &[700_000]);
    let paid = go(
        &ana,
        &prepare(&wa, &ana, 500_000),
        &Request::new(&ben, &[8; 16]),
        500_000,
    );
    let (good, e) = (&paid.pay, &paid.evidence);

    // A count for something else.
    let mut s = store.clone();
    let other = Counted::by_vote(SlipId([0; 32]));
    assert!(book(&mut s, good, other, &NET.0, &RULES).is_err());
    assert_eq!(s, store);
    // Not booked: no proof is looked at.
    assert!(prove_with(&store, good, e, same_as_first).is_err());

    // Final by vote but never sound: booked, and no notes ever.
    type Change = fn(&mut Pay);
    let changes: [Change; 6] = [
        |p| p.payment.network[0] ^= 1,
        |p| p.payment.rules[0] ^= 1,
        |p| p.payment.fee = 10_001,
        |p| p.payment.root[0] ^= 1,
        |p| p.payment.sealed[1][0] ^= 1,
        |p| p.versions[0] = 4,
    ];
    for (i, change) in changes.into_iter().enumerate() {
        let (mut s, mut p) = (store.clone(), good.clone());
        change(&mut p);
        book(&mut s, &p, counted(&p), &NET.0, &RULES).unwrap();
        assert_eq!(awaited(&s, &p.draft().id()), Some(false), "{i}");
        assert!(prove_with(&s, &p, e, same_as_first).is_err(), "{i}");
        assert_eq!(meta(&s).unwrap(), meta(&store).unwrap());
    }

    let mut s = store.clone();
    book(&mut s, good, counted(good), &NET.0, &RULES).unwrap();
    // Another copy of the sealed notes under the same slip.
    let mut p = good.clone();
    p.sealed.swap(0, 1);
    assert_eq!(p.draft().id(), good.draft().id());
    assert!(prove_with(&s, &p, e, same_as_first).is_err());
    // A bad proof, a verifier that differs, one that panics.
    let mut bad = e.clone();
    bad.tap.0[5_000] ^= 1;
    assert_eq!(
        prove_with(&s, good, &bad, same_as_first).unwrap_err(),
        PoolError::BadProof
    );
    let split = prove_with(&s, good, e, no).unwrap_err();
    assert_eq!(split, PoolError::Disagreement(Accepted::First));
    let split = prove_with(&s, good, &bad, |_, _, _| true).unwrap_err();
    assert_eq!(split, PoolError::Disagreement(Accepted::Second));
    let split = prove_with(&s, good, e, |_, _, _| panic!("hostile")).unwrap_err();
    assert_eq!(split, PoolError::Disagreement(Accepted::First));
    // After all that the good proof still counts, also when the root has
    // left the window.
    for _ in 0..state::ROOT_WINDOW + 2 {
        let c = Compact {
            nullifiers: [[0; 32]; 2],
            commitments: [[3; 32]; 2],
            sealed: good.sealed.clone(),
        };
        let none = Moves {
            into_pool: Amount::ZERO,
            out_of_pool: Amount::ZERO,
        };
        state::add_leaves(&mut s, &c, &none).unwrap();
        minute(&mut s);
    }
    assert!(!state::knows_root(
        &s,
        good.payment.tree,
        &good.payment.root
    ));
    prove_with(&s, good, e, same_as_first).unwrap();
}

/// Slips for notes that never were: booked at worst, and the pool pays
/// no fee for them.
#[test]
fn invented_notes_take_nothing_from_the_pool() {
    let (ana, eve) = (key(0), key(2));
    let (mut store, wa) = funded(&ana, &[700_000]);
    let real = go(
        &ana,
        &prepare(&wa, &ana, 1),
        &Request::new(&eve, &[8; 16]),
        1,
    );
    let notes = [1, 2].map(|i| bhram_slip::NoteKeys::derive(&[5; 32], &[i; 16]));
    let mut p = real.pay.clone();
    p.payment.spent = [notes[0].number(), notes[1].number()];
    let slip = pen().sign(p.draft(), [&notes[0], &notes[1]], 0).unwrap();
    let e = Evidence {
        sigs: slip.sigs,
        ..real.evidence.clone()
    };
    assert!(p.vote_form(&e).is_some());
    let before = meta(&store).unwrap();
    book(&mut store, &p, counted(&p), &NET.0, &RULES).unwrap();
    assert_eq!(
        prove_with(&store, &p, &e, same_as_first).unwrap_err(),
        PoolError::BadProof
    );
    assert_eq!(meta(&store).unwrap(), before);
    // Ana's note is untouched by it, and her signatures fit nothing else.
    assert!(p.vote_form(&real.evidence).is_none());
    book(&mut store, &real.pay, counted(&real.pay), &NET.0, &RULES).unwrap();
}

#[test]
fn a_tag_paid_twice_counts_once() {
    let ana = key(0);
    let to = Request::new(&ana, &[1; 16]);
    let mut w = PoolWallet::for_new_keys(ana.viewing_key().clone()).with_one_time(&ana);
    w.apply_compact(&paid_in(&ana, &to, 5));
    w.apply_compact(&paid_in(&ana, &to, 9));
    w.apply_compact(&paid_in(&ana, &to, 7));
    assert_eq!(w.balance().unwrap(), amt(9));
    // Spent once, the number is worth nothing for ever, also after a save.
    let number = w.notes().next().unwrap().nullifier;
    let mut spend = paid_in(&ana, &to, 0);
    spend.nullifiers[0] = number;
    w.apply_compact(&spend);
    let mut w = PoolWallet::from_bytes(&w.to_bytes(), ana.viewing_key().clone())
        .unwrap()
        .with_one_time(&ana);
    w.apply_compact(&paid_in(&ana, &to, 11));
    assert_eq!(w.balance().unwrap(), Amount::ZERO);
}

#[test]
fn the_pen_guards_the_wallet() {
    let (ana, ben) = (key(0), key(1));
    let (_, wa) = funded(&ana, &[700_000]);
    let p = prepare(&wa, &ana, 1);
    let mut pen = pen();
    let one = |amount: u64, now: Now, pen: &mut Pen<Disk>| {
        let to = Request::new(&ben, &[amount as u8; 16]);
        pay(&ana, &p, &to, amt(amount), &now, [0, 0], pen, &[2; 32]).map(|p| p.pay)
    };
    let first = one(5, now(), &mut pen).unwrap();
    assert_eq!(one(5, now(), &mut pen).unwrap(), first);
    assert!(one(6, now(), &mut pen).is_err());
    let mut fresh = Pen::new(Disk::default());
    fresh.restored_at(3);
    assert!(one(5, now(), &mut fresh).is_err());
    let later = Now {
        record: 147,
        last_epoch: 200,
        ..now()
    };
    assert!(one(5, later, &mut fresh).is_ok());
    assert_eq!(
        one(690_001, now(), &mut Pen::new(Disk::default())),
        Err(PoolError::NotEnough)
    );
}
