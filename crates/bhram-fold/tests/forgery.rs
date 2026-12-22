//! A compactor that lies: it skips its own checks, fills the circuit from
//! false or altered pool proofs, and runs the real prover.
#![cfg(not(debug_assertions))]
mod common;
use bhram_fold::check;
use bhram_fold::epoch::*;
use bhram_fold::system::public_values;
use bhram_fold::tables::{self, Matrix};
use bhram_fold::wires::{Builder, Pin, Program, Values, F};
use bhram_private::circuit::Statement;
use bhram_private::proof::{self, Proof};
use bhram_private::trace;
use common::*;
use p3_field::PrimeCharacteristicRing;
use p3_matrix::Matrix as _;
use std::collections::BTreeSet;
use std::sync::OnceLock;

fn compactor() -> &'static Compactor {
    static C: OnceLock<Compactor> = OnceLock::new();
    C.get_or_init(|| Compactor::new(1).unwrap())
}
fn outputs(p: &Program, v: &Values) -> Vec<Vec<F>> {
    let words: Vec<u32> = p
        .public
        .iter()
        .map(|p| match p {
            Pin::Make(w) | Pin::Read(w) => v.words[*w as usize],
            Pin::None => 0,
        })
        .collect();
    public_values(&words)
}
/// Whether the filled tables satisfy every constraint and both buses.
fn holds(p: &Program, v: &Values) -> bool {
    let (airs, traces) = (tables::prover_side(p), tables::traces(p, v));
    let public = outputs(p, v);
    check::constraints(&airs, &traces, &public).is_none() && check::buses(&airs, &traces, &public)
}

/// 100 coins from nothing: every step of a real proof, for a false trace.
fn false_payment() -> (Statement, Proof) {
    let (s, w) = honest(9, [700, 300, 700, 400], 0, 0);
    let t = trace::generate(&w, s.tree, 0, 0);
    let p = proof::prove_trace(&s, t, [3; 32]).unwrap();
    assert!(bhram_private::second::verify(&s, &p).is_err());
    (s, p)
}

#[test]
fn the_circuit_refuses_what_the_native_check_refuses() {
    let c = compactor();
    let try_it = |statement: &Statement, proof: &Proof| -> bool {
        let p = Payment { id: [1; 32], statement: statement.clone() };
        let native = bhram_private::second::verify(statement, proof).is_ok();
        let circuit = match c.run_unchecked(0, 0, &[p], &[proof]) {
            Ok((program, values)) => holds(&program, &values),
            Err(_) => false,
        };
        assert_eq!(native, circuit);
        native
    };
    let (s, p) = payment(1);
    assert!(try_it(&s, &p));
    let (fs, fp) = false_payment();
    assert!(!try_it(&fs, &fp));
    let more = Statement { value_out: s.value_out - 1, ..s.clone() };
    assert!(!try_it(&more, &p));
    // One value each in the claims, the roots, the openings, the salts,
    // the paths, the folding, the final polynomial and the witnesses.
    let mut refused = 0;
    let n = p.0.len();
    for at in (40..n).step_by(n / 24) {
        let mut bad = p.clone();
        bad.0[at] ^= 1;
        if postcard::from_bytes::<proof::RawProof>(&bad.0).is_ok() {
            assert!(!try_it(&s, &bad), "byte {at}");
            refused += 1;
        }
    }
    println!("{refused} damaged proofs reached the circuit and were refused");
    assert!(refused >= 8);
}

/// The whole way: the real outer prover on the false payment.
#[test]
fn a_record_for_a_false_payment_is_refused() {
    let c = compactor();
    let checker = Checker::new(&[(1, c.key().unwrap())]).unwrap();
    let record = |proof| Record { system: HASH_STARK, version: VERSION, epoch: 0, first: 0, count: 1, proof };
    let (s, p) = false_payment();
    let list = [Payment { id: [1; 32], statement: s }];
    let (program, values) = c.run_unchecked(0, 0, &list, &[&p]).unwrap();
    let traces = tables::traces(&program, &values);
    let forged = c.prover().prove_traces(&traces, &outputs(&program, &values)).unwrap();
    assert_eq!(checker.check(&record(forged), &list), Err(FoldError::BadProof));

    // The honest payment beside it, by the same path, is accepted; with
    // the false payment's public output it is not.
    let (s, p) = payment(1);
    let good = [Payment { id: [1; 32], statement: s }];
    let (program, values) = c.run_unchecked(0, 0, &good, &[&p]).unwrap();
    let traces = tables::traces(&program, &values);
    let honest = c.prover().prove_traces(&traces, &outputs(&program, &values)).unwrap();
    checker.check(&record(honest), &good).unwrap();
    let lie = public_values(&digest(0, 0, &list, 1).unwrap());
    let forged = c.prover().prove_traces(&traces, &lie).unwrap();
    assert_eq!(checker.check(&record(forged), &list), Err(FoldError::BadProof));
}

/// Change single cells of a small but complete circuit. Every constraint
/// of every table must catch something, and no change may pass unless
/// the cell is one of the few that nothing reads.
#[test]
fn every_constraint_is_alive() {
    let mut b = Builder::default();
    let w: Vec<_> = (0..300u32).map(|i| b.word(i * 65_537 % 2_013_265_921)).collect();
    let d = b.hash(&w);
    let (bits, nums) = b.split(d[0]);
    let n = b.number_of(&[w[0], w[1], w[2], w[3], w[4]]);
    let m = b.mul(n, n);
    let i = b.inverse(m);
    b.is_not_zero(i);
    b.combine(&w[..20], n);
    let e = b.hash(&w[..16]);
    let s = b.select_digest(nums[3], &d, &e);
    let siblings = [[7; 8], [9; 8]];
    let mut leaf: Vec<u8> = vec![];
    for v in w[..40].iter().map(|w| b.word_value(*w)) {
        leaf.extend(v.to_le_bytes());
    }
    let mut up = bhram_fold::inner::words_of(blake3::hash(&leaf).as_bytes());
    for (i, sib) in siblings.iter().enumerate() {
        let (l, r) = if b.word_value(bits[i]) == 0 { (up, *sib) } else { (*sib, up) };
        let block: Vec<u8> = l.iter().chain(&r).flat_map(|v| v.to_le_bytes()).collect();
        up = bhram_fold::inner::words_of(blake3::hash(&block).as_bytes());
    }
    let root = b.digest(&up);
    b.open_path(&w[..40], &bits[..2], &siblings, &root);
    for w in s {
        b.publish(w);
    }
    let (program, values) = b.finish().unwrap();
    let airs = tables::prover_side(&program);
    let public = outputs(&program, &values);
    let mut traces = tables::traces(&program, &values);
    assert_eq!(check::constraints(&airs, &traces, &public), None);
    assert!(check::buses(&airs, &traces, &public));

    use p3_air::BaseAir;
    let used = tables::used_rows(&program);
    let mut silent = 0;
    let mut wrong = vec![];
    let mut checked = 0;
    for (t, air) in airs.iter().enumerate() {
        let fixed: Matrix = air.preprocessed_trace().unwrap();
        let (h, width) = (traces[t].height(), traces[t].width);
        let mut alive = BTreeSet::new();
        let mut quiet = vec![];
        for r in 0..used[t] {
            for c in 0..width {
                let at = r * width + c;
                let old = traces[t].values[at];
                traces[t].values[at] = old + F::ONE;
                let mut broken = check::row(air, &fixed, &traces[t], &public[t], r);
                broken.extend(check::row(air, &fixed, &traces[t], &public[t], (r + h - 1) % h));
                if broken.is_empty() {
                    quiet.push(at);
                }
                alive.extend(broken);
                traces[t].values[at] = old;
                checked += 1;
            }
        }
        // What no constraint sees must be seen on a bus. The bus check
        // reads all tables, so take some of them, spread out.
        let step = (quiet.len() / 400).max(1);
        let mut free = 0;
        for at in quiet.iter().step_by(step) {
            let old = traces[t].values[*at];
            traces[t].values[*at] = old + F::ONE;
            if check::buses(&airs, &traces, &public) {
                free += 1;
                // Only cells of a row that has no use for them.
                let (r, c) = (at / width, at % width);
                let unused = match t {
                    // Row 2 sets the state afresh, so before it the
                    // state (bits d, limbs a and c) is not read; nor are
                    // carries outside the half-rounds, or the path bit
                    // but on the first row of a step up a path.
                    0 => {
                        let node = fixed.values[r * fixed.width + bhram_fold::blake::pre::NODE] == F::ONE;
                        let r = r % 32;
                        ((128..272).contains(&c) && r < 2)
                            || ((272..280).contains(&c) && (r < 3 || r == 31))
                            || (c == 328 && (r > 0 || !node))
                    }
                    // Operands a gate multiplies by zero.
                    1 => c < 15,
                    2 => true,
                    _ => false,
                };
                if !unused {
                    wrong.push((air.name().to_string(), r, c));
                }
            }
            traces[t].values[*at] = old;
        }
        silent += free;
        let layout = p3_air::symbolic::AirLayout::from_air::<F>(air);
        let mut sb = p3_lookup::InteractionSymbolicBuilder::<F, bhram_fold::wires::E>::new(layout);
        p3_air::Air::eval(air, &mut sb);
        let all: BTreeSet<usize> = (0..sb.base_constraints().len()).collect();
        let dead: Vec<_> = all.difference(&alive).collect();
        println!("{}: {} constraints, {} never broken: {dead:?}", air.name(), all.len(), dead.len());
        assert!(dead.is_empty());
    }
    assert!(wrong.is_empty(), "can be anything: {wrong:?}");
    println!("{checked} cells changed, {silent} free cells among those sampled");
}
