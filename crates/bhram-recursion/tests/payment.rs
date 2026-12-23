//! The leaf: a payment's circuit is satisfied exactly by a payment that fits its statement.
use bhram_recursion::block;
use bhram_recursion::field::K;
use bhram_recursion::gadget::Builder;
use bhram_recursion::payment::{circuit, example, Statement, Witness};
use bhram_recursion::pcs::{Level, Shape};
use bhram_recursion::prover::satisfied;
use bhram_recursion::verify::System;

fn sys() -> System {
    System { shape: Shape { log_len: 15, levels: vec![Level { kappa: 6, strata: 5, queries: 128, grind: 22 }] }, log_c: 13, pairs: 8, store: 2 }
}
fn good(s: &Statement, w: &Witness) -> bool {
    let (mut b, d) = circuit(Builder::new(), s, w);
    assert_eq!(d.each_ref().map(|x| b.eval(x)), s.digest(), "the digest of the 212 bytes");
    d.iter().for_each(|d| b.public(d));
    let b = b.finish(&sys()).expect("it fits");
    satisfied(&sys(), block::triple(), &b.entries, &b.z)
}

#[test]
fn a_payment_satisfies_the_leaf_and_each_rule_is_needed() {
    let (s, w) = example(5);
    assert_eq!(s.bytes().len(), 212);
    assert!(good(&s, &w));
    let no = |what: &str, f: &dyn Fn(&mut Statement, &mut Witness)| {
        let (mut s, mut w) = (s.clone(), w.clone());
        f(&mut s, &mut w);
        assert!(!good(&s, &w), "{what}");
    };
    no("root", &|s, _| s.root[9] ^= 1);
    no("tree", &|s, _| s.tree ^= 1);
    for i in 0..2 {
        no("nullifier", &|s, _| s.nullifiers[i][31] ^= 128);
        no("commitment", &|s, _| s.commitments[i][0] ^= 1);
        no("ask", &|_, w| w.spent[i].ask[3] ^= 1);
        no("nk", &|_, w| w.spent[i].nk[3] ^= 1);
        no("blinding", &|_, w| w.spent[i].blinding[23] ^= 1);
        no("position", &|_, w| w.spent[i].pos ^= 1);
        no("path", &|_, w| w.spent[i].path[27][5] ^= 1);
        no("owner", &|_, w| w.made[i].owner[5] ^= 1);
        no("made value", &|_, w| w.made[i].value ^= 1);
    }
    no("value in", &|s, _| s.value_in += 1);
    no("value out", &|s, _| s.value_out += 1);
    // both off by the same amount balance, and are another statement that is true
    let mut t = s.clone();
    t.value_in += 5;
    t.value_out += 5;
    assert!(good(&t, &w));
    // the context is in no rule, only in the digest
    let mut t = s.clone();
    t.context[0] ^= 1;
    assert!(good(&t, &w) && t.digest() != s.digest());
}

#[test]
fn a_dummy_needs_no_place_in_the_tree_and_values_stay_below_2_49() {
    use bhram_recursion::payment::keys;
    let (mut s, mut w) = example(5);
    let bk = |k: &[u8; 32], m: Vec<u8>| *blake3::keyed_hash(k, &m).as_bytes();
    let note = |o: &[u8; 32], v: u64, b: &[u8; 24]| bk(&keys().note, [&o[..], &v.to_le_bytes(), b].concat());
    // spent note 1 (value 9) becomes a dummy with any path; the made notes get 9 less
    let n = &mut w.spent[1];
    n.value = 0;
    n.path[4] = [7; 32];
    n.pos = 12345;
    let owner = bk(&keys().owner, [n.ask, n.nk].concat());
    let cm = note(&owner, 0, &n.blinding);
    s.nullifiers[1] = bk(&n.nk, [&cm[..], &n.pos.to_le_bytes(), &s.tree.to_le_bytes(), &[0; 24]].concat());
    w.made[1].value -= 9;
    s.commitments[1] = note(&w.made[1].owner, w.made[1].value, &w.made[1].blinding);
    assert!(good(&s, &w));
    // the same dummy with value 1 is not in the tree
    let n = &mut w.spent[1];
    n.value = 1;
    let cm = note(&owner, 1, &n.blinding);
    s.nullifiers[1] = bk(&n.nk, [&cm[..], &n.pos.to_le_bytes(), &s.tree.to_le_bytes(), &[0; 24]].concat());
    w.made[1].value += 1;
    s.commitments[1] = note(&w.made[1].owner, w.made[1].value, &w.made[1].blinding);
    assert!(!good(&s, &w));
    // a made value of 2^49, and value_in to pay for it
    let (mut s, mut w) = example(5);
    let more = (1u64 << 49) - w.made[0].value;
    w.made[0].value += more;
    s.value_in += more;
    s.commitments[0] = note(&w.made[0].owner, w.made[0].value, &w.made[0].blinding);
    let r = std::panic::catch_unwind(|| good(&s, &w));
    assert!(!matches!(r, Ok(true)));
    let _ = K::ONE;
}
