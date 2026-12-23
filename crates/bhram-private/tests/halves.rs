//! The proof in two halves for notes with one-time keys: every cell and
//! constraint of both circuits, every known way to cheat, real proofs,
//! damaged proofs, and the vectors of docs/PRIVATE-SPEC.md, part 2.
mod common;
use bhram_core::params::SUPPLY_CAP_MICRO;
use bhram_private::circuit::*;
use bhram_private::halves::*;
use bhram_private::hash::{self, Role};
use bhram_private::proof::Circuit;
use bhram_private::trace::OutputWitness;
use bhram_slip::note::{self, NoteNumber};
use common::{bytes, climb, rng};
use p3_air::DebugConstraintBuilder;
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::{RowMajorMatrix, RowMajorMatrixView};
use p3_matrix::stack::ViewPair;
use proptest::prelude::*;
use std::collections::BTreeSet;

#[derive(Clone)]
struct Case {
    s: Statement2,
    spend: SpendWitness,
    tap: TapWitness,
}

fn case(seed: u64, v: [u64; 4], value_in: u64, value_out: u64) -> Case {
    let r = &mut rng(seed);
    let position = u32::from_le_bytes(bytes(r)) % (1 << DEPTH);
    let mut one = |value, position| SpentNote {
        number: bytes(r),
        value,
        blinding: bytes(r),
        tap: bytes(r),
        position,
        path: core::array::from_fn(|_| bytes(r)),
        dummy: false,
    };
    let a = one(v[0], position);
    let mut b = one(v[1], position ^ 1);
    b.path = a.path;
    let mut spend = SpendWitness {
        blind: bytes(r),
        notes: [a, b],
    };
    spend.notes[0].path[0] = spend.commitment(1);
    spend.notes[1].path[0] = spend.commitment(0);
    let outputs = [v[2], v[3]].map(|value| OutputWitness {
        owner: bytes(r),
        value,
        blinding: bytes(r),
    });
    let mut c = Case {
        s: public(&spend, &outputs, value_in, value_out),
        tap: tap_witness(&spend, outputs),
        spend,
    };
    c.s.context = bytes(r);
    c
}
fn tap_witness(spend: &SpendWitness, outputs: [OutputWitness; 2]) -> TapWitness {
    TapWitness {
        blind: spend.blind,
        spent: [0, 1].map(|i| (spend.notes[i].value, spend.notes[i].tap)),
        outputs,
    }
}
fn public(w: &SpendWitness, out: &[OutputWitness; 2], value_in: u64, value_out: u64) -> Statement2 {
    let n = &w.notes[0];
    Statement2 {
        root: climb(w.commitment(0), n.position, &n.path),
        tree: 7,
        numbers: [w.notes[0].number, w.notes[1].number],
        taps: [w.tap(0), w.tap(1)],
        commitments: [out[0].commitment(), out[1].commitment()],
        value_in,
        value_out,
        context: [9; 32],
    }
}

/// Constraint checking without a proof.
struct Checker<A> {
    air: A,
    periodic: Vec<Vec<F>>,
    public: Vec<F>,
}
impl<A: Circuit> Checker<A> {
    const ROWS: usize = 1 << A::PARAMS.log_rows;
    fn new(public: Vec<F>) -> Self {
        let air = A::default();
        assert_eq!(public.len(), air.num_public_values());
        Self {
            periodic: (0..Self::ROWS).map(|r| air.periodic_values(r)).collect(),
            public,
            air,
        }
    }
    fn row(&self, trace: &[F], row: usize) -> Vec<usize> {
        let (rows, width) = (Self::ROWS, A::PARAMS.width);
        let at = |r: usize| RowMajorMatrixView::new_row(&trace[r * width..(r + 1) * width]);
        let none = || RowMajorMatrixView::new(&[], 0);
        let mut b: DebugConstraintBuilder<'_, F> = DebugConstraintBuilder::new(
            row,
            ViewPair::new(at(row), at((row + 1) % rows)),
            ViewPair::new(none(), none()),
            &self.public,
            F::from_bool(row == 0),
            F::from_bool(row == rows - 1),
            F::from_bool(row != rows - 1),
            &self.periodic[row],
        );
        self.air.eval(&mut b);
        b.into_failures().iter().map(|f| f.constraint).collect()
    }
    fn all(&self, trace: &[F]) -> BTreeSet<usize> {
        (0..Self::ROWS).flat_map(|r| self.row(trace, r)).collect()
    }
}
fn spend_checker(s: &Statement2) -> Checker<SpendHalf> {
    Checker::new(public_values(s).unwrap().0)
}
fn tap_checker(s: &Statement2) -> Checker<TapHalf> {
    Checker::new(public_values(s).unwrap().1)
}
fn spend_ok(s: &Statement2, w: &SpendWitness) -> bool {
    spend_checker(s).all(&spend_trace(w).values).is_empty()
}
fn tap_ok(s: &Statement2, w: &TapWitness) -> bool {
    tap_checker(s)
        .all(&tap_trace(w, s.value_in, s.value_out).values)
        .is_empty()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 12, ..ProptestConfig::default() })]
    #[test]
    fn honest_payments_satisfy_both(seed: u64, a in 0..=SUPPLY_CAP_MICRO, b in 0..=SUPPLY_CAP_MICRO, cut: u64) {
        let total = a + b;
        let c = (cut % (total + 1)).min(SUPPLY_CAP_MICRO);
        let d = (total - c).min(SUPPLY_CAP_MICRO);
        let c = case(seed, [a, b, c, d], 0, total - c - d);
        prop_assert!(spend_ok(&c.s, &c.spend));
        prop_assert!(tap_ok(&c.s, &c.tap));
    }
    #[test]
    fn unbalanced_payments_do_not(seed: u64, a in 0..=SUPPLY_CAP_MICRO, b in 0..=SUPPLY_CAP_MICRO,
                                  c in 0u64..1 << 49, d in 0u64..1 << 49, o in 0..=SUPPLY_CAP_MICRO) {
        prop_assume!(a + b != c + d + o);
        let c = case(seed, [a, b, c, d], 0, o);
        prop_assert!(!tap_ok(&c.s, &c.tap));
    }
}

#[test]
fn unbalanced_by_one_or_by_a_limb() {
    let v = 1u64 << 40;
    for (more, less) in [(1, 0), (0, 1), (1 << 25, 0), (0, 1 << 25), (1 << 48, 0)] {
        let c = case(1, [v, v, v + more, v - less], 0, 0);
        assert!(!tap_ok(&c.s, &c.tap), "{more} {less}");
    }
    // Value in counts too.
    assert!({
        let c = case(1, [v, v, v, v + 5], 5, 0);
        tap_ok(&c.s, &c.tap)
    });
}

/// Change every cell of a valid table once. Each change is noticed
/// except in the cells `free` names, and every constraint notices one.
fn every_cell<A: Circuit>(
    c: &Checker<A>,
    t: &mut [F],
    bit: &[usize],
    free: impl Fn(usize, usize) -> bool,
) {
    let (rows, width) = (1 << A::PARAMS.log_rows, A::PARAMS.width);
    assert!(c.all(t).is_empty());
    let mut hit = BTreeSet::new();
    for row in 0..rows {
        for column in 0..width {
            let at = row * width + column;
            let old = t[at];
            let is_bit = column < col::A || bit.contains(&column);
            let is_carry = (col::CARRY..col::M).contains(&column);
            t[at] = match (is_bit, is_carry) {
                (true, _) => F::ONE - old,
                (_, true) if old == F::ZERO => F::ONE,
                (_, true) => old - F::ONE,
                _ => old + F::ONE,
            };
            let mut fails = c.row(t, row);
            fails.extend(c.row(t, (row + rows - 1) % rows));
            assert_eq!(
                fails.is_empty(),
                free(row, column),
                "row {row} column {column}"
            );
            hit.extend(fails);
            if is_bit || is_carry {
                t[at] = F::from_u32(3);
                let fails = c.row(t, row);
                assert!(!fails.is_empty(), "range: row {row} column {column}");
                hit.extend(fails);
            }
            t[at] = old;
        }
    }
    let count = p3_air::check_all_constraints(
        &A::default(),
        &RowMajorMatrix::new(t.to_vec(), width),
        &c.public,
        None,
    )
    .total_constraints_per_row;
    println!("{} constraints", count);
    let missing: Vec<usize> = (0..count).filter(|i| !hit.contains(i)).collect();
    assert_eq!(missing, Vec::<usize>::new(), "constraints nothing breaks");
}
/// Cells of the compression that no circuit reads.
fn free_in_compression(row: usize, column: usize) -> bool {
    let r = row % ROWS_PER_SLOT;
    match column {
        col::A..col::CARRY => r < 2,
        col::CARRY..col::M => r < 3 || r == 31,
        _ => false,
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "needs --release")]
fn every_cell_and_constraint_of_the_spend_half() {
    let c = case(2, [SUPPLY_CAP_MICRO, 12_345_678_901, 1, 1], 0, 0);
    let mut t = spend_trace(&c.spend).values;
    every_cell(
        &spend_checker(&c.s),
        &mut t,
        &[spend::DIR, spend::REAL],
        |row, column| {
            let slot = row / ROWS_PER_SLOT;
            let node = slot < 2 * spend::INPUT_SLOTS && slot % spend::INPUT_SLOTS >= 3;
            match column {
                spend::DIR => !(node && row % ROWS_PER_SLOT == 0),
                _ => free_in_compression(row, column),
            }
        },
    );
}
#[test]
#[cfg_attr(debug_assertions, ignore = "needs --release")]
fn every_cell_and_constraint_of_the_tap_half() {
    let c = case(
        3,
        [SUPPLY_CAP_MICRO, 77, SUPPLY_CAP_MICRO - 900, 77],
        0,
        900,
    );
    let mut t = tap_trace(&c.tap, 0, 900).values;
    every_cell(&tap_checker(&c.s), &mut t, &[], |row, column| {
        let balance = row == tap::ROWS - 1 && (col::CARRY..col::CARRY + 2).contains(&column);
        free_in_compression(row, column) && !balance
    });
}

#[test]
fn both_notes_have_one_owner() {
    let c = case(4, [500, 300, 700, 100], 0, 0);
    // The second note is somebody else's, who tells all he knows: value,
    // blinding, number, path and his own secret.
    let theirs: [u8; 32] = [8; 32];
    let mine = spend_trace(&c.spend).values;
    let mut w = c.spend.clone();
    w.blind = theirs;
    w.notes[0].path[0] = c.spend.commitment(1);
    // A table whose second half is computed with the other secret, with
    // the public values that would make each half right by itself.
    let other = spend_trace(&w).values;
    let cut = row_of(spend::INPUT_SLOTS) * spend::WIDTH;
    let mixed = [&mine[..cut], &other[cut..]].concat();
    let mut s = c.s.clone();
    s.taps[1] = w.tap(1);
    let fails = spend_checker(&s).all(&mixed);
    assert!(!fails.is_empty());
    // The secret is written in one register; keeping the first one there
    // moves the fault, it does not remove it.
    let mut patched = mixed.clone();
    for row in row_of(spend::INPUT_SLOTS)..ROWS {
        for l in 0..16 {
            let at = row * spend::WIDTH + spend::BLIND + l;
            patched[at] = mine[at];
        }
    }
    assert!(!spend_checker(&s).all(&patched).is_empty());
}

#[test]
fn a_note_outside_the_tree_needs_to_be_worthless() {
    let mut c = case(5, [500, 0, 500, 0], 0, 0);
    c.spend.notes[0].path[4] = [1; 32];
    assert!(!spend_ok(&c.s, &c.spend));
    c.spend.notes[0].dummy = true;
    assert!(!spend_ok(&c.s, &c.spend));
    // One limb at a time: none is overlooked.
    for limb in 0..4 {
        let mut c = case(5, [1 << (16 * limb), 0, 0, 0], 0, 0);
        c.spend.notes[0].path[4] = [1; 32];
        c.spend.notes[0].dummy = true;
        assert!(!spend_ok(&c.s, &c.spend), "{limb}");
    }
    let mut c = case(5, [500, 0, 500, 0], 0, 0);
    c.spend.notes[1].path[4] = [1; 32];
    c.spend.notes[1].dummy = true;
    assert!(spend_ok(&c.s, &c.spend));
    // The flag cannot change between value and root.
    let mut c = case(5, [500, 0, 500, 0], 0, 0);
    c.spend.notes[0].path[4] = [1; 32];
    let mut t = spend_trace(&c.spend).values;
    for row in row_of(20)..row_of(spend::INPUT_SLOTS) {
        t[row * spend::WIDTH + spend::REAL] = F::ZERO;
    }
    assert!(!spend_checker(&c.s).all(&t).is_empty());
}

/// The number belongs to the note, and the value to the tap commitment.
#[test]
fn numbers_and_values_cannot_be_exchanged() {
    let c = case(6, [500, 1, 500, 1], 0, 0);
    let mut s = c.s.clone();
    let mut w = c.spend.clone();
    w.notes[0].number = [3; 32];
    s.numbers[0] = [3; 32];
    assert!(!spend_ok(&s, &w));
    let mut w = c.spend.clone();
    w.blind[0] ^= 1;
    let s = Statement2 {
        taps: [w.tap(0), w.tap(1)],
        ..c.s.clone()
    };
    assert!(!spend_ok(&s, &w));
    // A tap commitment to more than the note is worth: replace the TAP
    // slot and its public value; the register then differs from one.
    let mut rich = c.spend.clone();
    rich.notes[0].value = 1_000;
    let end = row_of(1) * spend::WIDTH;
    let mut t = spend_trace(&c.spend).values;
    t[..end].copy_from_slice(&spend_trace(&rich).values[..end]);
    let mut s = c.s.clone();
    s.taps[0] = rich.tap(0);
    assert!(!spend_checker(&s).all(&t).is_empty());
    // At the tap: another value, another secret, another `s`.
    for change in 0..3 {
        let mut w = c.tap.clone();
        match change {
            0 => {
                w.spent[0].0 += 9;
                w.outputs[0].value += 9;
            }
            1 => w.blind[5] ^= 1,
            _ => w.spent[1].1[0] ^= 1,
        }
        let mut s = c.s.clone();
        s.commitments[0] = w.outputs[0].commitment();
        assert!(!tap_ok(&s, &w), "{change}");
    }
}

#[test]
fn values_out_of_range() {
    const P: u64 = 0x7800_0001;
    for huge in [
        1 << 49,
        (1 << 49) + 5,
        1 << 63,
        u64::MAX,
        P << 25,
        P + (1 << 60),
    ] {
        let low = huge & ((1 << 49) - 1);
        let c = case(
            7,
            [500, 0, huge, 500u64.wrapping_sub(huge) & ((1 << 49) - 1)],
            0,
            0,
        );
        assert!(!tap_ok(&c.s, &c.tap), "{huge:x}");
        let c = case(7, [huge, 0, low, 0], 0, 0);
        assert!(!tap_ok(&c.s, &c.tap), "{huge:x}");
        assert!(!spend_ok(&c.s, &c.spend), "{huge:x}");
    }
    let mut c = case(7, [1, 0, 1, 0], 0, 0);
    c.s.value_out = 1 << 49;
    assert!(public_values(&c.s).is_none());
    c.s.value_out = 0;
    c.s.value_in = 1 << 49;
    assert!(public_values(&c.s).is_none());
}

/// Public values, one limb at a time. The context is in no constraint.
#[test]
fn every_public_value_is_bound() {
    let c = case(8, [500, 9, 400, 9], 50, 150);
    let (spend, tap) = public_values(&c.s).unwrap();
    let t = spend_trace(&c.spend).values;
    for i in 0..spend.len() {
        let mut p = spend.clone();
        p[i] += F::ONE;
        assert!(!Checker::<SpendHalf>::new(p).all(&t).is_empty(), "{i}");
    }
    let t = tap_trace(&c.tap, 50, 150).values;
    for i in 0..tap.len() {
        let mut p = tap.clone();
        p[i] += F::ONE;
        let ok = Checker::<TapHalf>::new(p).all(&t).is_empty();
        assert_eq!(ok, i >= tap::CONTEXT, "{i}");
    }
}

/// The hashes of the wallet and those of the circuit are the same ones.
#[test]
fn slips_and_circuit_hash_alike() {
    let (t, b, r) = ([1; 32], [2; 32], [3; 24]);
    let tag = note::tag(&NoteNumber(t), &b);
    let block = hash::note_block(&tag.0, 77, &r);
    assert_eq!(
        note::commitment(&tag, 77, &r),
        hash::hash(Role::Note, &block)
    );
    let (tag_key, tap_key) = note::circuit_keys();
    let keys = [
        tag_key,
        tap_key,
        Role::Owner.key(),
        Role::Note.key(),
        Role::Node.key(),
    ];
    assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), 5);
}

#[cfg(not(debug_assertions))] // The library checks the trace itself in debug builds.
mod proofs {
    use super::*;
    use bhram_private::proof::{
        prove_circuit, security, security_2020, Params, Proof, Reason,
    };
    use serde_json::{json, Value};
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::time::Instant;

    fn sample() -> &'static (Case, Proof, Proof) {
        static S: OnceLock<(Case, Proof, Proof)> = OnceLock::new();
        S.get_or_init(|| {
            let c = case(21, [700, 300, 600, 390], 0, 10);
            let a = prove_spend(&c.s.spend_half(), &c.spend, &[1; 32]).unwrap();
            let b = prove_tap(&c.s, &c.tap, &[2; 32]).unwrap();
            (c, a, b)
        })
    }

    #[test]
    fn time_size_and_bits() {
        fn bits<A: Circuit>() {
            let (unique, johnson, _) = security::<A>();
            let p: Params = A::PARAMS;
            let [batch, fold, query, sum] = security_2020(&p);
            println!("{}: {unique} unique decoding, {johnson} Johnson; 2020: batch {batch:.1} fold {fold:.1} query {query:.1} sum {sum:.1}", p.tag);
            assert!(johnson >= 100 && sum >= 100.0);
        }
        bits::<SpendHalf>();
        bits::<TapHalf>();
        let c = &sample().0;
        let t = Instant::now();
        let a = prove_spend(&c.s.spend_half(), &c.spend, &[3; 32]).unwrap();
        println!(
            "spend half: {:?} with its check, {} bytes",
            t.elapsed(),
            a.0.len()
        );
        let t = Instant::now();
        let b = prove_tap(&c.s, &c.tap, &[4; 32]).unwrap();
        println!(
            "tap half: {:?} with its check, {} bytes",
            t.elapsed(),
            b.0.len()
        );
        let t = Instant::now();
        explain(&c.s, &a, &b).unwrap();
        println!("check of both: {:?}", t.elapsed());
    }

    /// Each half is refused in the place of the other, for another
    /// payment, and beside a half about other notes.
    #[test]
    fn halves_do_not_mix() {
        let (c, a, b) = sample();
        assert_eq!(explain(&c.s, a, b), Ok(()));
        assert!(explain(&c.s, b, a).is_err());
        assert!(explain(&c.s, a, a).is_err());
        let mut s = c.s.clone();
        s.context[0] ^= 1;
        assert!(explain_tap(&s, b).is_err());
        assert_eq!(explain_spend(&s.spend_half(), a), Ok(()));
        let d = case(22, [700, 300, 600, 390], 0, 10);
        let a2 = prove_spend(&d.s.spend_half(), &d.spend, &[5; 32]).unwrap();
        assert!(explain(&c.s, &a2, b).is_err());
        let mut s = c.s.clone();
        s.root = d.s.root;
        s.numbers = d.s.numbers;
        assert!(explain(&s, &a2, b).is_err(), "the taps differ");
    }

    #[test]
    fn a_wrong_witness_makes_no_proof() {
        let (c, _, _) = sample();
        let mut w = c.spend.clone();
        w.notes[1].path[9] = [0; 32];
        assert!(prove_spend(&c.s.spend_half(), &w, &[6; 32]).is_err());
        let mut w = c.tap.clone();
        w.outputs[0].value += 1;
        assert!(prove_tap(&c.s, &w, &[6; 32]).is_err());
    }

    #[test]
    fn damaged_halves_are_refused() {
        let (c, a, b) = sample();
        let check = |p: &Proof, ok: &dyn Fn(&Proof) -> bool| {
            assert!(ok(p));
            for at in (0..p.0.len()).step_by(p.0.len() / 300) {
                let mut bad = p.clone();
                bad.0[at] ^= 1 << (at % 8);
                assert!(!ok(&bad), "byte {at}");
                bad.0.truncate(at);
                assert!(!ok(&bad), "cut at {at}");
            }
            let mut long = p.clone();
            long.0.push(0);
            assert!(!ok(&long));
            long.0.resize(1 << 18, 0);
            assert!(!ok(&long));
        };
        let public = c.s.spend_half();
        check(a, &|p| explain_spend(&public, p).is_ok());
        check(b, &|p| explain_tap(&c.s, p).is_ok());
    }

    /// However far apart the queries fall, an honest proof fits.
    #[test]
    fn the_largest_halves_fit() {
        fn largest<A: Circuit>(p: &Proof) {
            let raw: bhram_private::proof::RawProof = postcard::from_bytes(&p.0).unwrap();
            let fri = &raw.opening_proof.1;
            let have: usize = fri
                .input_openings
                .iter()
                .map(|o| o.opening_proof.1.sibling_hashes.len())
                .chain(
                    fri.commit_phase_openings
                        .iter()
                        .map(|o| o.opening_proof.1.sibling_hashes.len()),
                )
                .sum();
            // A level of 2^l nodes, of which at most `queries` are met.
            let most = |depth: usize| -> usize {
                (1..=depth)
                    .map(|l| A::PARAMS.queries.min(1 << (l - 1)))
                    .sum()
            };
            let depth = A::PARAMS.log_rows + 1 + bhram_private::proof::LOG_BLOWUP;
            let all = 3 * most(depth)
                + (1..=A::PARAMS.folds)
                    .map(|i| most(depth - 3 * i))
                    .sum::<usize>();
            let size = p.0.len() + 32 * (all - have);
            println!(
                "{}: at most about {size} of {}",
                A::PARAMS.tag,
                A::PARAMS.max_bytes
            );
            assert!(size + 1_000 < A::PARAMS.max_bytes);
        }
        let (_, a, b) = sample();
        largest::<SpendHalf>(a);
        largest::<TapHalf>(b);
    }

    #[test]
    fn halves_are_blinded() {
        let (c, a, b) = sample();
        let a2 = prove_spend(&c.s.spend_half(), &c.spend, &[7; 32]).unwrap();
        let b2 = prove_tap(&c.s, &c.tap, &[8; 32]).unwrap();
        assert_ne!(a.0[..33], a2.0[..33]);
        assert_ne!(b.0[..33], b2.0[..33]);
        let raw: bhram_private::proof::RawProof = postcard::from_bytes(&b.0).unwrap();
        // Most of the table is bits; almost nothing that is opened is.
        let small = raw.opening_proof.1.input_openings[1]
            .opened_values
            .iter()
            .flatten()
            .flatten()
            .filter(|v| **v == F::ZERO || **v == F::ONE)
            .count();
        assert!(small <= 2, "{small}");
    }

    fn dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/private-vectors/halves")
    }
    fn hex(b: &[u8]) -> String {
        bhram_core::hash::to_hex(b)
    }
    fn digest(v: &Value) -> [u8; 32] {
        let b = bhram_core::hash::from_hex(v.as_str().unwrap(), 32).unwrap();
        b.try_into().unwrap()
    }
    fn show(s: &Statement2) -> Value {
        json!({
            "root": hex(&s.root), "numbers": s.numbers.map(|d| hex(&d)),
            "taps": s.taps.map(|d| hex(&d)), "commitments": s.commitments.map(|d| hex(&d)),
            "value_in": s.value_in.to_string(), "value_out": s.value_out.to_string(),
            "context": hex(&s.context),
        })
    }
    fn read(v: &Value) -> Statement2 {
        let two = |k: &str| [0, 1].map(|i| digest(&v[k][i]));
        let number = |k: &str| v[k].as_str().unwrap().parse().unwrap();
        Statement2 {
            root: digest(&v["root"]),
            tree: v["tree"].as_u64().unwrap_or(0) as u32,
            numbers: two("numbers"),
            taps: two("taps"),
            commitments: two("commitments"),
            value_in: number("value_in"),
            value_out: number("value_out"),
            context: digest(&v["context"]),
        }
    }
    fn answer(half: &str, s: &Statement2, p: &[u8]) -> String {
        let p = Proof(p.to_vec());
        let r: Result<(), Reason> = match half {
            "spend" => explain_spend(&s.spend_half(), &p),
            _ => explain_tap(s, &p),
        };
        let Err(why) = r else {
            return "ACCEPT".into();
        };
        // `InputTree` is INPUT_TREE in the text.
        let mut out = String::new();
        for c in format!("{why:?}").chars() {
            if c.is_uppercase() && !out.is_empty() {
                out.push('_');
            }
            out.push(c.to_ascii_uppercase());
        }
        out
    }

    #[test]
    fn every_vector_gets_its_answer() {
        let index: Value =
            serde_json::from_slice(&std::fs::read(dir().join("vectors.json")).unwrap()).unwrap();
        let list = index["proofs"].as_array().unwrap();
        assert_eq!(list.len(), 8);
        for v in list {
            let file = std::fs::read(dir().join(v["file"].as_str().unwrap())).unwrap();
            let (half, s) = (v["half"].as_str().unwrap(), read(&v["statement"]));
            assert_eq!(answer(half, &s, &file), v["expect"], "{}", v["file"]);
            if v["expect"] != "ACCEPT" {
                continue;
            }
            for d in index["damage"][half].as_array().unwrap() {
                if d["file"] != v["file"] {
                    continue;
                }
                let mut p = file.clone();
                p[d["at"].as_u64().unwrap() as usize] ^= d["xor"].as_u64().unwrap() as u8;
                assert_eq!(answer(half, &s, &p), d["expect"], "{d}");
            }
        }
    }

    /// 3,064 changed bytes with the answers of the second verifier's
    /// author: this program gives the same reason for each.
    #[test]
    fn the_second_ones_damage_gets_the_same_answers() {
        let text = |f: &str| std::fs::read(dir().join(f)).unwrap();
        let index: Value = serde_json::from_slice(&text("vectors.json")).unwrap();
        let list: Value = serde_json::from_slice(&text("verify2-damage.json")).unwrap();
        let (mut count, mut differ) = (0, vec![]);
        for v in index["proofs"].as_array().unwrap() {
            let file = v["file"].as_str().unwrap();
            let Some(rows) = list[file].as_array() else {
                continue;
            };
            let (half, s) = (v["half"].as_str().unwrap(), read(&v["statement"]));
            let good = text(file);
            for r in rows {
                let mut bad = good.clone();
                bad[r[0].as_u64().unwrap() as usize] ^= r[1].as_u64().unwrap() as u8;
                let mine = answer(half, &s, &bad);
                if mine != r[2] {
                    differ.push(format!("{file} {r}: {mine}"));
                }
                count += 1;
            }
        }
        println!("{count} changed bytes, {} other answers", differ.len());
        assert_eq!(count, 3_064);
        assert_eq!(differ, Vec::<String>::new());
    }

    /// Reasons that hang on the order of 7.1, and of the halves.
    #[test]
    fn the_order_of_refusals() {
        let (c, a, b) = sample();
        let mut s = c.s.clone();
        s.value_out = 1 << 49;
        let long = Proof(vec![0; 1 << 18]);
        assert_eq!(explain_tap(&s, &long), Err(Reason::ValueRange));
        assert_eq!(explain_tap(&c.s, &long), Err(Reason::Size));
        // The spend half speaks first.
        assert_eq!(explain(&s, &long, b), Err(Reason::Size));
        assert_eq!(explain(&s, a, b), Err(Reason::ValueRange));
    }

    #[test]
    #[ignore = "writes docs/private-vectors/halves"]
    fn write_vectors() {
        std::fs::create_dir_all(dir()).unwrap();
        let mut proofs = vec![];
        let mut damage = json!({ "spend": [], "tap": [] });
        let mut save = |file: &str,
                        half: &str,
                        s: &Statement2,
                        p: Proof,
                        expect: &str,
                        about: &str| {
            assert_eq!(answer(half, s, &p.0), expect, "{file}");
            std::fs::write(dir().join(file), &p.0).unwrap();
            proofs.push(json!({ "file": file, "half": half, "statement": show(s), "expect": expect, "about": about }));
            if expect != "ACCEPT" {
                return;
            }
            for at in (0..p.0.len()).step_by(p.0.len() / 40) {
                let mut bad = p.0.clone();
                bad[at] ^= 1 << (at % 8);
                let expect = answer(half, s, &bad);
                assert_ne!(expect, "ACCEPT");
                damage[half].as_array_mut().unwrap().push(
                    json!({ "file": file, "at": at, "xor": 1 << (at % 8), "expect": expect }),
                );
            }
        };
        let spend = |c: &Case, seed: u8| {
            let public = public_values(&c.s).unwrap().0;
            prove_circuit::<SpendHalf>(&public, spend_trace(&c.spend), [seed; 32]).unwrap()
        };
        let tap = |c: &Case, seed: u8| {
            let public = public_values(&c.s).unwrap().1;
            let t = tap_trace(&c.tap, c.s.value_in, c.s.value_out);
            prove_circuit::<TapHalf>(&public, t, [seed; 32]).unwrap()
        };
        let c = case(
            90,
            [SUPPLY_CAP_MICRO, 12_345, SUPPLY_CAP_MICRO - 1_000, 12_345],
            0,
            1_000,
        );
        save(
            "spend-1.proof",
            "spend",
            &c.s,
            spend(&c, 1),
            "ACCEPT",
            "two notes in the tree",
        );
        save(
            "tap-1.proof",
            "tap",
            &c.s,
            tap(&c, 2),
            "ACCEPT",
            "the payment for spend-1, fee 1000",
        );
        let mut d = case(91, [0, 0, 5, 0], 5, 0);
        for n in &mut d.spend.notes {
            n.dummy = true;
            n.path[3] = [1; 32];
        }
        d.s.root = [0xab; 32];
        save(
            "spend-2.proof",
            "spend",
            &d.s,
            spend(&d, 3),
            "ACCEPT",
            "two dummies; the root plays no part",
        );
        save(
            "tap-2.proof",
            "tap",
            &d.s,
            tap(&d, 4),
            "ACCEPT",
            "5 comes in from outside",
        );
        let e = case(92, [500, 0, 501, 0], 0, 0);
        save(
            "tap-balance.proof",
            "tap",
            &e.s,
            tap(&e, 5),
            "CONSTRAINTS",
            "one unit more made than spent",
        );
        let mut e = case(93, [500, 0, 500, 0], 0, 0);
        e.spend.notes[0].path[27] = [1; 32];
        save(
            "spend-membership.proof",
            "spend",
            &e.s,
            spend(&e, 6),
            "CONSTRAINTS",
            "a note worth 500 that is not in the tree",
        );
        let e = case(94, [500, 300, 700, 100], 0, 0);
        let mut other = e.clone();
        other.spend.blind = [8; 32];
        let cut = row_of(spend::INPUT_SLOTS) * spend::WIDTH;
        let mut t = spend_trace(&e.spend);
        t.values[cut..].copy_from_slice(&spend_trace(&other.spend).values[cut..]);
        let mut s = e.s.clone();
        s.taps[1] = other.spend.tap(1);
        let p = prove_circuit::<SpendHalf>(&public_values(&s).unwrap().0, t, [7; 32]).unwrap();
        save(
            "spend-owners.proof",
            "spend",
            &s,
            p,
            "CONSTRAINTS",
            "the second note has another owner",
        );
        let mut s = c.s.clone();
        s.context[31] ^= 1;
        let moved = tap(&c, 2);
        assert_ne!(answer("tap", &s, &moved.0), "ACCEPT");
        let expect = answer("tap", &s, &moved.0);
        save(
            "tap-moved.proof",
            "tap",
            &s,
            moved,
            &expect,
            "tap-1 beside another payment",
        );
        let (tag, tap) = note::circuit_keys();
        let index = json!({
            "keys": { "tag": hex(tag), "tap": hex(tap) },
            "proofs": proofs,
            "damage": damage,
        });
        let text = serde_json::to_string_pretty(&index).unwrap();
        std::fs::write(dir().join("vectors.json"), text + "\n").unwrap();
    }
}
