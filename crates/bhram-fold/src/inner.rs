//! The pool's proof check, written as a circuit.
//!
//! This follows `p3_uni_stark::verify` with the pool's configuration
//! step by step: the transcript, the constraints at the random point,
//! and FRI with its Merkle paths. Everything that has a fixed size is
//! fixed here, so there is one circuit for every pool proof.
//!
//! One difference from the native check: a hashed 32-bit word above the
//! field's modulus is taken for its residue instead of being refused.
//! Words are what is committed to, and each stands for one element, so
//! the argument is the same with this encoding. Every validator checks
//! the raw proof natively first.

use crate::wires::{BuildError, Builder, Num, Word, E, F};
use bhram_private::circuit::{public, PoolAir};
use bhram_private::proof::{self as pool, Config, LOG_BLOWUP, LOG_DEGREE, QUERIES};
use p3_air::symbolic::{
    get_symbolic_constraints, AirLayout, BaseEntry, BaseLeaf, SymbolicExpr, SymbolicExpression,
};
use p3_air::BaseAir;
use p3_challenger::CanObserve;
use p3_commit::PolynomialSpace;
use p3_field::coset::TwoAdicMultiplicativeCoset;
use p3_field::{Field, PrimeCharacteristicRing, PrimeField32, TwoAdicField};
use p3_fri::{FriShape, PcsShape};
use p3_uni_stark::StarkShape;
use std::collections::{BTreeMap, HashMap};

pub type Digest = [u32; 8];
pub type RawProof = p3_uni_stark::Proof<Config>;

const LOG_ROWS: usize = LOG_DEGREE - 1;
/// Random codewords beside every committed matrix, and salt per leaf.
const MASKS: usize = 5;
const SALT: usize = 5;
const LOG_TOP: usize = LOG_DEGREE + LOG_BLOWUP;

/// What does not depend on any proof.
pub struct Shape {
    constraints: Vec<SymbolicExpression<F>>,
    periodic: Vec<Vec<F>>,
    width: usize,
    chunks: Vec<TwoAdicMultiplicativeCoset<F>>,
    log_arities: Vec<usize>,
    final_len: usize,
    /// Proof-of-work bits before batching, each folding and the queries.
    grinding: [usize; 3],
    /// Domain separators of the three nested transcripts.
    seeds: [Vec<F>; 3],
    start: Vec<u32>,
}

#[derive(Default)]
struct Recorder(Vec<F>);
impl CanObserve<F> for Recorder {
    fn observe(&mut self, v: F) {
        self.0.push(v);
    }
}

impl Shape {
    pub fn new() -> Result<Self, BuildError> {
        const BAD: BuildError = BuildError::Program("the pool's parameters");
        let air = PoolAir::default();
        let width = BaseAir::<F>::width(&air);
        let layout = AirLayout::from_air::<F>(&air);
        let small = TwoAdicMultiplicativeCoset::new(F::ONE, LOG_ROWS).ok_or(BAD)?;
        let large = TwoAdicMultiplicativeCoset::new(F::ONE, LOG_DEGREE).ok_or(BAD)?;
        let log_chunks = p3_uni_stark::get_log_num_quotient_chunks_for_domain::<F, _>(
            &air, layout, small, 1,
        );
        let quotient = large
            .try_create_disjoint_domain(1 << (LOG_DEGREE + log_chunks))
            .ok_or(BAD)?;
        let chunks = quotient.split_domains(2 << log_chunks);
        let params = pool::fri_parameters(());
        let grinding = [
            params.batch_proof_of_work_bits,
            params.commit_proof_of_work_bits,
            params.query_proof_of_work_bits,
        ];
        let fri = FriShape::new(&params, &[LOG_TOP], LOG_TOP);
        let mut seeds = [(); 3].map(|()| Recorder::default());
        StarkShape::new::<F, _>(&air, 0, LOG_DEGREE, LOG_ROWS, chunks.len(), true, 0)
            .domain_separator::<F, E>()
            .seed(&mut seeds[0]);
        let ext = 5 + MASKS;
        PcsShape {
            claimed_evaluation_counts: vec![
                vec![vec![ext]],
                vec![vec![width + MASKS; 2]],
                vec![vec![ext]; chunks.len()],
            ],
            batch_pow_bits: grinding[0],
        }
        .domain_separator::<F, E>()
        .seed(&mut seeds[1]);
        fri.domain_separator::<F, E>().seed(&mut seeds[2]);
        let start = bhram_core::hash::tagged_hash("pool-proof-v1", &[]);
        Ok(Self {
            constraints: get_symbolic_constraints(&air, layout),
            periodic: air.periodic_columns().into_owned(),
            width,
            chunks,
            log_arities: fri.log_arities,
            final_len: fri.final_poly_len,
            grinding,
            seeds: seeds.map(|r| r.0),
            start: words_of(&start).to_vec(),
        })
    }
}

/// A pool proof taken apart. Merkle paths are still shared.
pub struct PoolProof {
    trace: Digest,
    quotient: Digest,
    random: Digest,
    random_z: Vec<E>,
    trace_z: Vec<E>,
    trace_next: Vec<E>,
    quotient_z: Vec<Vec<E>>,
    commits: Vec<Digest>,
    final_poly: Vec<E>,
    /// Witnesses: batching, queries, and one per folding.
    batch_pow: F,
    query_pow: F,
    fold_pow: Vec<F>,
    /// Random, trace, quotient: a leaf per query, salts in place.
    inputs: [Opened; 3],
    rounds: Vec<Round>,
}
struct Opened {
    leaves: Vec<Vec<F>>,
    pruned: Vec<Digest>,
}
struct Round {
    siblings: Vec<Vec<E>>,
    salts: Vec<Vec<F>>,
    pruned: Vec<Digest>,
}

pub fn words_of(bytes: &[u8; 32]) -> Digest {
    core::array::from_fn(|i| {
        bytes[4 * i..4 * i + 4]
            .iter()
            .rev()
            .fold(0, |acc, b| acc << 8 | u32::from(*b))
    })
}

impl PoolProof {
    /// `None` if any part has another size than the circuit's. The proof
    /// is expected to have passed the native check, which implies it fits.
    pub fn new(shape: &Shape, raw: &RawProof) -> Option<Self> {
        let root = |c: &p3_symmetric::MerkleCap<F, [u8; 32]>| match c.roots() {
            [one] => Some(words_of(one)),
            _ => None,
        };
        let (masks, fri) = &raw.opening_proof;
        let o = &raw.opened_values;
        let mask = |round: usize, matrix: usize, point: usize| {
            Some(masks.get(round)?.get(matrix)?.get(point)?.as_slice())
        };
        let join = |a: &[E], b: &[E]| [a, b].concat();
        let digests = |p: &[[u8; 32]]| p.iter().map(words_of).collect::<Vec<_>>();
        let mut inputs = Vec::new();
        for batch in &fri.input_openings {
            let (salts, pruned) = &batch.opening_proof;
            let leaves = batch
                .opened_values
                .iter()
                .zip(salts)
                .map(|(rows, salts)| {
                    rows.iter()
                        .zip(salts)
                        .flat_map(|(r, s)| r.iter().chain(s.iter()).copied())
                        .collect()
                })
                .collect();
            inputs.push(Opened { leaves, pruned: digests(&pruned.sibling_hashes) });
        }
        let rounds = fri
            .commit_phase_openings
            .iter()
            .map(|r| {
                let (salts, pruned) = &r.opening_proof;
                Round {
                    siblings: r.sibling_values.clone(),
                    salts: salts.iter().map(|m| m.iter().flat_map(|s| s.iter().copied()).collect()).collect(),
                    pruned: digests(&pruned.sibling_hashes),
                }
            })
            .collect();
        let out = Self {
            trace: root(&raw.commitments.trace)?,
            quotient: root(&raw.commitments.quotient_chunks)?,
            random: root(raw.commitments.random.as_ref()?)?,
            random_z: join(o.random.as_ref()?, mask(0, 0, 0)?),
            trace_z: join(&o.trace_local, mask(1, 0, 0)?),
            trace_next: join(o.trace_next.as_ref()?, mask(1, 0, 1)?),
            quotient_z: o
                .quotient_chunks
                .iter()
                .enumerate()
                .map(|(i, c)| Some(join(c, mask(2, i, 0)?)))
                .collect::<Option<_>>()?,
            commits: fri.commit_phase_commits.iter().map(root).collect::<Option<_>>()?,
            final_poly: fri.final_poly.clone(),
            batch_pow: fri.batch_pow_witness,
            query_pow: fri.query_pow_witness,
            fold_pow: fri.commit_pow_witnesses.clone(),
            inputs: inputs.try_into().ok()?,
            rounds,
        };
        out.fits(shape).then_some(out)
    }

    /// All zeros, for writing down the circuit without a proof.
    pub fn blank(shape: &Shape) -> Self {
        let leaf = |n: usize| Opened {
            leaves: vec![vec![F::ZERO; n]; QUERIES],
            pruned: vec![],
        };
        let ext = 5 + MASKS;
        Self {
            trace: [0; 8],
            quotient: [0; 8],
            random: [0; 8],
            random_z: vec![E::ZERO; ext],
            trace_z: vec![E::ZERO; shape.width + MASKS],
            trace_next: vec![E::ZERO; shape.width + MASKS],
            quotient_z: vec![vec![E::ZERO; ext]; shape.chunks.len()],
            commits: vec![[0; 8]; shape.log_arities.len()],
            final_poly: vec![E::ZERO; shape.final_len],
            batch_pow: F::ZERO,
            query_pow: F::ZERO,
            fold_pow: vec![F::ZERO; shape.log_arities.len()],
            inputs: [
                leaf(ext + SALT),
                leaf(shape.width + MASKS + SALT),
                leaf((ext + SALT) * shape.chunks.len()),
            ],
            rounds: shape
                .log_arities
                .iter()
                .map(|a| Round {
                    siblings: vec![vec![E::ZERO; (1 << a) - 1]; QUERIES],
                    salts: vec![vec![F::ZERO; SALT]; QUERIES],
                    pruned: vec![],
                })
                .collect(),
        }
    }

    fn sizes(&self) -> Vec<usize> {
        let mut s = vec![self.random_z.len(), self.trace_z.len(), self.trace_next.len()];
        let list = |s: &mut Vec<usize>, v: Vec<usize>| {
            s.push(v.len());
            s.extend(v);
        };
        list(&mut s, self.quotient_z.iter().map(Vec::len).collect());
        s.extend([self.commits.len(), self.final_poly.len(), self.rounds.len(), self.fold_pow.len()]);
        for i in &self.inputs {
            list(&mut s, i.leaves.iter().map(Vec::len).collect());
        }
        for r in &self.rounds {
            list(&mut s, r.siblings.iter().map(Vec::len).collect());
            list(&mut s, r.salts.iter().map(Vec::len).collect());
        }
        s
    }
    fn fits(&self, shape: &Shape) -> bool {
        self.sizes() == Self::blank(shape).sizes()
    }
}

/// The top levels of a tree are checked once, not once per query.
pub(crate) const LOG_TOPS: usize = 4;

pub(crate) struct Paths {
    /// From each leaf up to its top node.
    siblings: Vec<Vec<Digest>>,
    /// `[l][i]`: node i, l levels above the lowest shared level. Branches
    /// that no query enters are not in a proof.
    tops: Vec<Vec<Option<Digest>>>,
}

/// Merkle paths from the shared form: at each level, from the left, the
/// siblings that are not computed from other leaves. `rows[i]` are the
/// hashes of the shorter matrices' rows that belong to leaf i, by level.
pub(crate) fn full_paths(
    leaves: &[(usize, Digest)],
    rows: &[Vec<(usize, Digest)>],
    pruned: &[Digest],
    height: usize,
) -> Paths {
    let node = |l: &Digest, r: &Digest| {
        let block = core::array::from_fn(|w| if w < 8 { l[w] } else { r[w - 8] });
        crate::blake::compress(&crate::blake::IV8, &block, crate::blake::NODE_TAIL)
    };
    let mut nodes: BTreeMap<usize, Digest> = leaves.iter().copied().collect();
    let mut pruned = pruned.iter();
    let low = height - LOG_TOPS;
    let mut siblings = vec![Vec::with_capacity(low); leaves.len()];
    let mut tops = vec![];
    for level in 0..height {
        let mut parents = BTreeMap::new();
        let known: Vec<usize> = nodes.keys().copied().collect();
        for i in known {
            if parents.contains_key(&(i / 2)) {
                continue;
            }
            let mut side = |i: usize| *nodes.entry(i).or_insert_with(|| {
                pruned.next().copied().unwrap_or_default()
            });
            let (l, r) = (side(i & !1), side(i | 1));
            parents.insert(i / 2, node(&l, &r));
        }
        let mut done = std::collections::BTreeSet::new();
        for ((leaf, _), rows) in leaves.iter().zip(rows) {
            let at = leaf >> (level + 1);
            if let Some((_, row)) = rows.iter().find(|r| r.0 == level + 1) {
                if let (true, Some(n)) = (done.insert(at), parents.get_mut(&at)) {
                    *n = node(n, row);
                }
            }
        }
        if level < low {
            for ((leaf, _), path) in leaves.iter().zip(&mut siblings) {
                path.push(nodes.get(&(leaf >> level ^ 1)).copied().unwrap_or_default());
            }
        } else {
            tops.push((0..1 << (height - level)).map(|i| nodes.get(&i).copied()).collect());
        }
        nodes = parents;
    }
    Paths { siblings, tops }
}

/// Check that all leaves are where `bits` say, under one root.
///
/// Every node of the top levels is hashed once. A pair of children has a
/// flag, 1 if a query enters it. Only then must their hash be the parent
/// and the parent's own pair be flagged; and a query can only take a
/// flagged node.
///
/// `leaves[i]` are the rows of query i, `(level, words)`, level 0 first.
pub(crate) fn open(
    b: &mut Builder,
    leaves: &[Vec<(usize, Vec<Word>)>],
    bits: &[&[Word]],
    top_bits: &[&[Num]],
    paths: &Paths,
    root: &[Word; 8],
) {
    let (zero, x) = (b.fixed(F::ZERO), b.x());
    // Digests are four coefficients per number, so the fifth is free.
    let x4 = b.power_of_2(x, 2);
    let mut lowest = vec![];
    let mut parents: Vec<[Num; 4]> = vec![b.digest_numbers(root)];
    let mut parent_flags: Option<Vec<Num>> = None;
    for level in paths.tops.iter().rev() {
        let mut flags = vec![];
        let mut numbers = vec![];
        for (p, pair) in level.chunks(2).enumerate() {
            let known = pair.iter().all(Option::is_some);
            let flag = b.num(E::from_bool(known));
            let words: Vec<[Word; 8]> =
                pair.iter().map(|d| b.digest(&d.unwrap_or_default())).collect();
            let up = b.hash(&words.concat());
            let up = b.digest_numbers(&up);
            for (u, parent) in up.iter().zip(&parents[p]) {
                let d = b.sub(*u, *parent);
                let c = [F::ONE, F::ZERO, F::ZERO, F::ZERO, F::ZERO];
                b.gate_into([Some(flag), Some(d), None], c, zero);
            }
            if let Some(above) = &parent_flags {
                // flag (1 - flag of the pair the parent is in) = 0
                let c = [F::NEG_ONE, F::ONE, F::ZERO, F::ZERO, F::ZERO];
                b.gate_into([Some(flag), Some(above[p / 2]), None], c, zero);
            }
            flags.push(flag);
            numbers.extend(words.iter().map(|w| b.digest_numbers(w)));
        }
        lowest = numbers
            .iter()
            .enumerate()
            .map(|(i, n)| (*n, flags[i / 2]))
            .collect();
        parents = numbers;
        parent_flags = Some(flags);
    }
    let marked: Vec<[Num; 4]> = lowest
        .into_iter()
        .map(|(n, flag)| [b.mul_add(flag, x4, n[0]), n[1], n[2], n[3]])
        .collect();
    for (i, leaf) in leaves.iter().enumerate() {
        let mut row = marked.clone();
        for bit in top_bits[i] {
            row = row
                .chunks(2)
                .map(|c| core::array::from_fn(|k| b.select(*bit, c[0][k], c[1][k])))
                .collect();
        }
        let mut top = row[0];
        // A digest has no fifth coefficient: this fails without the flag.
        top[0] = b.sub(top[0], x4);
        let top = b.digest_of_numbers(&top);
        let rows: Vec<(usize, &[Word])> = leaf.iter().map(|(l, w)| (*l, w.as_slice())).collect();
        b.open_mixed_path(&rows, bits[i], &paths.siblings[i], &top);
    }
}

/// The transcript: a hash chain that is read from its end.
pub struct Transcript {
    pub(crate) input: Vec<Word>,
    /// Digest words not used yet, or `None` right after a challenge,
    /// when how many are left depends on the values.
    pub(crate) output: Option<Vec<Word>>,
}

impl Transcript {
    pub(crate) fn observe(&mut self, words: impl IntoIterator<Item = Word>) {
        self.output = Some(vec![]);
        self.input.extend(words);
    }
    fn flush(&mut self, b: &mut Builder) -> [Word; 8] {
        let d = b.hash(&self.input);
        self.input = d.to_vec();
        d
    }
    /// The low bits of the next four bytes, as the transcript reads
    /// them: `[j]` is bit j. Bytes come from the end of the digest.
    fn read<T: Copy>(bits: &[T; 32]) -> [T; 32] {
        core::array::from_fn(|j| bits[(24 - j / 8 * 8) + j % 8])
    }

    /// Five coefficients below the modulus, each from 31 bits. Values
    /// that are too large (one in 16) are skipped.
    fn challenge(&mut self, b: &mut Builder) -> Result<Num, BuildError> {
        Ok(self.challenges(b, 1)?[0])
    }

    /// One challenge or two in a row, whose coefficients come from one
    /// stream. Out of 16 values 5 are needed, or 10 out of 24: more than
    /// 11 or 14 too large ones happen less than once in 2^30.
    pub(crate) fn challenges(&mut self, b: &mut Builder, n: usize) -> Result<Vec<Num>, BuildError> {
        if n != 1 && n != 2 {
            return Err(BuildError::Program("one challenge or two"));
        }
        // What a grinding check left over, or a new digest.
        let left = match self.output.take() {
            Some(o) if o.is_empty() => self.flush(b).to_vec(),
            Some(o) => o,
            None => return Err(BuildError::Program("a challenge must follow a message")),
        };
        let first = *self
            .input
            .first_chunk::<8>()
            .ok_or(BuildError::Program("no digest"))?;
        let mut digests = vec![first];
        for i in 0..n {
            digests.push(b.hash(&digests[i].clone()));
        }
        let (one, zero, x) = (b.fixed(F::ONE), b.fixed(F::ZERO), b.x());
        let mut place = one; // X^(number taken so far)
        let mut sums = [zero; 2];
        let mut used = vec![]; // whether digest 1, 2 was reached
        let all = F::from_usize(1 << n); // X^5 = 2
        let mut first_open = one; // 1 until the first five are taken
        let stream = left.iter().rev().chain(digests[1..].iter().flat_map(|d| d.iter().rev()));
        for (i, w) in stream.enumerate() {
            let missing = b.scale(F::ONE, place, -all);
            let more = b.is_not_zero(missing);
            if i >= left.len() && (i - left.len()) % 8 == 0 {
                used.push(more);
            }
            let bits = Self::read(&b.split(*w).1);
            let low = (1..27).fold(bits[0], |acc, j| {
                b.linear(F::ONE, acc, F::from_u32(1 << j), bits[j], F::ZERO)
            });
            let value = (27..31).fold(low, |acc, j| {
                b.linear(F::ONE, acc, F::from_u32(1 << j), bits[j], F::ZERO)
            });
            // The modulus is 15 * 2^27 + 1.
            let top = b.mul(bits[27], bits[28]);
            let top = b.mul(top, bits[29]);
            let top = b.mul(top, bits[30]);
            let low = b.is_not_zero(low);
            let large = b.mul(top, low);
            // take = more (1 - large)
            let take = b.gate(
                [Some(more), Some(large), None],
                [F::NEG_ONE, F::ONE, F::ZERO, F::ZERO, F::ZERO],
            );
            let mut part = b.mul(take, value);
            if n == 2 {
                let own = b.mul(part, first_open);
                let rest = b.sub(part, own);
                sums[1] = b.mul_add(rest, place, sums[1]);
                part = own;
            }
            sums[0] = b.mul_add(part, place, sums[0]);
            let up = b.mul(place, x);
            place = b.select(take, place, up);
            if n == 2 {
                // Powers of X below X^5 = 2 are not 2.
                let missing = b.scale(F::ONE, place, -F::TWO);
                let missing = b.is_not_zero(missing);
                first_open = b.mul(first_open, missing);
            }
        }
        if b.value(place) != E::from(all) {
            return Err(BuildError::Unlucky);
        }
        let full = b.fixed(all);
        b.assert_equal(place, full);
        let mut last = digests[0];
        for (used, next) in used.iter().zip(&digests[1..]) {
            last = b.select_digest(*used, &last, next);
        }
        self.input = last.to_vec();
        self.output = None;
        if n == 2 {
            // The second five were taken at 2 X^i.
            sums[1] = b.scale(F::TWO.inverse(), sums[1], F::ZERO);
        }
        Ok(sums[..n].to_vec())
    }

    /// A grinding check: one byte is read and dropped, the witness goes
    /// in, and the next bits must be 0.
    pub(crate) fn grinding(&mut self, b: &mut Builder, witness: F, bits: usize) -> Result<(), BuildError> {
        if bits == 0 {
            return Ok(());
        }
        if self.output.as_ref().is_none_or(|o| !o.is_empty()) {
            return Err(BuildError::Program("grinding must follow a message"));
        }
        self.flush(b);
        let witness = b.hashed_word(witness);
        self.observe([witness]);
        let read = self.bits(b)?.1;
        let sum = read[1..bits].iter().fold(read[0], |acc, bit| b.add(acc, *bit));
        let zero = b.fixed(F::ZERO);
        b.assert_equal(sum, zero);
        Ok(())
    }

    /// The bits of the next index or grinding check.
    pub(crate) fn bits(&mut self, b: &mut Builder) -> Result<([Word; 32], [Num; 32]), BuildError> {
        let left = self
            .output
            .as_mut()
            .ok_or(BuildError::Program("bits must not follow a challenge"))?;
        let w = match left.pop() {
            Some(w) => w,
            None => {
                let mut d = self.flush(b).to_vec();
                let w = d.pop();
                self.output = Some(d);
                w.ok_or(BuildError::Program("empty digest"))?
            }
        };
        let (words, nums) = b.split(w);
        Ok((Self::read(&words), Self::read(&nums)))
    }
}

/// s wire + k
#[derive(Clone, Copy)]
pub(crate) struct Affine {
    pub(crate) wire: Option<Num>,
    pub(crate) s: F,
    pub(crate) k: F,
}
impl Affine {
    fn of(wire: Num) -> Self {
        Self { wire: Some(wire), s: F::ONE, k: F::ZERO }
    }
    fn fixed(k: F) -> Self {
        Self { wire: None, s: F::ZERO, k }
    }
}

/// Evaluates the AIR's constraints, each distinct step once.
pub(crate) struct Constraints<'a> {
    pub(crate) b: &'a mut Builder,
    row: [&'a [Num]; 2],
    fixed: &'a [Num],
    periodic: &'a [Num],
    public: &'a [Num],
    seen: HashMap<*const SymbolicExpression<F>, Affine>,
    rows: HashMap<([Option<Num>; 3], [F; 5]), Num>,
}
impl<'a> Constraints<'a> {
    pub(crate) fn new(
        b: &'a mut Builder,
        row: [&'a [Num]; 2],
        fixed: &'a [Num],
        periodic: &'a [Num],
        public: &'a [Num],
    ) -> Self {
        Self { b, row, fixed, periodic, public, seen: HashMap::new(), rows: HashMap::new() }
    }
    /// The value as a wire.
    pub(crate) fn num(&mut self, a: Affine) -> Num {
        match a.wire {
            None => self.b.fixed(a.k),
            Some(w) if a.s == F::ONE && a.k.is_zero() => w,
            Some(w) => self.b.scale(a.s, w, a.k),
        }
    }
    fn gate(&mut self, pins: [Option<Num>; 3], c: [F; 5]) -> Affine {
        if let Some(n) = self.rows.get(&(pins, c)) {
            return Affine::of(*n);
        }
        let n = self.b.gate(pins, c);
        self.rows.insert((pins, c), n);
        Affine::of(n)
    }
    fn add(&mut self, x: Affine, y: Affine) -> Affine {
        let k = x.k + y.k;
        match (x.wire, y.wire) {
            (None, _) => Affine { k, ..y },
            (_, None) => Affine { k, ..x },
            (a, c) if a == c => Affine { wire: a, s: x.s + y.s, k },
            (a, c) => self.gate([a, None, c], [F::ZERO, x.s, y.s, k, F::ZERO]),
        }
    }
    fn mul(&mut self, x: Affine, y: Affine) -> Affine {
        match (x.wire, y.wire) {
            (None, _) => Affine { wire: y.wire, s: y.s * x.k, k: y.k * x.k },
            (_, None) => Affine { wire: x.wire, s: x.s * y.k, k: x.k * y.k },
            (a, c) => {
                let c5 = [x.s * y.s, x.s * y.k, y.s * x.k, x.k * y.k, F::ZERO];
                self.gate([a, c, if c5[2].is_zero() { None } else { c }], c5)
            }
        }
    }
    pub(crate) fn eval(&mut self, e: &SymbolicExpression<F>) -> Result<Affine, BuildError> {
        let key: *const SymbolicExpression<F> = e;
        if let Some(a) = self.seen.get(&key) {
            return Ok(*a);
        }
        const BAD: BuildError = BuildError::Program("a constraint uses an unknown column");
        let out = match e {
            SymbolicExpr::Leaf(BaseLeaf::Constant(k)) => Affine::fixed(*k),
            SymbolicExpr::Leaf(BaseLeaf::Variable(v)) => {
                let list = match v.entry {
                    BaseEntry::Main { offset } => *self.row.get(offset).ok_or(BAD)?,
                    BaseEntry::Periodic => self.periodic,
                    BaseEntry::Public => self.public,
                    BaseEntry::Preprocessed { offset: 0 } => self.fixed,
                    BaseEntry::Preprocessed { .. } => return Err(BAD),
                };
                Affine::of(*list.get(v.index).ok_or(BAD)?)
            }
            SymbolicExpr::Leaf(_) => return Err(BAD),
            SymbolicExpr::Add { x, y, .. } => {
                let (x, y) = (self.eval(x)?, self.eval(y)?);
                self.add(x, y)
            }
            SymbolicExpr::Sub { x, y, .. } => {
                let (x, y) = (self.eval(x)?, self.eval(y)?);
                self.add(x, Affine { wire: y.wire, s: -y.s, k: -y.k })
            }
            SymbolicExpr::Neg { x, .. } => {
                let x = self.eval(x)?;
                Affine { wire: x.wire, s: -x.s, k: -x.k }
            }
            SymbolicExpr::Mul { x, y, .. } => {
                let (x, y) = (self.eval(x)?, self.eval(y)?);
                self.mul(x, y)
            }
        };
        self.seen.insert(key, out);
        Ok(out)
    }
}

/// The columns both sides compute, at the point z.
pub(crate) fn periodic_at(
    b: &mut Builder,
    columns: &[Vec<F>],
    log_rows: usize,
    z: Num,
    z_n: Num,
) -> Vec<Num> {
    let zh = b.scale(F::ONE, z_n, F::NEG_ONE);
    // Lagrange polynomials, by (log period, row).
    let mut points: HashMap<usize, Num> = HashMap::new();
    let mut basis: HashMap<(usize, usize), Num> = HashMap::new();
    let mut out = Vec::new();
    for column in columns {
        let log = column.len().ilog2() as usize;
        let y = *points
            .entry(log)
            .or_insert_with(|| b.power_of_2(z, log_rows - log));
        // Columns are mostly one value; the basis adds up to 1.
        let ones = column.iter().filter(|v| **v == F::ONE).count();
        let common = F::from_bool(2 * ones > column.len());
        let mut sum = b.fixed(common);
        let w = F::two_adic_generator(log);
        for (r, v) in column.iter().enumerate().filter(|(_, v)| **v != common) {
            let l = *basis.entry((log, r)).or_insert_with(|| {
                let at = w.exp_u64(r as u64);
                let d = b.scale(F::ONE, y, -at);
                let inv = b.inverse(d);
                let m = at * F::from_usize(column.len()).inverse();
                b.gate([Some(zh), Some(inv), None], [m, F::ZERO, F::ZERO, F::ZERO, F::ZERO])
            });
            sum = b.linear(F::ONE, sum, *v - common, l, F::ZERO);
        }
        out.push(sum);
    }
    out
}

/// g^e for the exponent whose bit `n - 1 - i` is `bits[i]`, times `start`.
pub(crate) fn power_reversed(b: &mut Builder, g: F, n: usize, bits: &[Num], start: F) -> Num {
    let mut acc = b.fixed(start);
    for (i, bit) in bits.iter().enumerate() {
        let step = g.exp_power_of_2(n - 1 - i) - F::ONE;
        acc = b.gate([Some(acc), Some(*bit), None], [step, F::ONE, F::ZERO, F::ZERO, F::ZERO]);
    }
    acc
}

pub(crate) fn power(b: &mut Builder, a: Num, e: usize) -> Num {
    let mut out = b.fixed(F::ONE);
    for i in (0..usize::BITS - e.leading_zeros()).rev() {
        out = b.mul(out, out);
        if e >> i & 1 == 1 {
            out = b.mul(out, a);
        }
    }
    out
}

pub(crate) fn horner(b: &mut Builder, values: &[Num], at: Num) -> Num {
    let zero = b.fixed(F::ZERO);
    values.iter().rev().fold(zero, |acc, v| b.mul_add(acc, at, *v))
}

pub(crate) fn leaf_digest(words: &[Word], b: &Builder) -> Digest {
    let mut h = blake3::Hasher::new();
    for w in words {
        h.update(&b.word_value(*w).to_le_bytes());
    }
    words_of(h.finalize().as_bytes())
}

pub(crate) struct Claims {
    pub(crate) words: Vec<Word>,
    pub(crate) nums: Vec<Num>,
}
pub(crate) fn claims(b: &mut Builder, values: &[E]) -> Claims {
    let mut out = Claims { words: vec![], nums: vec![] };
    for v in values {
        let w = b.hashed_words(*v);
        out.nums.push(b.number_of(&w));
        out.words.extend(w);
    }
    out
}

/// Check one proof for the public values in `statement` (as hashed).
pub fn verify(
    b: &mut Builder,
    shape: &Shape,
    statement: &[Word],
    proof: &PoolProof,
) -> Result<(), BuildError> {
    if statement.len() != public::LEN {
        return Err(BuildError::Program("public values"));
    }
    let seed = |b: &mut Builder, s: &[F]| -> Vec<Word> {
        s.iter().map(|v| b.fixed_word(v.to_unique_u32())).collect()
    };
    let mut t = Transcript { input: vec![], output: None };
    let start: Vec<Word> = shape.start.iter().map(|v| b.fixed_word(*v)).collect();
    t.observe(start);

    // Constraint batching, then the point.
    let words = seed(b, &shape.seeds[0]);
    t.observe(words);
    let trace_root = b.digest(&proof.trace);
    t.observe(trace_root);
    t.observe(statement.iter().copied());
    let alpha = t.challenge(b)?;
    let quotient_root = b.digest(&proof.quotient);
    let random_root = b.digest(&proof.random);
    t.observe(quotient_root);
    t.observe(random_root);
    let z = t.challenge(b)?;

    // Claimed values.
    let words = seed(b, &shape.seeds[1]);
    t.observe(words);
    let random_z = claims(b, &proof.random_z);
    let trace_z = claims(b, &proof.trace_z);
    let trace_next = claims(b, &proof.trace_next);
    let quotient_z: Vec<Claims> = proof.quotient_z.iter().map(|q| claims(b, q)).collect();
    for c in [&random_z, &trace_z, &trace_next].into_iter().chain(&quotient_z) {
        t.observe(c.words.iter().copied());
    }

    // Constraints at z.
    let z_n = b.power_of_2(z, LOG_ROWS);
    let zh = b.scale(F::ONE, z_n, F::NEG_ONE);
    b.inverse(zh);
    let periodic = periodic_at(b, &shape.periodic, LOG_ROWS, z, z_n);
    let public: Vec<Num> = statement.iter().map(|w| b.base_number_of(*w)).collect();
    let mut c = Constraints::new(b, [&trace_z.nums, &trace_next.nums], &[], &periodic, &public);
    let mut folded = c.b.fixed(F::ZERO);
    for e in &shape.constraints {
        let e = c.eval(e)?;
        folded = c.b.gate(
            [Some(folded), Some(alpha), e.wire],
            [F::ONE, F::ZERO, e.s, e.k, F::ZERO],
        );
    }

    // The quotient at z, from its chunks.
    let log_chunk = LOG_ROWS;
    let mut quotient = b.fixed(F::ZERO);
    let vanishing: Vec<Num> = shape
        .chunks
        .iter()
        .map(|d| b.scale(d.shift_inverse().exp_power_of_2(log_chunk), z_n, F::NEG_ONE))
        .collect();
    let x = b.x();
    for (i, (d, claim)) in shape.chunks.iter().zip(&quotient_z).enumerate() {
        let mut part = horner(b, &claim.nums[..5], x);
        for (j, other) in shape.chunks.iter().enumerate().filter(|(j, _)| *j != i) {
            let m = other.vanishing_poly_at_point(d.first_point()).inverse();
            part = b.gate([Some(part), Some(vanishing[j]), None], [m, F::ZERO, F::ZERO, F::ZERO, F::ZERO]);
        }
        quotient = b.add(quotient, part);
    }
    let one = [F::ONE, F::ZERO, F::ZERO, F::ZERO, F::ZERO];
    b.gate_into([Some(quotient), Some(zh), None], one, folded);

    // FRI.
    t.grinding(b, proof.batch_pow, shape.grinding[0])?;
    let mix = t.challenge(b)?;
    let words = seed(b, &shape.seeds[2]);
    t.observe(words);
    let mut round_roots = vec![];
    let mut betas = vec![];
    for (c, pow) in proof.commits.iter().zip(&proof.fold_pow) {
        let c = b.digest(c);
        t.observe(c);
        t.grinding(b, *pow, shape.grinding[1])?;
        round_roots.push(c);
        betas.push(t.challenge(b)?);
    }
    let final_poly = claims(b, &proof.final_poly);
    t.observe(final_poly.words.iter().copied());
    t.grinding(b, proof.query_pow, shape.grinding[2])?;
    let mut queries = Vec::new();
    for _ in 0..QUERIES {
        let (words, nums) = t.bits(b)?;
        queries.push((words, nums));
    }
    let index: Vec<usize> = queries
        .iter()
        .map(|(w, _)| {
            (0..LOG_TOP).fold(0, |acc, i| acc | (b.word_value(w[i]) as usize) << i)
        })
        .collect();

    // Opened rows: random, trace, quotient, all of the same height.
    let roots = [random_root, trace_root, quotient_root];
    let mut rows: Vec<Vec<Vec<Word>>> = vec![];
    for (opened, root) in proof.inputs.iter().zip(&roots) {
        let leaves: Vec<Vec<Word>> = opened
            .leaves
            .iter()
            .map(|l| l.iter().map(|v| b.hashed_word(*v)).collect())
            .collect();
        let known: Vec<_> = index
            .iter()
            .zip(&leaves)
            .map(|(i, l)| (*i, leaf_digest(l, b)))
            .collect();
        let paths = full_paths(&known, &[], &opened.pruned, LOG_TOP);
        let bits: Vec<_> = queries.iter().map(|q| &q.0[..LOG_TOP - LOG_TOPS]).collect();
        let top: Vec<_> = queries.iter().map(|q| &q.1[LOG_TOP - LOG_TOPS..LOG_TOP]).collect();
        let one: Vec<_> = leaves.iter().map(|l| vec![(0, l.clone())]).collect();
        open(b, &one, &bits, &top, &paths, root);
        rows.push(leaves);
    }

    // Everything claimed at z in one sum, everything at z g in another.
    let ext = 5 + MASKS;
    let width = shape.width + MASKS;
    let mix_trace = power(b, mix, ext);
    let mix_width = power(b, mix, width);
    let mix_next = b.mul(mix_trace, mix_width);
    let mix_quotient = b.mul(mix_next, mix_width);
    let at_random = horner(b, &random_z.nums, mix);
    let at_trace = horner(b, &trace_z.nums, mix);
    let at_next = horner(b, &trace_next.nums, mix);
    let all: Vec<Num> = quotient_z.iter().flat_map(|q| q.nums.iter().copied()).collect();
    let at_quotient = horner(b, &all, mix);
    let sum = b.mul_add(at_trace, mix_trace, at_random);
    let sum = b.mul_add(at_quotient, mix_quotient, sum);
    let z_next = b.scale(F::two_adic_generator(LOG_ROWS), z, F::ZERO);

    let mut folded = Vec::new();
    for (q, (_, bits)) in queries.iter().enumerate() {
        let g = F::two_adic_generator(LOG_TOP);
        let x = power_reversed(b, g, LOG_TOP, &bits[..LOG_TOP], F::GENERATOR);
        let trace = b.combine(&rows[1][q][..width], mix);
        let random = b.combine(&rows[0][q][..ext], mix);
        let values: Vec<Word> = rows[2][q]
            .chunks(ext + SALT)
            .flat_map(|c| c[..ext].iter().copied())
            .collect();
        let quotient = b.combine(&values, mix);
        let own = b.mul_add(trace, mix_trace, random);
        let own = b.mul_add(quotient, mix_quotient, own);
        let near = b.sub(z, x);
        let near = b.inverse(near);
        let far = b.sub(z_next, x);
        let far = b.inverse(far);
        let first = b.sub(sum, own);
        let first = b.mul(first, near);
        let second = b.sub(at_next, trace);
        let second = b.mul(second, far);
        folded.push(b.mul_add(second, mix_next, first));
    }

    let mut done = 0; // index bits used up by folding
    for (((round, root), beta), log_arity) in
        proof.rounds.iter().zip(&round_roots).zip(&betas).zip(&shape.log_arities)
    {
        let (arity, height) = (1usize << log_arity, LOG_TOP - done);
        let mut leaves = vec![];
        for (q, (_, bits)) in queries.iter().enumerate() {
            // The row: the value so far among its siblings.
            let place = index[q] >> done & (arity - 1);
            let mut values = round.siblings[q].clone();
            values.insert(place, b.value(folded[q]));
            let mut leaf = vec![];
            let mut row = vec![];
            for v in values {
                let w = b.hashed_words(v);
                row.push(b.number_of(&w));
                leaf.extend(w);
            }
            leaf.extend(round.salts[q].iter().map(|v| b.hashed_word(*v)));
            leaves.push(leaf);
            folded[q] = fold_row(b, row, folded[q], *beta, bits, done, *log_arity, height);
        }
        done += log_arity;
        let known: Vec<_> = index
            .iter()
            .zip(&leaves)
            .map(|(i, l)| (i >> done, leaf_digest(l, b)))
            .collect();
        let paths = full_paths(&known, &[], &round.pruned, LOG_TOP - done);
        let bits: Vec<_> = queries.iter().map(|q| &q.0[done..LOG_TOP - LOG_TOPS]).collect();
        let top: Vec<_> = queries.iter().map(|q| &q.1[LOG_TOP - LOG_TOPS..LOG_TOP]).collect();
        let one: Vec<_> = leaves.into_iter().map(|l| vec![(0, l)]).collect();
        open(b, &one, &bits, &top, &paths, root);
    }

    for ((_, bits), folded) in queries.iter().zip(&folded) {
        let g = F::two_adic_generator(LOG_TOP);
        let x = power_reversed(b, g, LOG_TOP, &bits[done..LOG_TOP], F::ONE);
        let end = horner(b, &final_poly.nums, x);
        b.assert_equal(end, *folded);
    }
    Ok(())
}

/// One folding of one query: `value` must be the entry of `row` that the
/// index names; the result is the row's polynomial at `beta`. `done` index
/// bits were used before, and the row's layer has `2^height` points.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fold_row(
    b: &mut Builder,
    mut row: Vec<Num>,
    value: Num,
    beta: Num,
    bits: &[Num],
    done: usize,
    log_arity: usize,
    height: usize,
) -> Num {
    let mut pick = row.clone();
    for bit in &bits[done..done + log_arity] {
        pick = pick.chunks(2).map(|c| b.select(*bit, c[0], c[1])).collect();
    }
    b.assert_equal(pick[0], value);

    // Halve log_arity times: f(y^2) = even + y odd.
    let start = power_reversed(
        b,
        F::two_adic_generator(height).inverse(),
        height - log_arity,
        &bits[done + log_arity..done + height],
        F::ONE,
    );
    let mut ratio = b.mul(beta, start);
    for step in (1..=log_arity).rev() {
        let w = F::two_adic_generator(step).inverse();
        let pairs = row.len() / 2;
        row = (0..pairs)
            .map(|j| {
                let (lo, hi) = (row[2 * j], row[2 * j + 1]);
                let half = F::ONE.halve();
                let even = b.linear(half, lo, half, hi, F::ZERO);
                let odd = b.linear(half, lo, -half, hi, F::ZERO);
                let reversed = reverse_bits(j, step - 1);
                let m = w.exp_u64(reversed as u64);
                b.gate(
                    [Some(odd), Some(ratio), Some(even)],
                    [m, F::ZERO, F::ONE, F::ZERO, F::ZERO],
                )
            })
            .collect();
        ratio = b.mul(ratio, ratio);
    }
    row[0]
}

pub(crate) fn reverse_bits(j: usize, bits: usize) -> usize {
    (0..bits).fold(0, |acc, i| acc | (j >> i & 1) << (bits - 1 - i))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wires::gen;
    use p3_field::BasedVectorSpace;
    #[test]
    fn the_extension_is_what_the_tables_assume() {
        assert_eq!(gen().exp_u64(5), E::TWO);
        assert_eq!(E::from_basis_coefficients_fn(|i| F::from_usize(i)), {
            let x = gen();
            x + x * x * F::TWO + x.exp_u64(3) * F::from_u32(3) + x.exp_u64(4) * F::from_u32(4)
        });
    }
}
