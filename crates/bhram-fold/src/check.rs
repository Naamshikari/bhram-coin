//! Checks filled tables without a proof. For tests and for tracking down
//! mistakes; nothing that matters depends on it.

use crate::tables::{FoldAir, Matrix};
use crate::wires::{E, F};
use p3_air::{Air, BaseAir, DebugConstraintBuilder};
use p3_field::PrimeCharacteristicRing;
use p3_lookup::debug_util::{check_lookups, LookupDebugInstance};
use p3_lookup::Lookups;
use p3_matrix::dense::RowMajorMatrixView;
use p3_matrix::stack::ViewPair;
use p3_matrix::Matrix as _;

/// Constraints broken between `row` and the next one.
pub fn row(air: &FoldAir, fixed: &Matrix, trace: &Matrix, public: &[F], row: usize) -> Vec<usize> {
    let h = trace.height();
    let view = |m: &'_ Matrix, r: usize| -> Vec<F> {
        m.values[r % h * m.width..(r % h + 1) * m.width].to_vec()
    };
    let (a, b) = (view(trace, row), view(trace, row + 1));
    let (fa, fb) = (view(fixed, row), view(fixed, row + 1));
    let periodic: Vec<F> = air.periodic_columns().iter().map(|c| c[row % c.len()]).collect();
    let mut builder: DebugConstraintBuilder<'_, F> = DebugConstraintBuilder::new(
        row,
        ViewPair::new(RowMajorMatrixView::new_row(&a), RowMajorMatrixView::new_row(&b)),
        ViewPair::new(RowMajorMatrixView::new_row(&fa), RowMajorMatrixView::new_row(&fb)),
        public,
        F::from_bool(row == 0),
        F::from_bool(row == h - 1),
        F::from_bool(row != h - 1),
        &periodic,
    );
    air.eval(&mut builder);
    builder.into_failures().iter().map(|f| f.constraint).collect()
}

/// The first broken constraint: (table, row, constraint).
pub fn constraints(airs: &[FoldAir], traces: &[Matrix], public: &[Vec<F>]) -> Option<(usize, usize, usize)> {
    for (i, ((air, t), p)) in airs.iter().zip(traces).zip(public).enumerate() {
        let fixed = air.preprocessed_trace()?;
        for r in 0..t.height() {
            if let Some(c) = row(air, &fixed, t, p, r).first() {
                return Some((i, r, *c));
            }
        }
    }
    None
}

/// Whether every value read is the value made.
pub fn buses(airs: &[FoldAir], traces: &[Matrix], public: &[Vec<F>]) -> bool {
    let fixed: Vec<_> = airs.iter().map(BaseAir::<F>::preprocessed_trace).collect();
    let lookups: Vec<_> = airs.iter().map(Lookups::<F>::from_air::<E, FoldAir>).collect();
    let instances: Vec<_> = (0..airs.len())
        .map(|i| LookupDebugInstance {
            main_trace: &traces[i],
            preprocessed_trace: &fixed[i],
            public_values: &public[i],
            lookups: &lookups[i],
            permutation_challenges: &[],
        })
        .collect();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_lookups(&instances))).is_ok()
}
