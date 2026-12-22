//! The circuit as it is written down: numbered wires, each made once and
//! read any number of times, and the rows that connect them.
//!
//! A [`Builder`] runs a computation on real values and records which row
//! of which table did it. The recorded *program* (everything but the
//! values) must not depend on the values; `Program` compares and commits
//! only to that part.
//!
//! Two kinds of wire. A word is 32 bits in two 16-bit halves, for
//! hashing. A number is an element of the degree-5 extension field.
//! Tables exchange `(wire, value)` over one LogUp bus per kind: the row
//! that makes a wire gives it as often as it is read. Wire numbers and
//! counts are fixed columns, so a wire has exactly one value.

use crate::blake;
use p3_baby_bear::BabyBear;
use p3_field::extension::BinomialExtensionField;
use p3_field::{BasedVectorSpace, Field, PrimeCharacteristicRing};
use p3_lookup::{Count, InteractionBuilder};
use std::collections::HashMap;

pub type F = BabyBear;
pub type E = BinomialExtensionField<F, 5>;

#[derive(Clone, Copy)]
pub enum Bus {
    Word,
    Number,
}
impl Bus {
    pub fn push<AB: InteractionBuilder, const N: usize>(
        self,
        builder: &mut AB,
        wire: AB::Expr,
        value: [AB::Expr; N],
        count: AB::Expr,
    ) {
        let name = match self {
            Self::Word => "word",
            Self::Number => "number",
        };
        let fields = std::iter::once(wire).chain(value);
        // Counts are fixed columns, at most the number of rows in all.
        builder.push_interaction(name, fields, Count::bounded(count, 1));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Word(pub u32);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Num(pub u32);

/// How a row touches a wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pin {
    #[default]
    None,
    Make(u32),
    Read(u32),
}

/// d = m a b + p a + q c + k + x X
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    pub pins: [Pin; 4],
    pub m: F,
    pub p: F,
    pub q: F,
    pub k: F,
    pub x: F,
}

/// Words to one number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pack {
    /// Consecutive wires; the first is `words[0]`.
    pub words: [Pin; 5],
    pub num: Pin,
    /// Factor of each word in its coefficient, or all 0 and
    /// `halves`: coefficients are the halves of the first two words.
    pub scale: [F; 3],
    pub halves: bool,
}

/// acc = acc * alpha + word, over a run of words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub words: Vec<Pin>,
    pub alpha: Pin,
    pub out: Pin,
}

/// A word and its 32 bits, as words and as numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub word: Pin,
    pub bit_words: [Pin; 32],
    pub bit_nums: [Pin; 32],
}

/// One BLAKE3 compression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub cv: [Pin; 8],
    pub message: [Pin; 16],
    pub digest: [Pin; 8],
    pub tail: u32,
    /// Path bit, if this is a NODE.
    pub dir: Option<Pin>,
}
#[derive(Debug, Clone)]
pub struct SlotValues {
    pub cv: [u32; 8],
    pub message: [u32; 16],
    pub dir: Option<bool>,
}

/// Part of the program that is the same for every witness.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Program {
    pub slots: Vec<Slot>,
    pub gates: Vec<Gate>,
    pub packs: Vec<Pack>,
    pub runs: Vec<Run>,
    pub splits: Vec<Split>,
    /// Fixed words, and after them the public ones.
    pub constants: Vec<(Pin, u32)>,
    pub public: Vec<Pin>,
    pub word_reads: Vec<u32>,
    pub num_reads: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Values {
    pub words: Vec<u32>,
    pub nums: Vec<E>,
    pub slots: Vec<SlotValues>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildError {
    /// A wire that is read but made nowhere, or the like. A mistake here,
    /// never caused by input.
    Program(&'static str),
    /// Rejection sampling ran past two digests. Fewer than one proof in 2^30.
    Unlucky,
}

#[derive(Default)]
pub struct Builder {
    pub program: Program,
    pub values: Values,
    word_made: Vec<bool>,
    num_made: Vec<bool>,
    fixed_words: HashMap<u32, Word>,
    fixed_nums: HashMap<(F, F), Num>,
}

/// R^-1: hashes read the Montgomery form of a field element.
fn unmonty() -> F {
    F::from_u64(1 << 32).inverse()
}

impl Builder {
    pub fn word(&mut self, v: u32) -> Word {
        self.values.words.push(v);
        self.program.word_reads.push(0);
        self.word_made.push(false);
        Word((self.values.words.len() - 1) as u32)
    }
    pub fn num(&mut self, v: E) -> Num {
        self.values.nums.push(v);
        self.program.num_reads.push(0);
        self.num_made.push(false);
        Num((self.values.nums.len() - 1) as u32)
    }
    pub fn word_value(&self, w: Word) -> u32 {
        self.values.words[w.0 as usize]
    }
    pub fn value(&self, n: Num) -> E {
        self.values.nums[n.0 as usize]
    }
    /// The first row to touch a wire makes it.
    fn pin_word(&mut self, w: Word) -> Pin {
        let i = w.0 as usize;
        if std::mem::replace(&mut self.word_made[i], true) {
            self.program.word_reads[i] += 1;
            Pin::Read(w.0)
        } else {
            Pin::Make(w.0)
        }
    }
    fn pin(&mut self, n: Num) -> Pin {
        let i = n.0 as usize;
        if std::mem::replace(&mut self.num_made[i], true) {
            self.program.num_reads[i] += 1;
            Pin::Read(n.0)
        } else {
            Pin::Make(n.0)
        }
    }

    pub fn fixed_word(&mut self, v: u32) -> Word {
        if let Some(w) = self.fixed_words.get(&v) {
            return *w;
        }
        let w = self.word(v);
        let pin = self.pin_word(w);
        self.program.constants.push((pin, v));
        self.fixed_words.insert(v, w);
        w
    }
    /// Make `w` a public output.
    pub fn publish(&mut self, w: Word) {
        let pin = self.pin_word(w);
        self.program.public.push(pin);
    }

    /// m a b + p a + q c + k + x X. `None` stands for 0.
    pub fn gate(&mut self, g: [Option<Num>; 3], c: [F; 5]) -> Num {
        let v = self.gate_value(g, c);
        let d = self.num(v);
        self.gate_into(g, c, d);
        d
    }
    fn gate_value(&self, [a, b, c]: [Option<Num>; 3], [m, p, q, k, x]: [F; 5]) -> E {
        let at = |n: Option<Num>| n.map_or(E::ZERO, |n| self.value(n));
        at(a) * at(b) * m + at(a) * p + at(c) * q + k + gen() * x
    }
    /// The same with a given result, which it must equal.
    pub fn gate_into(&mut self, [a, b, c]: [Option<Num>; 3], [m, p, q, k, x]: [F; 5], d: Num) {
        let mut pin = |n: Option<Num>| n.map_or(Pin::None, |n| self.pin(n));
        let pins = [pin(a), pin(b), pin(c), pin(Some(d))];
        self.program.gates.push(Gate { pins, m, p, q, k, x });
    }
    pub fn fixed(&mut self, k: F) -> Num {
        self.fixed_pair(k, F::ZERO)
    }
    fn fixed_pair(&mut self, k: F, x: F) -> Num {
        if let Some(n) = self.fixed_nums.get(&(k, x)) {
            return *n;
        }
        let n = self.gate([None; 3], [F::ZERO, F::ZERO, F::ZERO, k, x]);
        self.fixed_nums.insert((k, x), n);
        n
    }
    /// The generator X of the extension.
    pub fn x(&mut self) -> Num {
        self.fixed_pair(F::ZERO, F::ONE)
    }
    pub fn mul(&mut self, a: Num, b: Num) -> Num {
        self.gate([Some(a), Some(b), None], [F::ONE, F::ZERO, F::ZERO, F::ZERO, F::ZERO])
    }
    /// a b + c
    pub fn mul_add(&mut self, a: Num, b: Num, c: Num) -> Num {
        self.gate([Some(a), Some(b), Some(c)], [F::ONE, F::ZERO, F::ONE, F::ZERO, F::ZERO])
    }
    /// p a + q c + k
    pub fn linear(&mut self, p: F, a: Num, q: F, c: Num, k: F) -> Num {
        self.gate([Some(a), None, Some(c)], [F::ZERO, p, q, k, F::ZERO])
    }
    pub fn scale(&mut self, p: F, a: Num, k: F) -> Num {
        self.gate([Some(a), None, None], [F::ZERO, p, F::ZERO, k, F::ZERO])
    }
    pub fn sub(&mut self, a: Num, c: Num) -> Num {
        self.linear(F::ONE, a, F::NEG_ONE, c, F::ZERO)
    }
    pub fn add(&mut self, a: Num, c: Num) -> Num {
        self.linear(F::ONE, a, F::ONE, c, F::ZERO)
    }
    pub fn assert_equal(&mut self, a: Num, b: Num) {
        let c = [F::ZERO, F::ONE, F::ZERO, F::ZERO, F::ZERO];
        self.gate_into([Some(a), None, None], c, b);
    }
    /// 1 / a; no proof exists if `a` is 0.
    pub fn inverse(&mut self, a: Num) -> Num {
        let inv = self.num(self.value(a).try_inverse().unwrap_or(E::ZERO));
        let one = self.fixed(F::ONE);
        let c = [F::ONE, F::ZERO, F::ZERO, F::ZERO, F::ZERO];
        self.gate_into([Some(a), Some(inv), None], c, one);
        inv
    }
    /// 1 if `a` is not 0, else 0.
    pub fn is_not_zero(&mut self, a: Num) -> Num {
        let inv = self.num(self.value(a).try_inverse().unwrap_or(E::ZERO));
        let yes = self.mul(a, inv);
        // a (1 - yes) = 0. If a = 0 then yes = 0, else yes = 1.
        let zero = self.fixed(F::ZERO);
        let c = [F::NEG_ONE, F::ONE, F::ZERO, F::ZERO, F::ZERO];
        self.gate_into([Some(a), Some(yes), None], c, zero);
        yes
    }
    /// b if `bit`, else a.
    pub fn select(&mut self, bit: Num, a: Num, b: Num) -> Num {
        let d = self.sub(b, a);
        self.mul_add(bit, d, a)
    }
    pub fn power_of_2(&mut self, a: Num, log: usize) -> Num {
        (0..log).fold(a, |a, _| self.mul(a, a))
    }

    fn pack(&mut self, words: &[Word], scale: F, num: Option<Num>) -> Num {
        debug_assert!(words.windows(2).all(|w| w[0].0 + 1 == w[1].0));
        let mut v = [F::ZERO; 5];
        for (v, w) in v.iter_mut().zip(words) {
            *v = F::from_u32(self.word_value(*w)) * scale;
        }
        let v = E::from_basis_coefficients_fn(|i| v[i]);
        let num = num.unwrap_or_else(|| self.num(v));
        let used = |i: usize| if words.len() > i { scale } else { F::ZERO };
        let scale = [used(0), used(1), used(2)];
        let mut pins = [Pin::None; 5];
        for (p, w) in pins.iter_mut().zip(words) {
            *p = self.pin_word(*w);
        }
        let num = self.pin(num);
        self.program.packs.push(Pack { words: pins, num, scale, halves: false });
        match num {
            Pin::Make(n) | Pin::Read(n) => Num(n),
            Pin::None => Num(0),
        }
    }
    /// Five fresh words that hash as the number `v`.
    pub fn hashed_words(&mut self, v: E) -> [Word; 5] {
        let c: &[F] = v.as_basis_coefficients_slice();
        core::array::from_fn(|i| self.hashed_word(c[i]))
    }
    pub fn hashed_word(&mut self, v: F) -> Word {
        self.word(p3_field::PrimeField32::to_unique_u32(&v))
    }
    pub fn number_of(&mut self, words: &[Word; 5]) -> Num {
        self.pack(words, unmonty(), None)
    }
    pub fn base_number_of(&mut self, word: Word) -> Num {
        self.pack(&[word], unmonty(), None)
    }
    /// a if `bit` is 0, else b, digest by digest.
    pub fn select_digest(&mut self, bit: Num, a: &[Word; 8], b: &[Word; 8]) -> [Word; 8] {
        let mut out = [Word(0); 8];
        let picked = self.value(bit) == E::ONE;
        for (i, w) in out.iter_mut().enumerate() {
            let v = self.word_value(if picked { b[i] } else { a[i] });
            *w = self.word(v);
        }
        let (x, y) = (self.digest_numbers(a), self.digest_numbers(b));
        for i in 0..4 {
            let z = self.select(bit, x[i], y[i]);
            self.halves_into([out[2 * i], out[2 * i + 1]], z);
        }
        out
    }
    pub fn digest(&mut self, d: &[u32; 8]) -> [Word; 8] {
        d.map(|v| self.word(v))
    }
    /// A digest as four numbers whose coefficients are its halves.
    pub fn digest_numbers(&mut self, d: &[Word; 8]) -> [Num; 4] {
        core::array::from_fn(|i| self.halves([d[2 * i], d[2 * i + 1]]))
    }
    /// The way back. The halves are 16-bit because hashing the words, or
    /// the words they were picked from, checks that.
    pub fn digest_of_numbers(&mut self, n: &[Num; 4]) -> [Word; 8] {
        let d: [u32; 8] = core::array::from_fn(|i| {
            let v = self.value(n[i / 2]);
            let c: &[F] = v.as_basis_coefficients_slice();
            let half = |k: usize| p3_field::PrimeField32::as_canonical_u32(&c[k]);
            (half(2 * (i % 2) + 1) << 16) | half(2 * (i % 2))
        });
        let out = self.digest(&d);
        for i in 0..4 {
            self.halves_into([out[2 * i], out[2 * i + 1]], n[i]);
        }
        out
    }
    fn halves(&mut self, w: [Word; 2]) -> Num {
        let h = |i: usize| {
            let v = self.word_value(w[i / 2]);
            F::from_u32(if i % 2 == 0 { v & 0xffff } else { v >> 16 })
        };
        let v = E::from_basis_coefficients_fn(|i| if i < 4 { h(i) } else { F::ZERO });
        let n = self.num(v);
        self.halves_into(w, n);
        n
    }
    fn halves_into(&mut self, w: [Word; 2], n: Num) {
        debug_assert!(w[0].0 + 1 == w[1].0);
        let words = [self.pin_word(w[0]), self.pin_word(w[1]), Pin::None, Pin::None, Pin::None];
        let num = self.pin(n);
        self.program.packs.push(Pack { words, num, scale: [F::ZERO; 3], halves: true });
    }

    /// words[0] + alpha words[1] + ... of field elements as hashed.
    pub fn combine(&mut self, words: &[Word], alpha: Num) -> Num {
        let a = self.value(alpha);
        let v = words.iter().rev().fold(E::ZERO, |acc, w| {
            acc * a + F::from_u32(self.word_value(*w)) * unmonty()
        });
        let out = self.num(v);
        let alpha = self.pin(alpha);
        let words = words.iter().rev().map(|w| self.pin_word(*w)).collect();
        let pin = self.pin(out);
        self.program.runs.push(Run { words, alpha, out: pin });
        out
    }

    /// The bits of a word, lowest first, as words and as numbers.
    pub fn split(&mut self, w: Word) -> ([Word; 32], [Num; 32]) {
        let v = self.word_value(w);
        let words: [Word; 32] = core::array::from_fn(|i| self.word(v >> i & 1));
        let nums: [Num; 32] = core::array::from_fn(|i| self.num(E::from_u32(v >> i & 1)));
        let word = self.pin_word(w);
        let bit_words = words.map(|w| self.pin_word(w));
        let bit_nums = nums.map(|n| self.pin(n));
        self.program.splits.push(Split { word, bit_words, bit_nums });
        (words, nums)
    }

    fn slot(&mut self, cv: [Word; 8], message: [Word; 16], tail: u32) -> [u32; 8] {
        let v = SlotValues {
            cv: cv.map(|w| self.word_value(w)),
            message: message.map(|w| self.word_value(w)),
            dir: None,
        };
        let digest = blake::compress(&v.cv, &v.message, tail);
        self.values.slots.push(v);
        let slot = Slot {
            cv: cv.map(|w| self.pin_word(w)),
            message: message.map(|w| self.pin_word(w)),
            digest: [Pin::None; 8],
            tail,
            dir: None,
        };
        self.program.slots.push(slot);
        digest
    }
    fn digest_wires(&mut self, digest: [u32; 8]) -> [Word; 8] {
        let words = digest.map(|v| self.word(v));
        let pins = words.map(|w| self.pin_word(w));
        if let Some(slot) = self.program.slots.last_mut() {
            slot.digest = pins;
        }
        words
    }
    fn standard_start(&mut self) -> [Word; 8] {
        blake::IV8.map(|v| self.fixed_word(v))
    }

    /// Compressions of a BLAKE3 subtree. The digest of the last one is
    /// returned by value; it is the last slot.
    fn subtree(&mut self, words: &[Word], first_chunk: u32, root: u32) -> [u32; 8] {
        const CHUNK_WORDS: usize = 256;
        if words.len() > CHUNK_WORDS {
            let mut left = CHUNK_WORDS;
            while left * 2 < words.len() {
                left *= 2;
            }
            let (l, r) = words.split_at(left);
            let l = self.subtree(l, first_chunk, 0);
            let l = self.digest_wires(l);
            let r = self.subtree(r, first_chunk + (left / CHUNK_WORDS) as u32, 0);
            let r = self.digest_wires(r);
            let start = self.standard_start();
            let message = core::array::from_fn(|i| if i < 8 { l[i] } else { r[i - 8] });
            return self.slot(start, message, blake::tail(blake::PARENT | root, 64, 0));
        }
        let mut cv = self.standard_start();
        let blocks = words.chunks(16).len();
        let zero = self.fixed_word(0);
        let mut digest = [0; 8];
        for (i, block) in words.chunks(16).enumerate() {
            if i > 0 {
                cv = self.digest_wires(digest);
            }
            let mut flags = 0;
            if i == 0 {
                flags |= blake::CHUNK_START;
            }
            if i + 1 == blocks {
                flags |= blake::CHUNK_END | root;
            }
            let message = core::array::from_fn(|w| block.get(w).copied().unwrap_or(zero));
            let len = 4 * block.len() as u32;
            digest = self.slot(cv, message, blake::tail(flags, len, first_chunk));
        }
        digest
    }

    /// BLAKE3 of some words (at least one).
    pub fn hash(&mut self, words: &[Word]) -> [Word; 8] {
        let digest = self.subtree(words, 0, blake::ROOT);
        self.digest_wires(digest)
    }

    /// The same with a given result, which it must equal.
    pub fn hash_to(&mut self, words: &[Word], digest: &[Word; 8]) {
        self.open_path(words, &[], &[], digest);
    }

    /// Hash a leaf, climb the Merkle path and end at `root`.
    pub fn open_path(
        &mut self,
        leaf: &[Word],
        bits: &[Word],
        siblings: &[[u32; 8]],
        root: &[Word; 8],
    ) {
        self.open_mixed_path(&[(0, leaf)], bits, siblings, root);
    }

    /// The same in a tree over matrices of several heights: `rows` are
    /// `(level, words)` from the leaf (level 0) up. After `level` steps the
    /// node is hashed together with the hash of the shorter matrix's row.
    pub fn open_mixed_path(
        &mut self,
        rows: &[(usize, &[Word])],
        bits: &[Word],
        siblings: &[[u32; 8]],
        root: &[Word; 8],
    ) {
        let mut rows = rows.iter().peekable();
        let leaf = rows.next().map_or(&[][..], |r| r.1);
        let mut digest = self.subtree(leaf, 0, blake::ROOT);
        for level in 0..=bits.len() {
            if let Some((_, row)) = rows.next_if(|r| r.0 == level) {
                let node = self.digest_wires(digest);
                let row = self.hash(row);
                let start = self.standard_start();
                let message = core::array::from_fn(|i| if i < 8 { node[i] } else { row[i - 8] });
                digest = self.slot(start, message, blake::NODE_TAIL);
            }
            let (Some(bit), Some(sibling)) = (bits.get(level), siblings.get(level)) else {
                break;
            };
            let dir = self.word_value(*bit) == 1;
            let (l, r) = if dir { (sibling, &digest) } else { (&digest, sibling) };
            let message = core::array::from_fn(|i| if i < 8 { l[i] } else { r[i - 8] });
            let v = SlotValues { cv: blake::IV8, message, dir: Some(dir) };
            digest = blake::compress(&v.cv, &v.message, blake::NODE_TAIL);
            self.values.slots.push(v);
            let dir = Some(self.pin_word(*bit));
            self.program.slots.push(Slot {
                cv: [Pin::None; 8],
                message: [Pin::None; 16],
                digest: [Pin::None; 8],
                tail: blake::NODE_TAIL,
                dir,
            });
        }
        let pins = root.map(|w| self.pin_word(w));
        if let Some(slot) = self.program.slots.last_mut() {
            slot.digest = pins;
        }
    }

    /// Every wire is made exactly once: the first touch makes it.
    pub fn finish(self) -> Result<(Program, Values), BuildError> {
        if self.word_made.contains(&false) || self.num_made.contains(&false) {
            return Err(BuildError::Program("a wire that nothing touches"));
        }
        Ok((self.program, self.values))
    }
}

pub fn gen() -> E {
    E::from_basis_coefficients_fn(|i| if i == 1 { F::ONE } else { F::ZERO })
}
