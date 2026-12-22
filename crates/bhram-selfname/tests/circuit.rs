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
use p3_air::check_all_constraints;
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrix;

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
    let w = witness(Shape::V1);
    let (st, p) = proof::prove(Shape::V1, &w, [3; 32], &[1; 32]).unwrap();
    proof::verify(Shape::V1, &st, &p).unwrap();
    assert!(p.0.len() <= proof::MAX_PROOF_BYTES);
}
