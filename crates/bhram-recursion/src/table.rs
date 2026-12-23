//! The table of all circuits' matrices, and the decision of claims about it: docs/RECURSION-SPEC.md,
//! section 9. Circuit 0 is the triple of the hash blocks; circuit id >= 1 has up to 17 sparse matrices over
//! (glue constraint, word): C is number 0, A_i number 2 i + 1, B_i number 2 i + 2.
use crate::bits::Triple;
use crate::field::{F, K};
use crate::verify::{Claim, Dims, Factor, Native, Refused, Side, ID_BITS, M_BITS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub m: u8,
    pub row: u32,
    pub col: u32,
    pub k: K,
}

pub struct Table {
    pub dims: Dims,
    circuits: Vec<Vec<Entry>>,
    /// For each circuit the columns that have an entry, ascending, and for each entry its place in them.
    columns: Vec<(Vec<u32>, Vec<u32>)>,
}

/// prod over the variables, bit b of the index at p[b].
fn eq_vector(p: &[F]) -> Vec<F> {
    let mut v = vec![F::ONE];
    for &x in p {
        let hi: Vec<F> = v.iter().map(|e| *e * x).collect();
        for (e, h) in v.iter_mut().zip(&hi) {
            *e += *h;
        }
        v.extend(hi);
    }
    v
}

/// A side's weights as a product of two short vectors: entry i is low[i & mask] high[i >> bits].
pub(crate) struct Split {
    pub low: Vec<F>,
    pub high: Vec<F>,
}
impl Split {
    pub fn at(&self, i: usize) -> F {
        let l = self.low[i & (self.low.len() - 1)];
        // beyond the variables of the side the weight is the indicator of 0
        self.high.get(i >> self.low.len().trailing_zeros()).map_or(F::ZERO, |h| *h * l)
    }
}
pub(crate) fn split(s: &Side<Native>) -> Split {
    let eq: Vec<F> = s.eq.iter().map(|x| F(*x)).collect();
    match &s.low {
        Some(l) => Split { low: l.iter().map(|x| F(*x)).collect(), high: eq_vector(&eq) },
        None => {
            let (a, b) = eq.split_at(eq.len().div_ceil(2));
            Split { low: eq_vector(a), high: eq_vector(b) }
        }
    }
}
/// A side's weights over n variables as low[i & mask] high[i >> cut], with cut >= 6 a given number.
pub(crate) fn halves(s: &Side<Native>, n: usize, cut: usize) -> (Vec<F>, Vec<F>) {
    let from = if s.low.is_some() { 6 } else { 0 };
    let eq: Vec<F> = s.eq.iter().map(|x| F(*x)).chain(std::iter::repeat(F::ZERO)).take(n - from).collect();
    let (a, b) = eq.split_at(cut - from);
    let mut low = eq_vector(a);
    if let Some(l) = &s.low {
        low = low.iter().flat_map(|h| l.iter().map(move |x| *h * F(*x))).collect();
    }
    (low, eq_vector(b))
}
/// The weights of a claim over m, then id.
pub(crate) fn factors(f: &[Factor<Native>]) -> Vec<F> {
    let mut v = vec![F::ONE];
    for x in f {
        // the values at 0 and at 1
        let (a, b) = match x {
            Factor::Eq(p) => (F(*p) + F::ONE, F(*p)),
            Factor::Power(p) => (F::ONE, F(*p)),
        };
        let hi: Vec<F> = v.iter().map(|e| *e * b).collect();
        v.iter_mut().for_each(|e| *e = *e * a);
        v.extend(hi);
    }
    v
}

impl Table {
    /// `circuits`: the entries of circuits 1, 2, ... Refuses entries outside the dimensions.
    pub fn new(dims: Dims, triple: &Triple, circuits: Vec<Vec<Entry>>) -> Result<Table, Refused> {
        let mut all = vec![triple.entries()];
        all.extend(circuits);
        let fits = |e: &Entry| (e.m as usize) < 1 << M_BITS && (e.row as usize) < 1 << dims.rows && (e.col as usize) < 1 << dims.cols;
        if dims.cols > 30 || dims.rows > 30 || !triple.valid() || all.len() > 1 << ID_BITS || !all.iter().flatten().all(fits) {
            return Err(Refused::Circuit);
        }
        for c in &mut all {
            c.sort_unstable();
        }
        let columns = all
            .iter()
            .map(|c| {
                let mut cols: Vec<u32> = c.iter().map(|e| e.col).collect();
                cols.sort_unstable();
                cols.dedup();
                let at = c.iter().map(|e| cols.partition_point(|x| *x < e.col) as u32).collect();
                (cols, at)
            })
            .collect();
        Ok(Table { dims, circuits: all, columns })
    }
    pub fn circuit(&self, id: usize) -> &[Entry] {
        self.circuits.get(id).map_or(&[], |c| c)
    }
    pub(crate) fn columns(&self, id: usize) -> &(Vec<u32>, Vec<u32>) {
        &self.columns[id]
    }
    pub fn circuits(&self) -> usize {
        self.circuits.len()
    }
    /// The value that the claim must have.
    pub fn value(&self, c: &Claim<Native>) -> F {
        let (col, row, m, id) = (split(&c.col), split(&c.row), factors(&c.m), factors(&c.id));
        let mut out = F::ZERO;
        for (i, entries) in self.circuits.iter().enumerate() {
            if id[i] == F::ZERO {
                continue;
            }
            let (cols, at) = &self.columns[i];
            let weights: Vec<F> = cols.iter().map(|c| col.at(*c as usize)).collect();
            // one product for each row of a matrix, one for each stretch of rows with the same high bits
            let bits = row.low.len().trailing_zeros();
            let mut sum = F::ZERO;
            let mut from = 0;
            for stretch in entries.chunk_by(|a, b| (a.m, a.row >> bits) == (b.m, b.row >> bits)) {
                let Some(high) = row.high.get((stretch[0].row >> bits) as usize) else {
                    from += stretch.len();
                    continue;
                };
                let mut part = F::ZERO;
                for r in stretch.chunk_by(|a, b| a.row == b.row) {
                    let inner = r.iter().zip(&at[from..]).fold(F::ZERO, |s, (e, c)| {
                        let w = weights[*c as usize];
                        s + if e.k == K::ONE { w } else { w.scale(e.k) }
                    });
                    from += r.len();
                    part += inner * row.low[r[0].row as usize & (row.low.len() - 1)];
                }
                sum += part * *high * m[stretch[0].m as usize];
            }
            out += sum * id[i];
        }
        out
    }
    pub fn decide(&self, claims: &[Claim<Native>]) -> Result<(), Refused> {
        if claims.iter().all(|c| self.value(c) == F(c.value)) { Ok(()) } else { Err(Refused::Matrix) }
    }
    /// A digest of the whole table: what two verifiers must have in common.
    pub fn digest(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"bhr-tab1");
        for n in [self.dims.cols, self.dims.rows, self.circuits.len()] {
            h.update(&(n as u64).to_le_bytes());
        }
        for c in &self.circuits {
            h.update(&(c.len() as u64).to_le_bytes());
            for e in c {
                h.update(&[e.m]);
                h.update(&e.row.to_le_bytes());
                h.update(&e.col.to_le_bytes());
                h.update(&e.k.0.to_le_bytes());
            }
        }
        *h.finalize().as_bytes()
    }
}
