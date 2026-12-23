//! Proof bytes (section 5): a parse that accepts any lengths, then the
//! check of the exact shape (section 7.1, steps 4 to 6).

use crate::field::{E, F};
use crate::Reason;

pub type Digest = [u8; 32];

/// Everything as written, with whatever lengths the bytes give.
pub struct Raw {
    pub trace_root: Vec<Digest>,
    pub quotient_root: Vec<Digest>,
    pub mask_root: Option<Vec<Digest>>,
    pub trace_zeta: Vec<E>,
    pub trace_next: Option<Vec<E>>,
    pub pre_zeta: Option<Vec<E>>,
    pub pre_next: Option<Vec<E>>,
    pub quotient_zeta: Vec<Vec<E>>,
    pub mask_zeta: Option<Vec<E>>,
    pub extra: Vec<Vec<Vec<Vec<E>>>>,
    pub batch_witness: F,
    pub fold_roots: Vec<Vec<Digest>>,
    pub fold_witnesses: Vec<F>,
    pub input_openings: Vec<RawInput>,
    pub fold_openings: Vec<RawFold>,
    pub final_poly: Vec<E>,
    pub query_witness: F,
    pub height: u64,
    pub unused_witness: F,
}

pub struct RawInput {
    pub rows: Vec<Vec<Vec<F>>>,
    pub salts: Vec<Vec<Vec<F>>>,
    pub hashes: Vec<Digest>,
}

pub struct RawFold {
    pub siblings: Vec<Vec<E>>,
    pub salts: Vec<Vec<Vec<F>>>,
    pub hashes: Vec<Digest>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

type R<T> = Result<T, Reason>;

impl<'a> Reader<'a> {
    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        let end = self.at.checked_add(n).ok_or(Reason::Encoding)?;
        let s = self.bytes.get(self.at..end).ok_or(Reason::Encoding)?;
        self.at = end;
        Ok(s)
    }

    fn byte(&mut self) -> R<u8> {
        let s = self.take(1)?;
        s.first().copied().ok_or(Reason::Encoding)
    }

    /// Unsigned LEB128 in its shortest form, at most 2^64 - 1.
    fn leb(&mut self) -> R<u64> {
        let mut v: u64 = 0;
        for i in 0..10u32 {
            let b = self.byte()?;
            let low = (b & 0x7F) as u64;
            if i == 9 && low > 1 {
                return Err(Reason::Encoding); // above 2^64 - 1
            }
            v |= low << (7 * i);
            if b & 0x80 == 0 {
                if i > 0 && b == 0 {
                    return Err(Reason::Encoding); // not the shortest form
                }
                return Ok(v);
            }
        }
        Err(Reason::Encoding)
    }

    /// A list length, which may not exceed the bytes that remain.
    fn len(&mut self) -> R<usize> {
        let n = self.leb()?;
        if n > self.remaining() as u64 {
            return Err(Reason::Encoding);
        }
        Ok(n as usize)
    }

    fn option(&mut self) -> R<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Reason::Encoding),
        }
    }

    fn f(&mut self) -> R<F> {
        let s = self.take(4)?;
        let mut b = [0u8; 4];
        b.copy_from_slice(s);
        F::from_bytes(b).ok_or(Reason::Encoding)
    }

    fn e(&mut self) -> R<E> {
        let mut c = [F::ZERO; 5];
        for ci in c.iter_mut() {
            *ci = self.f()?;
        }
        Ok(E(c))
    }

    fn digest(&mut self) -> R<Digest> {
        let s = self.take(32)?;
        let mut d = [0u8; 32];
        d.copy_from_slice(s);
        Ok(d)
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> R<T>) -> R<Vec<T>> {
        let n = self.len()?;
        let mut v = Vec::new();
        for _ in 0..n {
            v.push(item(self)?);
        }
        Ok(v)
    }

    /// A list of roots: its length must be a power of two.
    fn roots(&mut self) -> R<Vec<Digest>> {
        let v = self.list(|r| r.digest())?;
        if !v.len().is_power_of_two() {
            return Err(Reason::Encoding);
        }
        Ok(v)
    }

    fn opt<T>(&mut self, item: impl FnMut(&mut Self) -> R<T>) -> R<Option<T>> {
        if self.option()? {
            let mut item = item;
            Ok(Some(item(self)?))
        } else {
            Ok(None)
        }
    }
}

/// Parse: section 5's rules for ENCODING.
pub fn parse(bytes: &[u8]) -> R<Raw> {
    let mut r = Reader { bytes, at: 0 };
    let trace_root = r.roots()?;
    let quotient_root = r.roots()?;
    let mask_root = r.opt(|r| r.roots())?;
    let trace_zeta = r.list(|r| r.e())?;
    let trace_next = r.opt(|r| r.list(|r| r.e()))?;
    let pre_zeta = r.opt(|r| r.list(|r| r.e()))?;
    let pre_next = r.opt(|r| r.list(|r| r.e()))?;
    match (&pre_zeta, &pre_next) {
        (None, Some(_)) => return Err(Reason::Encoding),
        (Some(a), _) if a.is_empty() => return Err(Reason::Encoding),
        (Some(a), Some(b)) if a.len() != b.len() => return Err(Reason::Encoding),
        _ => {}
    }
    let quotient_zeta = r.list(|r| r.list(|r| r.e()))?;
    let mask_zeta = r.opt(|r| r.list(|r| r.e()))?;
    let extra = r.list(|r| r.list(|r| r.list(|r| r.list(|r| r.e()))))?;
    let batch_witness = r.f()?;
    let fold_roots = r.list(|r| r.roots())?;
    let fold_witnesses = r.list(|r| r.f())?;
    let input_openings = r.list(|r| {
        Ok(RawInput {
            rows: r.list(|r| r.list(|r| r.list(|r| r.f())))?,
            salts: r.list(|r| r.list(|r| r.list(|r| r.f())))?,
            hashes: r.list(|r| r.digest())?,
        })
    })?;
    let fold_openings = r.list(|r| {
        Ok(RawFold {
            siblings: r.list(|r| r.list(|r| r.e()))?,
            salts: r.list(|r| r.list(|r| r.list(|r| r.f())))?,
            hashes: r.list(|r| r.digest())?,
        })
    })?;
    let final_poly = r.list(|r| r.e())?;
    let query_witness = r.f()?;
    let height = r.leb()?;
    let unused_witness = r.f()?;
    if r.remaining() != 0 {
        return Err(Reason::Encoding);
    }
    Ok(Raw {
        trace_root,
        quotient_root,
        mask_root,
        trace_zeta,
        trace_next,
        pre_zeta,
        pre_next,
        quotient_zeta,
        mask_zeta,
        extra,
        batch_witness,
        fold_roots,
        fold_witnesses,
        input_openings,
        fold_openings,
        final_poly,
        query_witness,
        height,
        unused_witness,
    })
}

pub const CHUNKS: usize = 8;

/// The numbers in which the three kinds of proof differ (sections 5 to 7,
/// and the table of section 12.3).
pub struct Dims {
    /// `tagged(...)` at the start of the transcript.
    pub start: &'static str,
    pub max_bytes: usize,
    /// log2 of the rows; the stated height is one more.
    pub n: u32,
    pub cols: usize,
    /// log2 of the blowup: the points are 2^(n + 1 + log_blowup).
    pub log_blowup: u32,
    /// Per fold round, log2 of how many values it folds into one.
    pub folds: &'static [u32],
    pub final_len: usize,
    pub queries: usize,
    /// Bits of work before the queries.
    pub query_work: u32,
    /// Bits of work before gamma, and before each beta.
    pub batch_work: u32,
    pub fold_work: u32,
    /// Constant seeds STARK, PCS, FRI, in hex.
    pub seeds: [&'static str; 3],
}

impl Dims {
    /// Bits of a query index, and the depth of the input trees.
    pub fn bits(&self) -> u32 {
        self.n + 1 + self.log_blowup
    }
}

/// One opened leaf of an input tree: per matrix its row and its salt.
pub struct Leaf {
    pub rows: Vec<Vec<F>>,
    pub salts: Vec<[F; 5]>,
}

pub struct InputTree {
    /// One leaf per query, in query order.
    pub leaves: Vec<Leaf>,
    pub hashes: Vec<Digest>,
}

pub struct FoldRound {
    /// Per query 2^e - 1 siblings and the salt.
    pub siblings: Vec<Vec<E>>,
    pub salts: Vec<[F; 5]>,
    pub hashes: Vec<Digest>,
}

/// A proof of the exact shape.
pub struct Proof {
    pub trace_root: Digest,
    pub quotient_root: Digest,
    pub mask_root: Digest,
    pub trace_zeta: Vec<E>,
    pub trace_next: Vec<E>,
    pub quotient_zeta: Vec<[E; 5]>,
    pub mask_zeta: [E; 5],
    pub extra_mask: [E; 5],
    pub extra_trace_zeta: [E; 5],
    pub extra_trace_next: [E; 5],
    pub extra_quotient: Vec<[E; 5]>,
    pub batch_witness: F,
    pub fold_roots: Vec<Digest>,
    pub fold_witnesses: Vec<F>,
    /// mask, trace, quotient
    pub inputs: Vec<InputTree>,
    pub folds: Vec<FoldRound>,
    pub final_poly: Vec<E>,
    pub query_witness: F,
}

fn arr<T: Copy + Default, const N: usize>(v: &[T]) -> R<[T; N]> {
    if v.len() != N {
        return Err(Reason::Shape);
    }
    let mut a = [T::default(); N];
    a.copy_from_slice(v);
    Ok(a)
}

fn one<T: Copy>(v: &[T]) -> R<T> {
    match v {
        [x] => Ok(*x),
        _ => Err(Reason::Shape),
    }
}

/// Section 7.1 steps 4, 5 and 6.
pub fn shape(raw: &Raw, dims: &Dims) -> R<Proof> {
    // 4. More than one root in any of fields 1, 2, 3, 12.
    let many = |v: &Vec<Digest>| v.len() > 1;
    if many(&raw.trace_root)
        || many(&raw.quotient_root)
        || raw.mask_root.as_ref().is_some_and(many)
        || raw.fold_roots.iter().any(many)
    {
        return Err(Reason::Shape);
    }
    // 5. Height.
    if raw.height != dims.n as u64 + 1 {
        return Err(Reason::Height);
    }
    // 6. Everything else.
    let trace_root = one(&raw.trace_root)?;
    let quotient_root = one(&raw.quotient_root)?;
    let mask_root = one(raw.mask_root.as_deref().ok_or(Reason::Shape)?)?;
    if raw.trace_zeta.len() != dims.cols {
        return Err(Reason::Shape);
    }
    let trace_next = raw.trace_next.clone().ok_or(Reason::Shape)?;
    if trace_next.len() != dims.cols {
        return Err(Reason::Shape);
    }
    if raw.pre_zeta.is_some() || raw.pre_next.is_some() {
        return Err(Reason::Shape);
    }
    if raw.quotient_zeta.len() != CHUNKS {
        return Err(Reason::Shape);
    }
    let quotient_zeta = raw
        .quotient_zeta
        .iter()
        .map(|c| arr::<E, 5>(c))
        .collect::<R<Vec<_>>>()?;
    let mask_zeta = arr::<E, 5>(raw.mask_zeta.as_deref().ok_or(Reason::Shape)?)?;

    // 10: mask tree 1,1,5; trace tree 1,2,5; quotient tree 8,1,5.
    let [ex_mask, ex_trace, ex_quot] = match raw.extra.as_slice() {
        [a, b, c] => [a, b, c],
        _ => return Err(Reason::Shape),
    };
    let extra_mask = match ex_mask.as_slice() {
        [m] => match m.as_slice() {
            [pt] => arr::<E, 5>(pt)?,
            _ => return Err(Reason::Shape),
        },
        _ => return Err(Reason::Shape),
    };
    let (extra_trace_zeta, extra_trace_next) = match ex_trace.as_slice() {
        [m] => match m.as_slice() {
            [p0, p1] => (arr::<E, 5>(p0)?, arr::<E, 5>(p1)?),
            _ => return Err(Reason::Shape),
        },
        _ => return Err(Reason::Shape),
    };
    if ex_quot.len() != CHUNKS {
        return Err(Reason::Shape);
    }
    let extra_quotient = ex_quot
        .iter()
        .map(|m| match m.as_slice() {
            [pt] => arr::<E, 5>(pt),
            _ => Err(Reason::Shape),
        })
        .collect::<R<Vec<_>>>()?;

    if raw.fold_roots.len() != dims.folds.len() || raw.fold_witnesses.len() != dims.folds.len() {
        return Err(Reason::Shape);
    }
    let fold_roots = raw.fold_roots.iter().map(|r| one(r)).collect::<R<Vec<_>>>()?;

    // 14: mask [10], trace [cols + 5], quotient [10 x 8]; salts of 5.
    let widths: [&[usize]; 3] = [&[10], &[dims.cols + 5], &[10; CHUNKS]];
    if raw.input_openings.len() != 3 {
        return Err(Reason::Shape);
    }
    let mut inputs = Vec::new();
    for (t, w) in raw.input_openings.iter().zip(widths.iter()) {
        if t.rows.len() != dims.queries || t.salts.len() != dims.queries {
            return Err(Reason::Shape);
        }
        let mut leaves = Vec::new();
        for (rows, salts) in t.rows.iter().zip(t.salts.iter()) {
            if rows.len() != w.len() || salts.len() != w.len() {
                return Err(Reason::Shape);
            }
            for (row, width) in rows.iter().zip(w.iter()) {
                if row.len() != *width {
                    return Err(Reason::Shape);
                }
            }
            let salts = salts
                .iter()
                .map(|s| arr::<F, 5>(s))
                .collect::<R<Vec<_>>>()?;
            leaves.push(Leaf {
                rows: rows.clone(),
                salts,
            });
        }
        inputs.push(InputTree {
            leaves,
            hashes: t.hashes.clone(),
        });
    }

    // 15: per query 2^e - 1 siblings, and 1 salt of 5.
    if raw.fold_openings.len() != dims.folds.len() {
        return Err(Reason::Shape);
    }
    let mut folds = Vec::new();
    for (f, e) in raw.fold_openings.iter().zip(dims.folds) {
        if f.siblings.len() != dims.queries || f.salts.len() != dims.queries {
            return Err(Reason::Shape);
        }
        let siblings = f
            .siblings
            .iter()
            .map(|s| if s.len() + 1 == 1 << e { Ok(s.clone()) } else { Err(Reason::Shape) })
            .collect::<R<Vec<_>>>()?;
        let salts = f
            .salts
            .iter()
            .map(|s| match s.as_slice() {
                [salt] => arr::<F, 5>(salt),
                _ => Err(Reason::Shape),
            })
            .collect::<R<Vec<_>>>()?;
        folds.push(FoldRound {
            siblings,
            salts,
            hashes: f.hashes.clone(),
        });
    }
    if raw.final_poly.len() != dims.final_len {
        return Err(Reason::Shape);
    }
    if raw.unused_witness != F::ZERO {
        return Err(Reason::Shape);
    }
    Ok(Proof {
        trace_root,
        quotient_root,
        mask_root,
        trace_zeta: raw.trace_zeta.clone(),
        trace_next,
        quotient_zeta,
        mask_zeta,
        extra_mask,
        extra_trace_zeta,
        extra_trace_next,
        extra_quotient,
        batch_witness: raw.batch_witness,
        fold_roots,
        fold_witnesses: raw.fold_witnesses.clone(),
        inputs,
        folds,
        final_poly: raw.final_poly.clone(),
        query_witness: raw.query_witness,
    })
}
