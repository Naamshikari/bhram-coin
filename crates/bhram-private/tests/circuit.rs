//! The circuit, constraint by constraint, without proofs: every cell of
//! the trace is changed once, and every known way to cheat is tried.
mod common;
use bhram_core::params::SUPPLY_CAP_MICRO;
use bhram_private::circuit::{col, row_of, *};
use bhram_private::hash::{self, Role};
use bhram_private::trace::{generate, Trace, Witness};
use common::*;
use p3_field::PrimeCharacteristicRing;
use proptest::prelude::*;
use std::collections::BTreeSet;

fn trace(s: &Statement, w: &Witness) -> Vec<F> {
    generate(w, s.tree, s.value_in, s.value_out).values
}
fn broken(s: &Statement, w: &Witness) -> Vec<usize> {
    Checker::new(s).all(&trace(s, w))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 12, ..ProptestConfig::default() })]
    /// Any balanced payment within the cap satisfies the circuit.
    #[test]
    fn honest_payments_satisfy_it(seed: u64, a in 0..=SUPPLY_CAP_MICRO, b in 0..=SUPPLY_CAP_MICRO,
                                  cut: u64, out in any::<bool>()) {
        let total = a.checked_add(b).unwrap();
        let c = (cut % (total + 1)).min(SUPPLY_CAP_MICRO);
        let d = (total - c).min(SUPPLY_CAP_MICRO);
        let rest = total - c - d;
        let (c, value_in) = if out || c + 5 > SUPPLY_CAP_MICRO { (c, 0) } else { (c + 5, 5) };
        let (s, w) = honest(seed, [a, b, c, d], value_in, rest);
        prop_assert_eq!(broken(&s, &w), Vec::<usize>::new());
    }
    /// And nothing that does not balance, by however little.
    #[test]
    fn unbalanced_payments_do_not(seed: u64, a in 0..=SUPPLY_CAP_MICRO, b in 0..=SUPPLY_CAP_MICRO,
                                  c in 0u64..1 << 49, d in 0u64..1 << 49, i in 0..=SUPPLY_CAP_MICRO, o in 0..=SUPPLY_CAP_MICRO) {
        prop_assume!(a as u128 + b as u128 + i as u128 != c as u128 + d as u128 + o as u128);
        let (s, w) = honest(seed, [a, b, c, d], i, o);
        prop_assert!(!broken(&s, &w).is_empty());
    }
}

#[test]
fn unbalanced_by_one_or_by_a_limb() {
    let v = 1u64 << 40;
    for (extra, less) in [
        (1u64, 0u64),
        (0, 1),
        (1 << 25, 0),
        (0, 1 << 25),
        ((1 << 25) + 1, 0),
        (1 << 48, 0),
    ] {
        let (s, w) = honest(1, [v, v, v + extra, v - less], 0, 0);
        assert!(!broken(&s, &w).is_empty(), "{extra} {less}");
    }
}

/// Cells whose value means nothing. Everything else is pinned.
fn free(row: usize, column: usize) -> bool {
    let (slot, r) = (row / ROWS_PER_SLOT, row % ROWS_PER_SLOT);
    match column {
        col::A..col::CARRY => r < 2,
        col::CARRY..col::M => {
            let balance = row == ROWS - 1 && column < col::CARRY + 2;
            (r < 3 || r == 31) && !balance
        }
        col::DIR => {
            let node = slot < OUTPUT_SLOT && slot % INPUT_SLOTS >= 3;
            !(node && r == 0)
        }
        _ => false,
    }
}

/// Change every single cell of a valid trace. Each change breaks a
/// constraint, except in the cells listed above; and every one of the
/// constraints is broken by some change, so none is dead.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "needs --release: half a million evaluations"
)]
fn every_cell_and_every_constraint_matters() {
    let v = [
        SUPPLY_CAP_MICRO,
        12_345_678_901,
        SUPPLY_CAP_MICRO - 77,
        12_345_678_001,
    ];
    let (s, w) = honest(2, v, 0, 977);
    let c = Checker::new(&s);
    let mut t = trace(&s, &w);
    assert!(c.all(&t).is_empty());
    let mut hit = BTreeSet::new();
    for row in 0..ROWS {
        for column in 0..col::WIDTH {
            let at = row * col::WIDTH + column;
            let old = t[at];
            t[at] = if column < col::A || column == col::DIR || column == col::REAL {
                F::ONE - old
            } else if (col::CARRY..col::M).contains(&column) {
                if old == F::ZERO {
                    F::ONE
                } else {
                    old - F::ONE
                }
            } else {
                old + F::ONE
            };
            let mut fails = c.row(&t, row);
            fails.extend(c.row(&t, (row + ROWS - 1) % ROWS));
            assert_eq!(
                fails.is_empty(),
                free(row, column),
                "row {row} column {column}"
            );
            hit.extend(fails);
            // And out of range where a range is claimed.
            if column < col::A
                || (col::CARRY..col::M).contains(&column)
                || column == col::DIR
                || column == col::REAL
            {
                t[at] = F::from_u32(3);
                let fails = c.row(&t, row);
                assert!(!fails.is_empty(), "range: row {row} column {column}");
                hit.extend(fails);
            }
            t[at] = old;
        }
    }
    let count = p3_air::check_all_constraints(
        &PoolAir::default(),
        &p3_matrix::dense::RowMajorMatrix::new(t, col::WIDTH),
        &s.to_field().unwrap(),
        None,
    )
    .total_constraints_per_row;
    let missing: Vec<usize> = (0..count).filter(|i| !hit.contains(i)).collect();
    assert_eq!(missing, Vec::<usize>::new(), "constraints nothing breaks");
}

/// The single cells no constraint reads may all be anything at once, in
/// real and in dummy inputs: free one by one could still mean tied to
/// each other.
#[test]
fn unused_cells_together() {
    for dummy in [false, true] {
        let (s, mut w) = honest(13, [500, 0, 400, 100], 0, 0);
        w.inputs[1].dummy = dummy;
        let c = Checker::new(&s);
        let mut t = trace(&s, &w);
        let mut changed = 0;
        let mut x: u32 = 2_463_534_242;
        for (at, v) in t.iter_mut().enumerate() {
            let (row, column) = (at / col::WIDTH, at % col::WIDTH);
            if !free(row, column) {
                continue;
            }
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let range = match column {
                col::DIR => 2,
                col::CARRY..col::M => 3,
                _ => 1 << 30,
            };
            *v = F::from_u32(x % range);
            changed += 1;
        }
        // 64 slots: 2 rows of 16 limbs, 4 rows of 8 carries less two
        // cells, and dir everywhere but in 56 cells.
        assert_eq!(changed, 64 * (32 + 32) - 2 + ROWS - 56);
        assert_eq!(c.all(&t), Vec::<usize>::new());
    }
}

/// What one cell at a time cannot show: these columns are not used in
/// these slots, so the whole run may be anything. Nothing else may.
#[test]
fn unused_column_runs() {
    let (s, w) = honest(12, [500, 30, 400, 130], 0, 0);
    let c = Checker::new(&s);
    let t = trace(&s, &w);
    let free = |column: usize, slots: std::ops::Range<usize>, v: F| {
        let mut t = t.clone();
        for row in row_of(slots.start)..row_of(slots.end) {
            t[row * col::WIDTH + column] = v;
        }
        // Only these rows and the one before can notice.
        let from = row_of(slots.start) + ROWS - 1;
        (from..=from + row_of(slots.len())).all(|r| c.row(&t, r % ROWS).is_empty())
    };
    let odd = F::from_u32(1_234_567);
    let last = 2 * INPUT_SLOTS;
    for slot in 0..SLOTS {
        // The place of an input is kept only along its path.
        let node = slot < last && slot % INPUT_SLOTS >= 3;
        assert_eq!(free(col::POS, slot..slot + 1, odd), !node, "POS {slot}");
        let other = F::ONE - t[row_of(slot) * col::WIDTH + col::REAL];
        assert!(!free(col::REAL, slot..slot + 1, other), "REAL {slot}");
    }
    // The dummy flag means nothing for the outputs; of an input it can
    // only be cleared if that is worth nothing.
    assert!(free(col::REAL, last..SLOTS, F::ZERO));
    assert!(free(col::REAL, last..SLOTS, F::ONE));
    assert!(!free(col::REAL, last..SLOTS, odd));
    assert!(!free(col::REAL, 0..INPUT_SLOTS, F::ZERO));
    assert!(!free(col::REAL, INPUT_SLOTS..last, F::ZERO));
    // The kept key: free until the first OWNER sets it, then one run up
    // to the next OWNER, and one from there to the end.
    for l in 0..16 {
        assert!(free(col::NK + l, 0..1, odd));
        for slot in 1..SLOTS {
            assert!(!free(col::NK + l, slot..slot + 1, odd), "NK {l} {slot}");
        }
        assert!(!free(col::NK + l, 1..INPUT_SLOTS + 1, odd));
        assert!(!free(col::NK + l, INPUT_SLOTS + 1..SLOTS, odd));
    }
}

/// A slot from someone else's perfectly valid trace fits nowhere.
#[test]
fn no_slot_can_be_borrowed() {
    let v = [900, 100, 600, 400];
    let ((s, w), (s2, w2)) = (honest(3, v, 0, 0), honest(4, v, 0, 0));
    let (t, other) = (trace(&s, &w), trace(&s2, &w2));
    let c = Checker::new(&s);
    for slot in 0..SLOTS {
        let range = row_of(slot) * col::WIDTH..row_of(slot + 1) * col::WIDTH;
        let mut mixed = t.clone();
        mixed[range.clone()].copy_from_slice(&other[range]);
        assert!(!c.all(&mixed).is_empty(), "slot {slot}");
    }
}

#[test]
fn a_note_outside_the_tree_needs_to_be_worthless() {
    let (s, mut w) = honest(5, [500, 0, 500, 0], 0, 0);
    // Not in the tree: some other path.
    w.inputs[0].path[4] = [1; 32];
    assert!(!broken(&s, &w).is_empty());
    // Calling it a dummy does not help while it has a value.
    w.inputs[0].dummy = true;
    assert!(!broken(&s, &w).is_empty());
    // The worthless one may be a dummy.
    let (s, mut w) = honest(5, [500, 0, 500, 0], 0, 0);
    w.inputs[1].dummy = true;
    w.inputs[1].path[4] = [1; 32];
    assert_eq!(broken(&s, &w), Vec::<usize>::new());
    // Real for the value check, dummy for the root check: the flag
    // cannot change on the way.
    let (s, mut w) = honest(5, [500, 0, 500, 0], 0, 0);
    w.inputs[0].path[4] = [1; 32];
    let mut t = trace(&s, &w);
    for row in row_of(20)..row_of(INPUT_SLOTS) {
        t[row * col::WIDTH + col::REAL] = F::ZERO;
    }
    assert_eq!(Checker::new(&s).all(&t).len(), 1);
}

#[test]
fn spending_needs_both_keys_of_the_owner() {
    for change in [0, 1] {
        let (s, w) = honest(6, [500, 0, 500, 0], 0, 0);
        let mut thief = w.clone();
        if change == 0 {
            thief.inputs[0].spend_key[0] ^= 1;
        } else {
            thief.inputs[0].nullifier_key[31] ^= 128;
        }
        // The thief knows value, blinding, place and path, and may claim
        // whatever nullifier comes out.
        let mut claim = statement(&thief, s.tree, 0, 0);
        claim.root = s.root;
        assert!(!broken(&claim, &thief).is_empty());
    }
}

/// Second nullifiers for one note would be double spending.
#[test]
fn a_note_has_one_nullifier() {
    let (s, w) = honest(7, [500, 0, 500, 0], 0, 0);
    let cm = w.inputs[0].commitment();
    let nk = w.inputs[0].nullifier_key;
    let pos = w.inputs[0].position;
    const P: u32 = 0x7800_0001;
    let mut tries = vec![
        (nk, pos ^ (1 << 27), s.tree),
        (nk, pos, s.tree + 1),
        (nk, pos, 7 << 16),
    ];
    // The same place modulo 2^28, and modulo the field.
    tries.extend((1..16).map(|top| (nk, pos | top << 28, s.tree)));
    tries.push((nk, pos + P, s.tree));
    tries.push(([0; 32], pos, s.tree));
    for (key, position, tree) in tries {
        let mut t = Trace {
            width: col::WIDTH,
            values: trace(&s, &w),
            slot: 2,
        };
        t.compress(&key, &hash::nullifier_block(&cm, position, tree));
        let mut claim = s.clone();
        claim.nullifiers[0] = hash::nullifier(&key, &cm, position, tree);
        assert_ne!(claim.nullifiers[0], s.nullifiers[0]);
        let c = Checker::new(&claim);
        assert!(!c.all(&t.values).is_empty(), "{position:x} {tree}");
        // Also when the remembered key is changed to match.
        for slot in 1..=30 {
            t.slot = slot;
            for (i, word) in words(&key).iter().enumerate() {
                for r in 0..ROWS_PER_SLOT {
                    t.put_limbs(r, col::NK + 2 * i, *word);
                }
            }
        }
        assert!(!c.all(&t.values).is_empty(), "{position:x} {tree}");
    }
    // Rubbish in the unused part of the block.
    let mut block = hash::nullifier_block(&cm, pos, s.tree);
    block[63] = 1;
    let mut t = Trace {
        width: col::WIDTH,
        values: trace(&s, &w),
        slot: 2,
    };
    let mut claim = s.clone();
    claim.nullifiers[0] = t.compress(&nk, &block);
    assert!(!Checker::new(&claim).all(&t.values).is_empty());
}

/// Values that would wrap: 2^49 and more, the field size, "minus one".
#[test]
fn values_out_of_range() {
    const P: u64 = 0x7800_0001;
    for huge in [
        1 << 49,
        (1 << 49) + 5,
        1 << 63,
        u64::MAX,
        u64::MAX - 499,
        P << 25,
        P + (1 << 60),
    ] {
        // As an output, with a partner that makes the sum right mod 2^64.
        let partner = 500u64.wrapping_sub(huge) & ((1 << 49) - 1);
        let (s, w) = honest(8, [500, 0, huge, partner], 0, 0);
        assert!(!broken(&s, &w).is_empty(), "{huge:x}");
        // As an input.
        let (s, w) = honest(8, [huge, 0, huge & ((1 << 49) - 1), 0], 0, 0);
        assert!(!broken(&s, &w).is_empty(), "{huge:x}");
    }
    let (s, _) = honest(8, [500, 0, 500, 0], 0, 0);
    for v in [1u64 << 49, u64::MAX] {
        assert!(Statement {
            value_in: v,
            ..s.clone()
        }
        .to_field()
        .is_none());
        assert!(Statement {
            value_out: v,
            ..s.clone()
        }
        .to_field()
        .is_none());
    }
}

#[test]
fn every_public_value_is_bound() {
    let (s, w) = honest(9, [500, 9, 400, 9], 50, 150);
    let t = trace(&s, &w);
    assert!(Checker::new(&s).all(&t).is_empty());
    let changed: Vec<(&str, Statement)> = vec![
        (
            "root",
            Statement {
                root: hash::node(&s.root, &s.root),
                ..s.clone()
            },
        ),
        (
            "tree",
            Statement {
                tree: s.tree ^ 1 << 20,
                ..s.clone()
            },
        ),
        (
            "nullifier 0",
            Statement {
                nullifiers: [[3; 32], s.nullifiers[1]],
                ..s.clone()
            },
        ),
        (
            "nullifier 1",
            Statement {
                nullifiers: [s.nullifiers[0], [3; 32]],
                ..s.clone()
            },
        ),
        (
            "swapped",
            Statement {
                nullifiers: [s.nullifiers[1], s.nullifiers[0]],
                ..s.clone()
            },
        ),
        (
            "same twice",
            Statement {
                nullifiers: [s.nullifiers[0]; 2],
                ..s.clone()
            },
        ),
        (
            "commitment 0",
            Statement {
                commitments: [[3; 32], s.commitments[1]],
                ..s.clone()
            },
        ),
        (
            "commitment 1",
            Statement {
                commitments: [s.commitments[0], [3; 32]],
                ..s.clone()
            },
        ),
        (
            "value in",
            Statement {
                value_in: 51,
                ..s.clone()
            },
        ),
        (
            "value out",
            Statement {
                value_out: 151,
                ..s.clone()
            },
        ),
        (
            "both",
            Statement {
                value_in: 51,
                value_out: 150,
                ..s.clone()
            },
        ),
    ];
    for (what, claim) in changed {
        assert!(!Checker::new(&claim).all(&t).is_empty(), "{what}");
    }
}

/// The circuit's hash is the real BLAKE3: digests from the trace against
/// the `blake3` crate.
#[test]
fn trace_computes_blake3() {
    let r = &mut rng(10);
    for role in [Role::Owner, Role::Note, Role::Node] {
        for _ in 0..50 {
            let block: [u8; 64] = bytes(r);
            let mut t = Trace {
                width: col::WIDTH,
                values: F::zero_vec(ROWS * col::WIDTH),
                slot: 0,
            };
            assert_eq!(t.compress(role.key(), &block), hash::hash(role, &block));
        }
    }
    let keys = [Role::Owner.key(), Role::Note.key(), Role::Node.key()];
    assert!(keys[0] != keys[1] && keys[1] != keys[2] && keys[0] != keys[2]);
}
