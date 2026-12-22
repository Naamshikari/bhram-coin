//! What the tree's verifier circuit needs from a hash: commitments,
//! openings and the transcript. `recursive` is written against this trait
//! only, so the hash of the tree's layers is one type argument.
//!
//! There is one implementation, BLAKE3. Which hash the layers use is not
//! decided (docs/FOLD.md).

use crate::inner::{self, Digest};
use crate::wires::{BuildError, Builder, Num, Word, F};
use p3_field::PrimeField32;

/// The bits of a query index, lowest first, in both kinds of wire.
pub struct IndexBits {
    pub words: [Word; 32],
    pub nums: [Num; 32],
}
impl IndexBits {
    pub fn value(&self, b: &Builder, bits: usize) -> usize {
        self.words[..bits].iter().rev().fold(0, |acc, w| acc << 1 | b.word_value(*w) as usize)
    }
}

/// Rows opened by one query in one tree: `(level, elements)`, the leaf
/// (level 0) first. A row at level l belongs to matrices with 2^l times
/// fewer rows than the tallest.
pub type Rows<I> = Vec<(usize, Vec<I>)>;

pub trait Hashing {
    /// A digest as a value and as wires.
    type Raw: Clone + PartialEq + core::fmt::Debug;
    type Digest: Clone;
    /// One hashed element of the base field.
    type Item: Copy;
    type Transcript;

    fn blank() -> Self::Raw;
    fn digest(b: &mut Builder, d: &Self::Raw) -> Self::Digest;
    fn item(b: &mut Builder, v: F) -> Self::Item;
    /// The same for a value that is part of the program.
    fn fixed_item(b: &mut Builder, v: F) -> Self::Item;
    fn base(b: &mut Builder, i: Self::Item) -> Num;
    fn number(b: &mut Builder, i: &[Self::Item; 5]) -> Num;
    /// items[0] + alpha items[1] + ...
    fn combine(b: &mut Builder, items: &[Self::Item], alpha: Num) -> Num;

    fn start(b: &mut Builder, domain: &[u8; 32]) -> Self::Transcript;
    fn observe(b: &mut Builder, t: &mut Self::Transcript, items: &[Self::Item]);
    fn observe_digest(b: &mut Builder, t: &mut Self::Transcript, d: &Self::Digest);
    /// One or two challenges in a row.
    fn challenges(b: &mut Builder, t: &mut Self::Transcript, n: usize) -> Result<Vec<Num>, BuildError>;
    fn grinding(b: &mut Builder, t: &mut Self::Transcript, witness: F, bits: usize) -> Result<(), BuildError>;
    fn index(b: &mut Builder, t: &mut Self::Transcript) -> Result<IndexBits, BuildError>;

    /// All rows are where the index bits `from..from + height` say, in the
    /// tree of that height under `root`. `pruned` is the shared form of
    /// the paths.
    fn open(
        b: &mut Builder,
        rows: &[Rows<Self::Item>],
        queries: &[IndexBits],
        from: usize,
        height: usize,
        pruned: &[Self::Raw],
        root: &Self::Digest,
    ) -> Result<(), BuildError>;
}

pub enum Blake3 {}

impl Hashing for Blake3 {
    type Raw = Digest;
    type Digest = [Word; 8];
    type Item = Word;
    type Transcript = inner::Transcript;

    fn blank() -> Digest {
        [0; 8]
    }
    fn digest(b: &mut Builder, d: &Digest) -> [Word; 8] {
        b.digest(d)
    }
    fn item(b: &mut Builder, v: F) -> Word {
        b.hashed_word(v)
    }
    fn fixed_item(b: &mut Builder, v: F) -> Word {
        b.fixed_word(v.to_unique_u32())
    }
    fn base(b: &mut Builder, i: Word) -> Num {
        b.base_number_of(i)
    }
    fn number(b: &mut Builder, i: &[Word; 5]) -> Num {
        b.number_of(i)
    }
    fn combine(b: &mut Builder, items: &[Word], alpha: Num) -> Num {
        b.combine(items, alpha)
    }

    fn start(b: &mut Builder, domain: &[u8; 32]) -> inner::Transcript {
        let mut t = inner::Transcript { input: vec![], output: None };
        t.observe(inner::words_of(domain).map(|w| b.fixed_word(w)));
        t
    }
    fn observe(_: &mut Builder, t: &mut inner::Transcript, items: &[Word]) {
        if !items.is_empty() {
            t.observe(items.iter().copied());
        }
    }
    fn observe_digest(_: &mut Builder, t: &mut inner::Transcript, d: &[Word; 8]) {
        t.observe(*d);
    }
    fn challenges(b: &mut Builder, t: &mut inner::Transcript, n: usize) -> Result<Vec<Num>, BuildError> {
        t.challenges(b, n)
    }
    fn grinding(b: &mut Builder, t: &mut inner::Transcript, witness: F, bits: usize) -> Result<(), BuildError> {
        t.grinding(b, witness, bits)
    }
    fn index(b: &mut Builder, t: &mut inner::Transcript) -> Result<IndexBits, BuildError> {
        let (words, nums) = t.bits(b)?;
        Ok(IndexBits { words, nums })
    }

    fn open(
        b: &mut Builder,
        rows: &[Rows<Word>],
        queries: &[IndexBits],
        from: usize,
        height: usize,
        pruned: &[Digest],
        root: &[Word; 8],
    ) -> Result<(), BuildError> {
        let low = height
            .checked_sub(inner::LOG_TOPS)
            .ok_or(BuildError::Program("a tree lower than its shared top"))?;
        let level_ok = |r: &Rows<Word>| {
            r.first().is_some_and(|r| r.0 == 0)
                && r.windows(2).all(|w| w[0].0 < w[1].0)
                && r.last().is_some_and(|r| r.0 <= low)
        };
        if !rows.iter().all(level_ok) {
            return Err(BuildError::Program("rows of a tree out of order"));
        }
        let mut leaves = vec![];
        let mut shorter = vec![];
        for (rows, q) in rows.iter().zip(queries) {
            let index = q.value(b, from + height) >> from;
            leaves.push((index, inner::leaf_digest(&rows[0].1, b)));
            shorter.push(rows[1..].iter().map(|(l, w)| (*l, inner::leaf_digest(w, b))).collect());
        }
        let paths = inner::full_paths(&leaves, &shorter, pruned, height);
        let split = from + low;
        let bits: Vec<&[Word]> = queries.iter().map(|q| &q.words[from..split]).collect();
        let top: Vec<&[Num]> = queries.iter().map(|q| &q.nums[split..from + height]).collect();
        inner::open(b, rows, &bits, &top, &paths, root);
        Ok(())
    }
}
