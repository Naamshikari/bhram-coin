#![allow(dead_code)]
use bhram_private::circuit::{col, PoolAir, Statement, DEPTH, F, ROWS};
use bhram_private::hash::{node, Digest};
use bhram_private::trace::{InputWitness, OutputWitness, Witness};
use p3_air::{Air, BaseAir, DebugConstraintBuilder};
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrixView;
use p3_matrix::stack::ViewPair;
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};

pub fn rng(seed: u64) -> ChaCha20Rng {
    ChaCha20Rng::seed_from_u64(seed)
}
pub fn bytes<const N: usize>(r: &mut ChaCha20Rng) -> [u8; N] {
    let mut b = [0; N];
    r.fill_bytes(&mut b);
    b
}

pub fn climb(leaf: Digest, position: u32, path: &[Digest; DEPTH]) -> Digest {
    path.iter().enumerate().fold(leaf, |n, (i, s)| {
        if position >> i & 1 == 0 {
            node(&n, s)
        } else {
            node(s, &n)
        }
    })
}

/// Two real inputs and two outputs. Both inputs share the root: the
/// second one's leaf is the first one's sibling.
pub fn honest(seed: u64, values: [u64; 4], value_in: u64, value_out: u64) -> (Statement, Witness) {
    let r = &mut rng(seed);
    let position = r.next_u32() % (1 << DEPTH);
    let mut input = |value, position| InputWitness {
        spend_key: bytes(r),
        nullifier_key: bytes(r),
        value,
        blinding: bytes(r),
        position,
        path: core::array::from_fn(|_| bytes(r)),
        dummy: false,
    };
    let mut a = input(values[0], position);
    let mut b = input(values[1], position ^ 1);
    b.path = a.path;
    a.path[0] = b.commitment();
    b.path[0] = a.commitment();
    let output = |r: &mut ChaCha20Rng, value| OutputWitness {
        owner: bytes(r),
        value,
        blinding: bytes(r),
    };
    let w = Witness {
        inputs: [a, b],
        outputs: [output(r, values[2]), output(r, values[3])],
    };
    let mut s = statement(&w, 7, value_in, value_out);
    s.context = bytes(r);
    (s, w)
}

pub fn statement(w: &Witness, tree: u32, value_in: u64, value_out: u64) -> Statement {
    Statement {
        root: climb(
            w.inputs[0].commitment(),
            w.inputs[0].position,
            &w.inputs[0].path,
        ),
        tree,
        nullifiers: [w.inputs[0].nullifier(tree), w.inputs[1].nullifier(tree)],
        commitments: [w.outputs[0].commitment(), w.outputs[1].commitment()],
        value_in,
        value_out,
        context: [9; 32],
    }
}

/// Constraint checking without a proof.
pub struct Checker {
    air: PoolAir,
    periodic: Vec<Vec<F>>,
    public: Vec<F>,
}
impl Checker {
    pub fn new(s: &Statement) -> Self {
        let air = PoolAir::default();
        Self {
            periodic: (0..ROWS).map(|r| air.periodic_values(r)).collect(),
            public: s.to_field().unwrap(),
            air,
        }
    }
    /// Constraints broken between `row` and the one after it.
    pub fn row(&self, trace: &[F], row: usize) -> Vec<usize> {
        let at = |r: usize| &trace[r * col::WIDTH..(r + 1) * col::WIDTH];
        let none = || RowMajorMatrixView::new(&[], 0);
        let mut b: DebugConstraintBuilder<'_, F> = DebugConstraintBuilder::new(
            row,
            ViewPair::new(
                RowMajorMatrixView::new_row(at(row)),
                RowMajorMatrixView::new_row(at((row + 1) % ROWS)),
            ),
            ViewPair::new(none(), none()),
            &self.public,
            F::from_bool(row == 0),
            F::from_bool(row == ROWS - 1),
            F::from_bool(row != ROWS - 1),
            &self.periodic[row],
        );
        self.air.eval(&mut b);
        b.into_failures().iter().map(|f| f.constraint).collect()
    }
    pub fn all(&self, trace: &[F]) -> Vec<usize> {
        let mut v: Vec<usize> = (0..ROWS).flat_map(|r| self.row(trace, r)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}
