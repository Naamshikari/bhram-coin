//! Proofs of a small circuit: accepted natively and as a circuit; damage and lies refused.
use bhram_recursion::block;
use bhram_recursion::field::K;
use bhram_recursion::gadget::{Group, Var, add, constant, lc, scale, Built, Builder, Circuit, Lc};
use bhram_recursion::pcs::{Level, Shape};
use bhram_recursion::prover::{prove, prove_fold, satisfied};
use bhram_recursion::table::{Entry, Table};
use bhram_recursion::verify::*;

fn sys() -> System {
    let v = |kappa, strata, queries| Level { kappa, strata, queries, grind: 3 };
    System { shape: Shape { log_len: 12, levels: vec![v(4, 6, 12), v(3, 4, 9)] }, log_c: 8, pairs: 8, store: 1 }
}
/// H(x) with x = the 9 words i s, a node with a swap, a product and a sum of ten products.
fn build(s: u64) -> (Builder, Vec<u64>) {
    let mut b = Builder::new();
    let w: Vec<u64> = (0..9).map(|i| (i + 1u64).wrapping_mul(s | 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)).collect();
    let x: Vec<Lc> = w.iter().map(|w| lc(b.alloc(K(*w)))).collect();
    let h = b.hash(&x);
    let bytes: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
    let real = blake3::hash(&bytes);
    let hv: Vec<u8> = h.iter().flat_map(|l| b.eval(l).0.to_le_bytes()).collect();
    assert_eq!(hv, real.as_bytes());
    let bit = lc(b.bit(s & 1 == 1));
    let sib: [Lc; 4] = std::array::from_fn(|i| x[i].clone());
    let n = b.compress(&[0, 1, 2, 3].map(|i| constant(K(block::IV[2 * i] as u64 | (block::IV[2 * i + 1] as u64) << 32))), &std::array::from_fn(|i| if i < 4 { h[i].clone() } else { sib[i - 4].clone() }), Some(&bit), 0, 64, 11);
    let (l, r) = if s & 1 == 1 { (&bytes[..32], &hv[..]) } else { (&hv[..], &bytes[..32]) };
    let nv: Vec<u8> = n[..4].iter().flat_map(|l| b.eval(l).0.to_le_bytes()).collect();
    assert_eq!(nv, blake3::hash(&[l, r].concat()).as_bytes());
    let pairs: Vec<(Lc, Lc)> = (0..10).map(|i| (x[i % 9].clone(), add(&n[i % 8], &scale(&x[1], K(5))))).collect();
    let d = b.dot(&pairs);
    let e = b.dot(&[(d.clone(), d.clone()), (constant(K(3)), d)]);
    let public = [e, n[0].clone(), n[5].clone(), constant(K(77))];
    let values = public.iter().map(|p| b.eval(p).0).collect();
    public.iter().for_each(|p| b.public(p));
    (b, values)
}
fn built(s: u64) -> (Built, Vec<u64>) {
    let (b, p) = build(s);
    (b.finish(&sys()).expect("it fits"), p)
}
fn table(e: Vec<Entry>) -> Table {
    Table::new(Dims { cols: 14, rows: 14 }, block::triple(), vec![e]).unwrap()
}
fn check(sys: &System, t: &Table, id: u64, public: &[u64], proof: &[u64]) -> Result<(), Refused> {
    let mut n = Native::new(proof);
    let f = id_factors(&mut n, id);
    let h = [0, 1, 2, 3].map(|i| K(public[i]));
    let left = verify(&mut n, sys, &K(id), f, &h)?;
    n.done()?;
    t.decide(&left.claims)
}
const SEED: [u64; 4] = [1, 2, 3, 4];

#[test]
fn a_proof_passes_and_any_damage_is_refused() {
    let (b, p) = built(6);
    let s = sys();
    assert!(satisfied(&s, block::triple(), &b.entries, &b.z));
    let proof = prove(&s, block::triple(), &b.entries, 1, &b.z, &SEED);
    assert_eq!(proof.len(), s.proof_words());
    let t = table(b.entries);
    assert_eq!(check(&s, &t, 1, &p, &proof), Ok(()));
    // another statement, another circuit number, another length
    for i in 0..4 {
        let mut q = p.clone();
        q[i] ^= 1;
        assert!(check(&s, &t, 1, &q, &proof).is_err());
    }
    assert!(check(&s, &t, 2, &p, &proof).is_err());
    for n in (0..proof.len()).step_by(37) {
        assert_eq!(check(&s, &t, 1, &p, &proof[..n]).err().map(|_| ()), Some(()));
    }
    let mut long = proof.clone();
    long.push(0);
    assert_eq!(check(&s, &t, 1, &p, &long), Err(Refused::Length));
    // one bit of every word
    for i in 0..proof.len() {
        let mut d = proof.clone();
        d[i] ^= 1 << (i % 64);
        assert!(check(&s, &t, 1, &p, &d).is_err(), "word {i}");
    }
}

#[test]
fn a_wrong_witness_is_refused() {
    let (b, p) = built(6);
    let s = sys();
    let t = table(b.entries.clone());
    let base = s.base();
    // a message word, a carry, the output, the swap bit's word, the last hash block (empty), a glue word
    for (at, bit) in [(0usize, 5u32), (30, 9), (250, 0), (2 * 256 + 21, 63), (base - 256 + 40, 1), (base + 5, 3), (base, 0), (base + 2, 1)] {
        let mut z = b.z.clone();
        z[at].0 ^= 1 << bit;
        assert!(!satisfied(&s, block::triple(), &b.entries, &z), "word {at}");
        let proof = prove(&s, block::triple(), &b.entries, 1, &z, &SEED);
        assert!(check(&s, &t, 1, &p, &proof).is_err(), "word {at}");
    }
    // a word that no constraint has may be anything
    let mut z = b.z.clone();
    let last = z.len() - 1;
    z[last] = K(99);
    let proof = prove(&s, block::triple(), &b.entries, 1, &z, &SEED);
    assert_eq!(check(&s, &t, 1, &p, &proof), Ok(()));
}

#[test]
fn matrices_that_differ_are_noticed() {
    let (b, p) = built(6);
    let s = sys();
    let proof = prove(&s, block::triple(), &b.entries, 1, &b.z, &SEED);
    for m in 0..=16u8 {
        if let Some(i) = b.entries.iter().position(|e| e.m == m) {
            let mut e = b.entries.clone();
            e[i].k += K(4);
            assert_eq!(check(&s, &table(e), 1, &p, &proof), Err(Refused::Matrix));
        }
    }
}

#[test]
fn the_verifier_as_a_circuit_agrees_and_does_not_depend_on_values() {
    let s = sys();
    let big = System {
        shape: Shape { log_len: 19, levels: vec![Level { kappa: 6, strata: 7, queries: 200, grind: 0 }] },
        log_c: 16,
        pairs: 8,
        store: 2,
    };
    let mut entries = vec![];
    for seed in [6u64, 7] {
        let (b, p) = built(seed);
        let proof = prove(&s, block::triple(), &b.entries, 1, &b.z, &[seed; 4]);
        let mut c = Circuit::new(&proof);
        let f = id_factors(&mut c, 1);
        let id = constant(K(1));
        let h: [Lc; 4] = std::array::from_fn(|i| lc(c.b.alloc(K(p[i]))));
        let left = verify(&mut c, &s, &id, f, &h).unwrap();
        c.done().unwrap();
        // the claims left have the native values
        let mut n = Native::new(&proof);
        let nf = id_factors(&mut n, 1);
        let nl = verify(&mut n, &s, &K(1), nf, &[0, 1, 2, 3].map(|i| K(p[i]))).unwrap();
        for (a, b) in left.claims.iter().zip(&nl.claims) {
            assert_eq!([0, 1, 2].map(|i| c.b.eval(&a.value[i])), b.value);
        }
        // a damaged proof stops the building
        let mut d = proof.clone();
        d[40] ^= 1;
        let mut c2 = Circuit::new(&d);
        let f2 = id_factors(&mut c2, 1);
        let h2: [Lc; 4] = std::array::from_fn(|i| lc(c2.b.alloc(K(p[i]))));
        assert!(verify(&mut c2, &s, &id, f2, &h2).is_err());
        let mut b = c.b;
        h.iter().for_each(|h| b.public(h));
        println!("verifier of 2^12 words: {:?}", b.size());
        let built = b.finish(&big).expect("it fits");
        assert!(satisfied(&big, block::triple(), &built.entries, &built.z));
        entries.push(built.entries);
    }
    assert!(entries[0] == entries[1], "the circuit depends on the proof");
    // built from nothing it is the same
    let mut c = Circuit::lenient(&[]);
    let f = id_factors(&mut c, 1);
    let h: [Lc; 4] = std::array::from_fn(|_| lc(c.b.alloc(K(0))));
    verify(&mut c, &s, &constant(K(1)), f, &h).unwrap();
    let mut b = c.b;
    h.iter().for_each(|h| b.public(h));
    assert!(b.finish(&big).expect("it fits").entries == entries[0]);
}

#[test]
fn claims_are_folded_into_one() {
    let (b, p) = built(6);
    let s = sys();
    // a claim's type has the stream's lifetime, so all streams here live for ever
    let proof: &'static [u64] = prove(&s, block::triple(), &b.entries, 1, &b.z, &SEED).leak();
    let t = table(b.entries);
    let mut n = Native::new(proof);
    let f = id_factors(&mut n, 1);
    let mut left = verify(&mut n, &s, &K(1), f, &[0, 1, 2, 3].map(|i| K(p[i]))).unwrap();
    let state = left.state;
    let states = [&state, &state];
    let words: &'static [u64] = prove_fold(&t, &states, &left.claims).leak();
    let run = |w: &'static [u64], claims: &[Claim<Native<'static>>]| {
        let mut n = Native::new(w);
        let a = fold(&mut n, t.dims, &states, claims)?;
        n.done()?;
        t.decide(&[a.claim(t.dims)])
    };
    assert_eq!(run(words, &left.claims), Ok(()));
    for i in 0..words.len() {
        let mut d = words.to_vec();
        d[i] ^= 1 << (i % 64);
        assert!(run(d.leak(), &left.claims).is_err(), "word {i}");
    }
    // a false claim, folded by an honest prover
    for i in 0..2 {
        left.claims[i].value[1] += K(1);
        let words: &'static [u64] = prove_fold(&t, &states, &left.claims).leak();
        assert!(run(words, &left.claims).is_err());
        left.claims[i].value[1] += K(1);
    }
}

/// Each group of constraints of the verifier's circuit is needed: a lie for each that no other group notices.
/// (`Point` has none: no one finds a transcript whose challenge is one of 64 points in 2^192.)
#[test]
fn each_group_of_the_verifiers_constraints_is_needed() {
    let s = sys();
    let (b, p) = built(6);
    let t = table(b.entries.clone());
    let h = |c: &mut Circuit, p: &[u64]| -> [Lc; 4] { std::array::from_fn(|i| lc(c.b.alloc(K(p[i])))) };
    let circuit = |proof: &[u64], sys: &System| {
        let mut c = Circuit::lenient(proof);
        let f = id_factors(&mut c, 1);
        let h = h(&mut c, &p);
        let left = verify(&mut c, sys, &constant(K(1)), f, &h).unwrap();
        c.done().unwrap();
        (c, left)
    };
    let of = |proof: &[u64], sys: &System| circuit(proof, sys).0.b.violated().into_iter().collect::<Vec<_>>();
    let good = prove(&s, block::triple(), &b.entries, 1, &b.z, &SEED);
    assert_eq!(of(&good, &s), []);
    let with = |at: usize, bit: u32| {
        let mut z = b.z.clone();
        z[at].0 ^= 1 << bit;
        prove(&s, block::triple(), &b.entries, 1, &z, &SEED)
    };
    // provers that open truly what they committed: a glue word, a carry that no glue has
    assert_eq!(of(&with(s.base() + 5, 3), &s), [Group::Check(Refused::Glue)]);
    assert_eq!(of(&with(30, 9), &s), [Group::Check(Refused::Bits)]);
    // a prover without the work
    let mut idle = s.clone();
    idle.shape.levels.iter_mut().for_each(|l| l.grind = 0);
    let lazy = prove(&idle, block::triple(), &b.entries, 1, &b.z, &SEED);
    assert_eq!(of(&lazy, &idle), []);
    assert_eq!(of(&lazy, &s), [Group::Check(Refused::Grinding)]);
    // another salt in the last level
    let tail = 6 * s.shape.left(1) as usize + 3;
    let mut d = good.clone();
    let l = &s.shape.levels[1];
    assert!(l.queries == 9 && l.depth() - l.strata == 4);
    let end = d.len() - tail - 4 * 3 - (l.queries - 1) * (4 + s.shape.width(1) + 16);
    d[end - 16 - s.shape.width(1) - 4] ^= 1;
    assert_eq!(of(&d, &s), [Group::Check(Refused::Tree)]);
    // the last round changed, and the matrices' value given truly for the new point
    let mut d = good.clone();
    let n = d.len();
    d[n - 9] ^= 1;
    let left = circuit(&d, &s).1;
    let mut nat = Native::new(&good);
    let f = id_factors(&mut nat, 1);
    let mut claims = verify(&mut nat, &s, &K(1), f, &[0, 1, 2, 3].map(|i| K(p[i]))).unwrap().claims;
    let c = circuit(&d, &s).0;
    claims[0].col.eq = left.claims[0].col.eq.iter().map(|x| [0, 1, 2].map(|i| c.b.eval(&x[i]))).collect();
    let g = t.value(&claims[0]);
    (0..3).for_each(|i| d[n - 3 + i] = g.0[i].0);
    assert_eq!(of(&d, &s), [Group::Check(Refused::Table)]);

    // words that a prover of the outer circuit may choose. A word that is not a bit: two high bits of an
    // index, which nothing else has, with the same sum
    let (mut c, _) = circuit(&good, &s);
    let bits = c.b.bits_with_no_other_use();
    assert!(!bits.is_empty());
    let (lo, hi) = bits[0];
    let (x, y) = (c.b.value(lo), c.b.value(hi));
    c.b.set(lo, x + K(2));
    c.b.set(hi, y + K(1));
    assert_eq!(c.b.violated().into_iter().collect::<Vec<_>>(), [Group::Bit]);
    // what follows a proof in a merge: a hash of its state, public; a product, public
    let outer = || {
        let (mut c, left) = circuit(&good, &s);
        let d = c.b.hash(&left.state);
        d.iter().for_each(|d| c.b.public(d));
        let x = c.b.dot(&[(left.state[0].clone(), left.state[1].clone())]);
        c.b.public(&x);
        assert_eq!(c.b.violated().len(), 0);
        (c.b, x[0].0)
    };
    let of = |b: &Builder| b.violated().into_iter().collect::<Vec<_>>();
    // that hash with another counter: a true compression, and its output is what is public
    let (mut b, _) = outer();
    let u = b.size().blocks as u32 - 1;
    let w: [u64; 256] = std::array::from_fn(|j| b.value(Var::Hash(u, j as u8)).0);
    let cv: Vec<u32> = w[8..12].iter().flat_map(|w| [*w as u32, (w >> 32) as u32]).collect();
    let new = block::fill_swapped(w[..8].try_into().unwrap(), false, cv.try_into().unwrap(), 1, w[21] as u32, (w[21] >> 32) as u32);
    assert_ne!(new[248..252], w[248..252]);
    (0..=255u8).for_each(|j| b.set(Var::Hash(u, j), K(new[j as usize])));
    (0..4u8).for_each(|i| b.set(Var::Public(i), K(new[248 + i as usize])));
    assert_eq!(of(&b), [Group::Wire]);
    // a false product, and a false public word
    let (mut b, x) = outer();
    let k = b.value(x) + K(1);
    b.set(x, k);
    b.set(Var::Public(4), k);
    assert_eq!(of(&b), [Group::Value]);
    let (mut b, _) = outer();
    let k = b.value(Var::Public(2)) + K(1);
    b.set(Var::Public(2), k);
    assert_eq!(of(&b), [Group::Public]);

    // the fold: its last value
    let state = [K(5); 4];
    let words = prove_fold(&t, &[&state], &claims[1..]);
    for bad in [false, true] {
        let mut w = words.clone();
        if bad {
            *w.last_mut().unwrap() ^= 1;
        }
        let mut c = Circuit::lenient(&good);
        c.then(&w);
        let f = id_factors(&mut c, 1);
        let h = h(&mut c, &p);
        let left = verify(&mut c, &s, &constant(K(1)), f, &h).unwrap();
        let st = state.map(constant);
        fold(&mut c, t.dims, &[&st], &left.claims[1..]).unwrap();
        c.done().unwrap();
        assert_eq!(c.b.violated().into_iter().collect::<Vec<_>>(), if bad { vec![Group::Check(Refused::Fold)] } else { vec![] });
    }
}
