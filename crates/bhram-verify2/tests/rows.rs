//! The constraints of section 4, as this crate reads them, on every row of
//! traces built from section 1: honest witnesses satisfy all of them, the
//! free runs of 4.5 are free, and false witnesses fail.

#[path = "support/witness.rs"]
mod witness;

use bhram_verify2::air::{self, ROWS};
use bhram_verify2::field::F;
use witness::*;

fn ok(w: &Witness) -> bool {
    let b = build(w);
    let f = failures(&b.trace, &b.pubv);
    if !f.is_empty() {
        eprintln!("first failures (row, constraint): {:?}", &f[..f.len().min(8)]);
    }
    f.is_empty()
}

#[test]
fn honest_witnesses_satisfy_every_row() {
    let w = sample();
    assert!(ok(&w));
    // Two dummies, value entering.
    let mut d = sample();
    for i in d.inputs.iter_mut() {
        i.real = false;
        i.value = 0;
    }
    d.outputs[0].value = 3;
    d.outputs[1].value = 2;
    d.value_in = 5;
    d.value_out = 0;
    assert!(ok(&d));
    // Largest values, and the carry y of constraint 34 at +2 and -2.
    let top = (1u64 << 49) - 1;
    let mut big = sample();
    big.inputs[0].value = top;
    big.inputs[1].value = top;
    big.outputs[0].value = top;
    big.outputs[1].value = top;
    big.value_in = 0;
    big.value_out = 0;
    assert!(ok(&big));
    big.value_out = 1;
    assert!(!ok(&big));
    let low = (1u64 << 25) - 1;
    let mut up = sample();
    up.inputs[0].value = low;
    up.inputs[1].value = low;
    up.value_in = low;
    up.outputs[0].value = 1 << 25;
    up.outputs[1].value = 1 << 25;
    up.value_out = (1 << 25) - 3;
    assert!(ok(&up));
    let mut down = sample();
    down.inputs[0].value = 1 << 25;
    down.inputs[1].value = 1 << 25;
    down.value_in = 1 << 25;
    down.outputs[0].value = low;
    down.outputs[1].value = low;
    down.value_out = (1 << 25) + 2;
    assert!(ok(&down));
    down.value_out += 1 << 25;
    assert!(!ok(&down));
    // Highest position, other tree number.
    let mut p = sample();
    p.inputs[1].pos = (1 << 28) - 1;
    p.tree = 0xFFFF_FFFF;
    assert!(ok(&p));
}

#[test]
fn free_runs_of_section_4_5_are_free() {
    let b = build(&sample());
    let table = air::table();
    let check = |t: &Trace| failures(t, &b.pubv).is_empty();
    // nk in slot 0.
    let mut t = b.trace.clone();
    for r in 0..32 {
        for j in 0..16 {
            t[r][312 + j] = F::new(12345 + j as u64);
        }
    }
    assert!(check(&t));
    // pos in OWNER, NOTE, NULL and output slots, each by itself.
    for s in [0usize, 1, 2, 31, 32, 33, 62, 63] {
        let mut t = b.trace.clone();
        for r in 0..32 {
            t[32 * s + r][329] = F::new(777 + s as u64);
        }
        assert!(check(&t), "pos in slot {s}");
    }
    // real in slots 62 and 63, the same in both.
    let mut t = b.trace.clone();
    for r in 32 * 62..ROWS {
        t[r][332] = F::ONE;
    }
    assert!(check(&t));
    let _ = table;
}

#[test]
fn false_witnesses_fail() {
    // A dummy that carries value.
    let mut w = sample();
    w.inputs[0].real = false;
    w.outputs[0].value += 0; // balance as before: 700 still counted
    assert!(!ok(&w));
    // One unit more made than spent.
    let mut w = sample();
    w.outputs[1].value += 1;
    assert!(!ok(&w));
    // An output of 2^49.
    let mut w = sample();
    w.outputs[0].value = 1 << 49;
    w.inputs[0].value = (1 << 49) - 1;
    w.inputs[1].value = 1;
    w.outputs[1].value = 0;
    w.value_out = 0;
    assert!(!ok(&w));
}

#[test]
fn a_position_of_2_to_the_28_or_more_fails() {
    // The trace builder takes 28 path bits; put pos + 2^28 into the hashed
    // message of NULL and nothing else.
    let w = sample();
    let mut b = build(&w);
    let s = 31 + 2; // NULL of input 1
    let pos = w.inputs[1].pos as u64 + (1 << 28);
    // word 8 of the message: bits in row 1 columns 0..31, limbs in m[8].
    for r in 0..32 {
        b.trace[32 * s + r][280 + 16] = F::new(pos & 0xFFFF);
        b.trace[32 * s + r][280 + 17] = F::new(pos >> 16);
    }
    b.trace[32 * s + 1][28] = F::ONE;
    let f = failures(&b.trace, &b.pubv);
    assert!(!f.is_empty());
}
