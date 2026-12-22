//! Real records: honest ones hold, and nothing about one can be moved,
//! dropped, added or reordered. Needs --release, about 3 GB and minutes.
#![cfg(not(debug_assertions))]
mod common;
use bhram_fold::epoch::*;
use bhram_fold::history::{self, EpochProofs, RETENTION_BLOCKS};
use bhram_fold::system::{security, Key};
use bhram_private::circuit::Statement;
use bhram_private::proof::Proof;
use common::*;
use std::sync::OnceLock;

struct Setup {
    compactor: Compactor,
    key: Key,
    payments: Vec<Payment>,
    proofs: Vec<Proof>,
    record: Record,
}
const EPOCH: u64 = 5;
const FIRST: u32 = 1;

fn pays(n: u64) -> (Vec<Payment>, Vec<Proof>) {
    (0..n)
        .map(|i| {
            let (statement, proof) = payment(i + 1);
            (Payment { id: bytes(&mut rng(i + 100)), statement }, proof)
        })
        .unzip()
}

fn setup() -> &'static Setup {
    static S: OnceLock<Setup> = OnceLock::new();
    S.get_or_init(|| {
        let (payments, proofs) = pays(3);
        let compactor = Compactor::new(2).unwrap();
        let key = compactor.key().unwrap();
        let proofs_of: Vec<_> = proofs[1..3].iter().collect();
        let record = compactor.compress(EPOCH, FIRST, &payments[1..3], &proofs_of).unwrap();
        Setup { compactor, key, payments, proofs, record }
    })
}
fn checker(s: &Setup) -> Checker {
    Checker::new(&[(2, s.key.clone())]).unwrap()
}

#[test]
fn a_record_fits_one_list_of_payments_only() {
    let s = setup();
    let c = checker(s);
    let good = &s.payments[1..3];
    c.check(&s.record, good).unwrap();
    check_directly(good, &[&s.proofs[1], &s.proofs[2]]).unwrap();

    // Another list: swapped, repeated, shorter, longer, replaced.
    let [a, b] = [&good[0], &good[1]];
    let other = &s.payments[0];
    for list in [vec![b, a], vec![a, a], vec![b, b], vec![a, other], vec![other, b]] {
        let list: Vec<Payment> = list.into_iter().cloned().collect();
        assert_eq!(c.check(&s.record, &list), Err(FoldError::BadProof));
    }
    let three = [good, std::slice::from_ref(other)].concat();
    for list in [&good[..1], &three[..], &[]] {
        assert_eq!(c.check(&s.record, list), Err(FoldError::Coverage));
    }
    // Another count in the record, with a list to match.
    let one = Record { count: 1, ..s.record.clone() };
    assert_eq!(c.check(&one, &good[..1]), Err(FoldError::BadProof));
    let three_r = Record { count: 3, ..s.record.clone() };
    assert_eq!(c.check(&three_r, &three), Err(FoldError::Count));
    // Another place.
    let moved = Record { first: FIRST + 1, ..s.record.clone() };
    assert_eq!(c.check(&moved, good), Err(FoldError::BadProof));
    let moved = Record { epoch: EPOCH + 1, ..s.record.clone() };
    assert_eq!(c.check(&moved, good), Err(FoldError::BadProof));
}

#[test]
fn every_public_value_is_bound() {
    let s = setup();
    let c = checker(s);
    let good = &s.payments[1..3];
    let flip = |mut d: [u8; 32], at: usize| {
        d[at] ^= 1 << (at % 8);
        d
    };
    for which in 0..2 {
        let p = &good[which];
        let st = &p.statement;
        let mut changed: Vec<Payment> = Vec::new();
        let mut with = |statement: Statement| changed.push(Payment { statement, ..p.clone() });
        with(Statement { tree: st.tree ^ 1, ..st.clone() });
        with(Statement { tree: st.tree ^ 1 << 20, ..st.clone() });
        with(Statement { value_in: st.value_in + 1, ..st.clone() });
        with(Statement { value_out: st.value_out + 1, ..st.clone() });
        with(Statement { value_out: st.value_out + (1 << 30), ..st.clone() });
        with(Statement { nullifiers: [st.nullifiers[1], st.nullifiers[0]], ..st.clone() });
        with(Statement { commitments: [st.commitments[1], st.commitments[0]], ..st.clone() });
        for at in [0, 13, 31] {
            let (n, m) = (st.nullifiers, st.commitments);
            with(Statement { root: flip(st.root, at), ..st.clone() });
            with(Statement { context: flip(st.context, at), ..st.clone() });
            with(Statement { nullifiers: [flip(n[0], at), n[1]], ..st.clone() });
            with(Statement { nullifiers: [n[0], flip(n[1], at)], ..st.clone() });
            with(Statement { commitments: [flip(m[0], at), m[1]], ..st.clone() });
            with(Statement { commitments: [m[0], flip(m[1], at)], ..st.clone() });
        }
        for at in 0..32 {
            changed.push(Payment { id: flip(p.id, at), ..p.clone() });
        }
        for p in changed {
            let mut list = good.to_vec();
            list[which] = p;
            assert_eq!(c.check(&s.record, &list), Err(FoldError::BadProof));
        }
    }
}

#[test]
fn other_systems_versions_and_keys_are_refused() {
    let s = setup();
    let good = &s.payments[1..3];
    let c = checker(s);
    for (system, version) in [(HASH_STARK, 0), (HASH_STARK, VERSION + 1), (0, VERSION), (2, VERSION)] {
        let r = Record { system, version, ..s.record.clone() };
        assert_eq!(c.check(&r, good), Err(FoldError::UnknownSystem));
    }
    let mut key = s.key.clone();
    key.fixed[7] ^= 1;
    let wrong = Checker::new(&[(2, key)]).unwrap();
    assert_eq!(wrong.check(&s.record, good), Err(FoldError::BadProof));
    for table in 0..6 {
        for up in [true, false] {
            let mut key = s.key.clone();
            key.log_rows[table] = if up { key.log_rows[table] + 1 } else { key.log_rows[table] - 1 };
            let wrong = Checker::new(&[(2, key)]).unwrap();
            assert_eq!(wrong.check(&s.record, good), Err(FoldError::BadProof), "table {table}");
        }
    }
    // The same key under another size's name: the transcript differs.
    let wrong = Checker::new(&[(4, s.key.clone())]).unwrap();
    assert_eq!(wrong.check(&s.record, good), Err(FoldError::BadProof));
}

#[test]
fn damaged_records_are_refused_without_a_panic() {
    let s = setup();
    let c = checker(s);
    let good = &s.payments[1..3];
    let n = s.record.proof.len();
    for at in (0..n).step_by(n / 120) {
        let mut r = s.record.clone();
        r.proof[at] ^= 1 << (at % 8);
        assert_eq!(c.check(&r, good), Err(FoldError::BadProof), "byte {at}");
        r.proof.truncate(at);
        assert_eq!(c.check(&r, good), Err(FoldError::BadProof), "cut at {at}");
    }
    let mut r = s.record.clone();
    r.proof.push(0);
    assert_eq!(c.check(&r, good), Err(FoldError::BadProof));
    r.proof.resize(MAX_RECORD_PROOF + 1, 0);
    assert_eq!(c.check(&r, good), Err(FoldError::BadProof));
}

#[test]
fn the_compactor_refuses_bad_raw_proofs() {
    let s = setup();
    let (p, q) = (&s.payments, &s.proofs);
    let swap = s.compactor.compress(0, 0, &p[..2], &[&q[1], &q[0]]);
    assert_eq!(swap, Err(FoldError::BadRawProof(0)));
    let mut bad = q[1].clone();
    bad.0[5000] ^= 1;
    assert_eq!(s.compactor.compress(0, 0, &p[..2], &[&q[0], &bad]), Err(FoldError::BadRawProof(1)));
    assert_eq!(s.compactor.compress(0, 0, &p[..2], &[&q[0]]), Err(FoldError::Count));
    assert_eq!(s.compactor.compress(0, 0, &[], &[]), Err(FoldError::Count));
    assert_eq!(check_directly(&p[..2], &[&q[1], &q[0]]), Err(FoldError::BadRawProof(0)));
}

/// Payments never wait for records, and proofs go only when covered.
#[test]
fn history_keeps_what_is_not_covered() {
    let s = setup();
    let c = checker(s);
    let mut h = EpochProofs::new(EPOCH);
    assert!(h.add(s.payments[0].clone(), s.proofs[1].clone()).is_err());
    for (p, q) in s.payments.iter().zip(&s.proofs) {
        h.add(p.clone(), q.clone()).unwrap();
    }
    assert_eq!(h.accept(&c, s.record.clone()), Err(FoldError::Coverage), "still open");
    h.close(1000);
    let end = 1000 + RETENTION_BLOCKS;
    assert_eq!(h.prune(end * 2), 0, "nothing covered, nothing dropped");
    let mut wrong = s.record.clone();
    wrong.proof[9000] ^= 1;
    assert_eq!(h.accept(&c, wrong), Err(FoldError::BadProof));
    let far = Record { first: 2, ..s.record.clone() };
    assert_eq!(h.accept(&c, far), Err(FoldError::Coverage));
    let wrap = Record { first: u32::MAX, ..s.record.clone() };
    assert_eq!(h.accept(&c, wrap), Err(FoldError::Coverage));
    assert_eq!(h.prune(end * 2), 0, "wrong records cover nothing");
    h.accept(&c, s.record.clone()).unwrap();
    h.accept(&c, s.record.clone()).unwrap();
    assert_eq!(h.records().len(), 1);
    assert_eq!(h.prune(end - 1), 0, "inside the window");
    assert_eq!(h.prune(end), 2);
    assert!(h.raw(0).is_some() && h.raw(1).is_none() && h.raw(2).is_none());
    let (first, payments, _) = h.uncovered(8).unwrap();
    assert_eq!((first, payments.len()), (0, 1));

    // A new node.
    let r = std::slice::from_ref(&s.record);
    let raw = [Some(s.proofs[0].clone()), None, None];
    history::sync(&c, EPOCH, &s.payments, r, &raw).unwrap();
    assert!(history::sync(&c, EPOCH, &s.payments, &[], &raw).is_err());
    assert!(history::sync(&c, EPOCH, &s.payments, r, &[None, None, None]).is_err());
    assert!(history::sync(&c, EPOCH + 1, &s.payments, r, &raw).is_err());
    let wrong = [Some(s.proofs[1].clone()), None, None];
    assert!(history::sync(&c, EPOCH, &s.payments, r, &wrong).is_err());
    let all: Vec<_> = s.proofs.iter().cloned().map(Some).collect();
    history::sync(&c, EPOCH, &s.payments, &[], &all).unwrap();
}

#[test]
fn at_least_100_proven_bits() {
    let s = setup();
    let (unique, johnson) = security(&SETTINGS, &s.key.log_rows);
    let [batch, fold, query, old] = bhram_fold::system::security_2020(&SETTINGS, &s.key.log_rows);
    println!("size 2: {unique:.1} unique decoding, {johnson:.1} up to Johnson, {old:.1} by the bound of 2020 (batching {batch:.1}, folding {fold:.1}, queries {query:.1})");
    assert!(johnson >= 100.0 && old >= 100.0);
}
