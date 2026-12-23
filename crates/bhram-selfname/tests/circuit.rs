//! Game 1 at the level of the circuit: an honest arming satisfies every
//! constraint; a pair that would not name its maker, a second secret, a
//! slot out of range, a false bond path, or a public value changed by one
//! bit, each break one. Then real proofs: honest ones verify, dishonest
//! traces are refused by the real verifier, and hostile bytes are refused
//! without a panic.
use bhram_selfname::circuit::{col, row_of, ArmAir, Shape, Statement, F};
use bhram_selfname::hash::{self, Digest};
use bhram_selfname::proof;
use bhram_selfname::trace::{generate, generate_with, Witness};
use p3_air::{check_all_constraints, Air, BaseAir, DebugConstraintBuilder};
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::{RowMajorMatrix, RowMajorMatrixView};
use p3_matrix::stack::ViewPair;
use std::collections::BTreeSet;

const SMALL: Shape = Shape {
    pairs: 3,
    depth: 3,
    slot_bits: 1,
    log_blowup: 5,
    queries: 34,
};

fn d(tag: &str, i: usize) -> Digest {
    blake3::derive_key(tag, &i.to_le_bytes())
}
fn witness(shape: Shape) -> Witness {
    Witness {
        s: d("s", 0),
        x0: (0..shape.pairs).map(|i| d("x", i)).collect(),
        slot: 1,
        epoch: 4242,
        path: (0..shape.depth).map(|i| d("path", i)).collect(),
        position: 5,
    }
}
fn statement(r: Digest, root: Digest, tag: Digest) -> Statement {
    Statement {
        r,
        bond_root: root,
        tag,
        epoch: 4242,
        context: [3; 32],
    }
}
fn failures(shape: Shape, t: &RowMajorMatrix<F>, st: &Statement) -> usize {
    check_all_constraints(&ArmAir::new(shape), t, &st.to_field(), None)
        .failures
        .len()
}

#[test]
fn honest_arming_satisfies_every_constraint_and_matches_the_hashes() {
    for shape in [
        SMALL,
        Shape {
            pairs: 1,
            depth: 1,
            ..SMALL
        },
    ] {
        let w = witness(shape);
        let (t, r, root, tag) = generate(shape, &w).unwrap();
        assert_eq!(failures(shape, &t, &statement(r, root, tag)), 0);
        // The same values as outside the circuit.
        let a = bhram_selfname::note::Armed::new_any(&w.s, w.x0.clone()).r;
        assert_eq!(a, r);
        assert_eq!(tag, hash::tag(&w.s, 4242, 1));
        let mut node = hash::bond_id(&w.s);
        for (l, sib) in w.path.iter().enumerate() {
            node = if (w.position >> l) & 1 == 0 {
                hash::node(&node, sib)
            } else {
                hash::node(sib, &node)
            };
        }
        assert_eq!(node, root);
    }
}

/// The attack game 1 is about: one pair made with something other than
/// `s`, everything else honest. Two openings differing at that pair would
/// give a wrong secret.
#[test]
fn a_pair_that_would_not_name_its_maker_is_refused() {
    let w = witness(SMALL);
    let (_, r0, root, tag) = generate(SMALL, &w).unwrap();
    for (pair, other) in [
        (0, d("other", 0)),
        (2, hash::add(&w.x0[2], &d("other s", 1))),
    ] {
        let (t, r, ..) = generate_with(SMALL, &w, Some((pair, other))).unwrap();
        assert_ne!(r, r0);
        assert!(
            failures(SMALL, &t, &statement(r, root, tag)) > 0,
            "pair {pair}"
        );
    }
    // Off by one in a single limb, both ways.
    for delta in [1u16, u16::MAX] {
        let mut x1 = hash::add(&w.x0[1], &w.s);
        let limb = u16::from_le_bytes([x1[6], x1[7]]).wrapping_add(delta);
        x1[6..8].copy_from_slice(&limb.to_le_bytes());
        let (t, r, ..) = generate_with(SMALL, &w, Some((1, x1))).unwrap();
        assert!(failures(SMALL, &t, &statement(r, root, tag)) > 0);
    }
}

#[test]
fn every_public_value_is_bound() {
    let w = witness(SMALL);
    let (t, r, root, tag) = generate(SMALL, &w).unwrap();
    let good = statement(r, root, tag);
    for flip in 0..3 * 32 * 8 {
        let mut st = good.clone();
        let field = match flip / 256 {
            0 => &mut st.r,
            1 => &mut st.bond_root,
            _ => &mut st.tag,
        };
        field[(flip % 256) / 8] ^= 1 << (flip % 8);
        assert!(failures(SMALL, &t, &st) > 0, "bit {flip}");
    }
    let mut st = good.clone();
    st.epoch += 1;
    assert!(failures(SMALL, &t, &st) > 0);
}

#[test]
fn a_slot_out_of_range_or_a_second_secret_is_refused() {
    let mut w = witness(SMALL);
    w.slot = 2;
    assert!(
        generate(SMALL, &w).is_none(),
        "the honest generator refuses"
    );
    // Hand-made: slot 2 in the tag's message.
    let w = witness(SMALL);
    let (mut t, r, root, _) = generate(SMALL, &w).unwrap();
    let st = statement(r, root, hash::tag(&w.s, 4242, 2));
    let tag_slot = SMALL.tag_slot();
    let mut tr = bhram_selfname::trace::Trace {
        values: t.values.clone(),
        slot: tag_slot,
    };
    tr.compress(
        bhram_selfname::hash::Role::Tag.key(),
        &hash::tag_block(&w.s, 4242, 2),
    );
    t.values = tr.values;
    assert!(failures(SMALL, &t, &st) > 0);
    // Another secret in the S column for the BOND slot only.
    let (mut t, ..) = generate(SMALL, &w).unwrap();
    let row = row_of(SMALL.bond_slot()) + 5;
    t.values[row * col::WIDTH + col::S] += F::ONE;
    assert!(failures(SMALL, &t, &statement(r, root, hash::tag(&w.s, 4242, 1))) > 0);
}

#[test]
fn a_false_bond_path_is_refused() {
    let mut w = witness(SMALL);
    let (_, r, root, tag) = generate(SMALL, &w).unwrap();
    w.path[1][0] ^= 1;
    let (t, ..) = generate(SMALL, &w).unwrap();
    assert!(failures(SMALL, &t, &statement(r, root, tag)) > 0);
}

/// Constraints broken between one row and the next, without a proof.
struct Checker {
    air: ArmAir,
    periodic: Vec<Vec<F>>,
    public: Vec<F>,
}
impl Checker {
    fn new(shape: Shape, s: &Statement) -> Self {
        let air = ArmAir::new(shape);
        Self {
            periodic: (0..shape.rows()).map(|r| air.periodic_values(r)).collect(),
            public: s.to_field(),
            air,
        }
    }
    fn row(&self, trace: &[F], row: usize) -> Vec<usize> {
        let rows = self.periodic.len();
        let at = |r: usize| {
            RowMajorMatrixView::new_row(&trace[r * col::WIDTH..(r + 1) * col::WIDTH])
        };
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
}
/// Cells no constraint reads (docs/SELFNAME-SPEC.md, 4.5).
fn free(shape: Shape, row: usize, column: usize) -> bool {
    let (slot, r) = (row / 32, row % 32);
    let leaf1 = slot < 3 * shape.pairs && slot % 3 == 1;
    let node = slot > shape.bond_slot() && slot < shape.tag_slot();
    match column {
        col::A..col::CARRY => r < 2,
        col::CARRY..col::M => r < 3 || r == 31,
        col::DIR => !(node && r == 0),
        col::HOLD..col::XC => !leaf1,
        col::XC..col::WIDTH => !(leaf1 && r == 0),
        _ => false,
    }
}

/// Change every single cell of a valid trace. Each change breaks a
/// constraint, except in the cells listed above; and every constraint is
/// broken by some change, so none is dead.
#[test]
#[cfg_attr(debug_assertions, ignore = "needs --release")]
fn every_cell_and_every_constraint_matters() {
    let (t, r, root, tag) = generate(SMALL, &witness(SMALL)).unwrap();
    let s = statement(r, root, tag);
    let c = Checker::new(SMALL, &s);
    let rows = SMALL.rows();
    let count =
        check_all_constraints(&ArmAir::new(SMALL), &t, &s.to_field(), None).total_constraints_per_row;
    // As the specification counts them.
    assert_eq!(count, 966);
    let mut t = t.values;
    assert!((0..rows).all(|row| c.row(&t, row).is_empty()));
    let mut hit = BTreeSet::new();
    for row in 0..rows {
        for column in 0..col::WIDTH {
            let at = row * col::WIDTH + column;
            let old = t[at];
            let bit = column < col::A || column == col::DIR || column >= col::XC;
            let carry = (col::CARRY..col::M).contains(&column);
            t[at] = if bit || (carry && old == F::ZERO) {
                F::ONE - old
            } else if carry {
                old - F::ONE
            } else {
                old + F::ONE
            };
            let mut fails = c.row(&t, row);
            fails.extend(c.row(&t, (row + rows - 1) % rows));
            assert_eq!(
                fails.is_empty(),
                free(SMALL, row, column),
                "row {row} column {column}"
            );
            hit.extend(fails);
            if bit || carry {
                t[at] = F::from_u32(3);
                let fails = c.row(&t, row);
                assert!(!fails.is_empty(), "range: row {row} column {column}");
                hit.extend(fails);
            }
            t[at] = old;
        }
    }
    let missing: Vec<usize> = (0..count).filter(|i| !hit.contains(i)).collect();
    assert_eq!(missing, Vec::<usize>::new(), "constraints nothing breaks");
}

/// The free cells may all be anything at once: free one by one could
/// still mean tied to each other.
#[test]
fn unused_cells_together() {
    let (t, r, root, tag) = generate(SMALL, &witness(SMALL)).unwrap();
    let c = Checker::new(SMALL, &statement(r, root, tag));
    let mut t = t.values;
    let mut x: u32 = 2_463_534_242;
    for (at, v) in t.iter_mut().enumerate() {
        let (row, column) = (at / col::WIDTH, at % col::WIDTH);
        if !free(SMALL, row, column) {
            continue;
        }
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let range = match column {
            col::DIR | col::XC..col::WIDTH => 2,
            col::CARRY..col::M => 3,
            _ => 1 << 30,
        };
        *v = F::from_u32(x % range);
    }
    assert!((0..SMALL.rows()).all(|row| c.row(&t, row).is_empty()));
}

/// A slot of another valid trace fits nowhere: in particular no leaf made
/// with another secret. The unused slots at the end are the exception.
#[test]
fn no_slot_can_be_borrowed() {
    let w = witness(SMALL);
    let (t, r, root, tag) = generate(SMALL, &w).unwrap();
    let mut other = w.clone();
    other.s = d("s", 1);
    other.x0 = (0..SMALL.pairs).map(|i| d("y", i)).collect();
    let (o, ..) = generate(SMALL, &other).unwrap();
    let st = statement(r, root, tag);
    for slot in 0..SMALL.used_slots() {
        let range = row_of(slot) * col::WIDTH..row_of(slot + 1) * col::WIDTH;
        let mut mixed = t.clone();
        mixed.values[range.clone()].copy_from_slice(&o.values[range]);
        assert!(failures(SMALL, &mixed, &st) > 0, "slot {slot}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "needs --release")]
fn real_proofs_honest_and_dishonest() {
    let w = witness(SMALL);
    let (st, p) = proof::prove(SMALL, &w, [3; 32], &[1; 32]).unwrap();
    proof::verify(SMALL, &st, &p).unwrap();
    // The same proof for any other statement.
    let mut other = st.clone();
    other.context[0] ^= 1;
    assert!(proof::verify(SMALL, &other, &p).is_err());
    let mut other = st.clone();
    other.r[31] ^= 1;
    assert!(proof::verify(SMALL, &other, &p).is_err());
    // A dishonest prover with a pair that would not name it.
    let (t, r, root, tag) = generate_with(SMALL, &w, Some((1, d("other", 1)))).unwrap();
    let bad = statement(r, root, tag);
    match proof::prove_trace(SMALL, &bad, t, [5; 32]) {
        Err(_) => {}
        Ok(p) => assert!(proof::verify(SMALL, &bad, &p).is_err()),
    }
    // Damaged bytes: every 97th byte flipped, and cut short.
    for i in (0..p.0.len()).step_by(97) {
        let mut q = p.clone();
        q.0[i] ^= 0x41;
        assert!(proof::verify(SMALL, &st, &q).is_err(), "byte {i}");
    }
    for len in [0, 1, 100, p.0.len() - 1] {
        let q = proof::Proof(p.0[..len].to_vec());
        assert!(proof::verify(SMALL, &st, &q).is_err());
    }
    // A proof of another shape.
    assert!(proof::verify(Shape::V1, &st, &p).is_err());
}

#[test]
#[cfg_attr(debug_assertions, ignore = "needs --release")]
fn production_shape_proves_and_has_100_proven_bits() {
    let (unique, johnson, conjectured) = proof::security(Shape::V1);
    println!("bits: {unique} unique decoding, {johnson} Johnson, {conjectured} conjectured");
    assert!(johnson >= 100);
    let old = proof::security_2020(Shape::V1);
    println!("by the bound of 2020: batch, fold, queries, all: {old:.1?}");
    assert!(old[3] >= 101.0);
    let w = witness(Shape::V1);
    let (st, p) = proof::prove(Shape::V1, &w, [3; 32], &[1; 32]).unwrap();
    proof::verify(Shape::V1, &st, &p).unwrap();
    assert!(p.0.len() <= proof::MAX_PROOF_BYTES);
}
