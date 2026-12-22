//! The compressed proof's own check, written as a circuit: what a tree of
//! compressed proofs is made of.
//!
//! This follows `p3_batch_stark::verify_batch` for the six tables of
//! `tables`, step by step: transcript, constraints and bus sums at the
//! random point, FRI over tables of several heights. Settings and heights
//! are fixed when the circuit is written down; the digest of the fixed
//! columns is a wire, because a node of the tree must speak about a key
//! it cannot contain.
//!
//! As in `inner`, a hashed word above the modulus is taken for its
//! residue.
//!
//! State: the check is complete and tested against real proofs. The tree
//! itself (node circuit, its public values, keys of both kinds of child)
//! is not built.

use crate::hashing::{Hashing, IndexBits, Rows};
use crate::inner::{fold_row, horner, periodic_at, power, power_reversed, words_of, Affine, Constraints};
use crate::system::{Config, OuterProof, Settings, SystemError};
use crate::tables::FoldAir;
use crate::wires::{BuildError, Builder, Num, Word, E, F};
use p3_air::symbolic::{AirLayout, SymbolicExpression};
use p3_air::{Air, BaseAir};
use p3_batch_stark::symbolic::get_log_num_quotient_chunks_for_domain;
use p3_batch_stark::{BatchShape, ProverData};
use p3_challenger::CanObserve;
use p3_commit::PolynomialSpace;
use p3_field::coset::TwoAdicMultiplicativeCoset;
use p3_field::{Field, PrimeCharacteristicRing, TwoAdicField};
use p3_fri::{FriShape, PcsShape};
use p3_lookup::logup::LogUpGadget;
use p3_lookup::{InteractionSymbolicBuilder, Kind, Lookup};
use std::collections::BTreeMap;

const BAD: BuildError = BuildError::Program("the compressed proof's parameters");
const TABLES: usize = 6;

/// One table as its verifier sees it.
struct Table {
    log_rows: usize,
    width: usize,
    fixed: usize,
    public: usize,
    /// Whether the main columns are opened at the next row too.
    next: bool,
    constraints: Vec<SymbolicExpression<F>>,
    lookups: Vec<Lookup<F>>,
    /// Bus number of each lookup, from 1.
    buses: Vec<usize>,
    periodic: Vec<Vec<F>>,
    chunks: Vec<TwoAdicMultiplicativeCoset<F>>,
}
impl Table {
    /// Extension columns of the bus sums.
    fn sums(&self) -> usize {
        if self.lookups.is_empty() { 0 } else { self.lookups.len() + 1 }
    }
}

/// What does not depend on any proof.
pub struct Shape {
    settings: Settings,
    domain: [u8; 32],
    tables: Vec<Table>,
    /// Longest message on any bus.
    message: usize,
    log_top: usize,
    log_arities: Vec<usize>,
    final_len: usize,
    /// Domain separators of the three nested transcripts.
    seeds: [Vec<F>; 3],
}

#[derive(Default)]
struct Recorder(Vec<F>);
impl CanObserve<F> for Recorder {
    fn observe(&mut self, v: F) {
        self.0.push(v);
    }
}

impl Shape {
    pub fn new(settings: Settings, domain: [u8; 32], log_rows: [usize; TABLES]) -> Result<Self, BuildError> {
        let airs = FoldAir::verifier_side(&log_rows);
        let config = settings.config(&domain);
        let lookups = ProverData::<Config>::from_airs_and_degrees(&config, &airs, &log_rows)
            .map_err(|_| BAD)?
            .common
            .lookups;
        let mut names: Vec<String> = vec![];
        let mut message = 1;
        let mut tables = vec![];
        for ((air, log), lookups) in airs.iter().zip(log_rows).zip(&lookups) {
            let lookups: Vec<Lookup<F>> = lookups.iter().cloned().collect();
            let mut buses = vec![];
            for l in &lookups {
                let Kind::Global(name) = &l.kind else { return Err(BAD) };
                if l.flags.is_some() {
                    return Err(BAD);
                }
                let known = names.iter().position(|n| n == name).unwrap_or_else(|| {
                    names.push(name.clone());
                    names.len() - 1
                });
                buses.push(known + 1);
                message = l.elements.iter().map(Vec::len).fold(message, usize::max);
            }
            let layout = AirLayout::from_air::<F>(air);
            let domain = TwoAdicMultiplicativeCoset::new(F::ONE, log).ok_or(BAD)?;
            let log_chunks = get_log_num_quotient_chunks_for_domain::<F, E, _, _>(
                air,
                layout,
                domain,
                &lookups,
                0,
                &LogUpGadget::new(),
            );
            let chunks = domain
                .try_create_disjoint_domain(1 << (log + log_chunks))
                .ok_or(BAD)?
                .split_domains(1 << log_chunks);
            let mut symbolic = InteractionSymbolicBuilder::<F, E>::new(layout);
            air.eval(&mut symbolic);
            tables.push(Table {
                log_rows: log,
                width: BaseAir::<F>::width(air),
                fixed: BaseAir::<F>::preprocessed_width(air),
                public: air.num_public_values(),
                next: !air.main_next_row_columns().is_empty(),
                constraints: symbolic.base_constraints(),
                lookups,
                buses,
                periodic: air.periodic_columns().into_owned(),
                chunks,
            });
        }

        let mut heights: Vec<usize> = log_rows.iter().map(|l| l + settings.log_blowup).collect();
        heights.sort_unstable_by(|a, b| b.cmp(a));
        heights.dedup();
        let log_top = heights[0];
        let params = settings.fri(());
        let fri = FriShape::new(&params, &heights, log_top);
        let mut seeds = [(); 3].map(|()| Recorder::default());
        BatchShape {
            trace_widths: tables.iter().map(|t| t.width).collect(),
            public_value_counts: tables.iter().map(|t| t.public).collect(),
            preprocessed_widths: tables.iter().map(|t| t.fixed).collect(),
            has_preprocessed_commitment: true,
            num_lookup_instances: tables.iter().filter(|t| !t.lookups.is_empty()).count(),
            lookup_pow_bits: 0,
            has_randomization_commitment: false,
            ood_pow_bits: 0,
        }
        .domain_separator::<F, E>()
        .seed(&mut seeds[0]);
        PcsShape {
            claimed_evaluation_counts: vec![
                tables.iter().map(|t| vec![t.width; 1 + usize::from(t.next)]).collect(),
                tables.iter().flat_map(|t| vec![vec![5]; t.chunks.len()]).collect(),
                tables.iter().map(|t| vec![t.fixed]).collect(),
                tables.iter().filter(|t| t.sums() > 0).map(|t| vec![5 * t.sums(); 2]).collect(),
            ],
            batch_pow_bits: settings.batch_grinding,
        }
        .domain_separator::<F, E>()
        .seed(&mut seeds[1]);
        fri.domain_separator::<F, E>().seed(&mut seeds[2]);
        Ok(Self {
            settings,
            domain,
            tables,
            message,
            log_top,
            log_arities: fri.log_arities,
            final_len: fri.final_poly_len,
            seeds: seeds.map(|r| r.0),
        })
    }

    /// The matrices of the four trees in proof order: (log rows, width).
    fn matrices(&self) -> [Vec<(usize, usize)>; 4] {
        let t = &self.tables;
        [
            t.iter().map(|t| (t.log_rows, t.width)).collect(),
            t.iter().flat_map(|t| vec![(t.log_rows, 5); t.chunks.len()]).collect(),
            t.iter().map(|t| (t.log_rows, t.fixed)).collect(),
            t.iter().filter(|t| t.sums() > 0).map(|t| (t.log_rows, 5 * t.sums())).collect(),
        ]
    }
}

/// Claimed values of one table at the random point.
struct Opened {
    row: Vec<E>,
    next: Vec<E>,
    quotient: Vec<Vec<E>>,
    fixed: Vec<E>,
    sums: [Vec<E>; 2],
}

/// A compressed proof taken apart. Merkle paths are still shared.
pub struct ChildProof<R> {
    /// Main columns, quotient, bus sums. The fixed columns are the key's.
    roots: [R; 3],
    /// Bus sum of each table.
    totals: Vec<E>,
    tables: Vec<Opened>,
    commits: Vec<R>,
    final_poly: Vec<E>,
    batch_pow: F,
    query_pow: F,
    fold_pow: Vec<F>,
    /// `[tree][query][matrix]`: rows.
    inputs: Vec<Vec<Vec<Vec<F>>>>,
    input_paths: Vec<Vec<R>>,
    /// `[round][query]`: siblings.
    folds: Vec<Vec<Vec<E>>>,
    fold_paths: Vec<Vec<R>>,
}

impl<R: Clone> ChildProof<R> {
    /// All zeros, for writing down the circuit without a proof.
    pub fn blank(shape: &Shape, zero: R) -> Self {
        let q = shape.settings.queries;
        let zeros = |n: usize| vec![E::ZERO; n];
        Self {
            roots: [zero.clone(), zero.clone(), zero.clone()],
            totals: zeros(shape.tables.iter().filter(|t| t.sums() > 0).count()),
            tables: shape
                .tables
                .iter()
                .map(|t| Opened {
                    row: zeros(t.width),
                    next: zeros(if t.next { t.width } else { 0 }),
                    quotient: vec![zeros(5); t.chunks.len()],
                    fixed: zeros(t.fixed),
                    sums: [zeros(5 * t.sums()), zeros(5 * t.sums())],
                })
                .collect(),
            commits: vec![zero; shape.log_arities.len()],
            final_poly: zeros(shape.final_len),
            batch_pow: F::ZERO,
            query_pow: F::ZERO,
            fold_pow: vec![F::ZERO; shape.log_arities.len()],
            inputs: shape
                .matrices()
                .iter()
                .map(|m| vec![m.iter().map(|(_, w)| vec![F::ZERO; *w]).collect(); q])
                .collect(),
            input_paths: vec![vec![]; 4],
            folds: shape.log_arities.iter().map(|a| vec![zeros((1 << a) - 1); q]).collect(),
            fold_paths: vec![vec![]; shape.log_arities.len()],
        }
    }

    fn sizes(&self) -> Vec<usize> {
        let mut s = vec![self.totals.len(), self.tables.len()];
        for t in &self.tables {
            s.extend([t.row.len(), t.next.len(), t.fixed.len(), t.sums[0].len(), t.sums[1].len()]);
            s.push(t.quotient.len());
            s.extend(t.quotient.iter().map(Vec::len));
        }
        s.extend([self.commits.len(), self.final_poly.len(), self.fold_pow.len()]);
        s.extend([self.inputs.len(), self.input_paths.len()]);
        for tree in &self.inputs {
            s.push(tree.len());
            for rows in tree {
                s.push(rows.len());
                s.extend(rows.iter().map(Vec::len));
            }
        }
        s.extend([self.folds.len(), self.fold_paths.len()]);
        for round in &self.folds {
            s.push(round.len());
            s.extend(round.iter().map(Vec::len));
        }
        s
    }
}

impl ChildProof<[u32; 8]> {
    /// From the bytes of a proof whose commitments are BLAKE3. It is
    /// expected to have passed the native check; anything of another size
    /// than the circuit's is refused.
    pub fn parse(shape: &Shape, bytes: &[u8]) -> Result<Self, SystemError> {
        let raw: OuterProof = postcard::from_bytes(bytes).map_err(|_| SystemError::Refused)?;
        Self::new(shape, &raw).ok_or(SystemError::Refused)
    }
    fn new(shape: &Shape, raw: &OuterProof) -> Option<Self> {
        let root = |c: &p3_symmetric::MerkleCap<F, [u8; 32]>| match c.roots() {
            [one] => Some(words_of(one)),
            _ => None,
        };
        let digests = |p: &[[u8; 32]]| p.iter().map(words_of).collect::<Vec<_>>();
        if raw.degree_bits.iter().ne(shape.tables.iter().map(|t| &t.log_rows)) {
            return None;
        }
        let fri = &raw.opening_proof;
        let tables = raw
            .opened_values
            .instances
            .iter()
            .map(|i| {
                let o = &i.base_opened_values;
                Some(Opened {
                    row: o.trace_local.clone(),
                    next: o.trace_next.clone().unwrap_or_default(),
                    quotient: o.quotient_chunks.clone(),
                    fixed: o.preprocessed_local()?.to_vec(),
                    sums: [i.permutation_local.clone(), i.permutation_next.clone()],
                })
            })
            .collect::<Option<_>>()?;
        let out = Self {
            roots: [
                root(&raw.commitments.main)?,
                root(&raw.commitments.quotient_chunks)?,
                root(raw.commitments.permutation.as_ref()?)?,
            ],
            totals: raw.lookup_terminals.iter().flatten().map(|t| t.0).collect(),
            tables,
            commits: fri.commit_phase_commits.iter().map(root).collect::<Option<_>>()?,
            final_poly: fri.final_poly.clone(),
            batch_pow: fri.batch_pow_witness,
            query_pow: fri.query_pow_witness,
            fold_pow: fri.commit_pow_witnesses.clone(),
            inputs: fri.input_openings.iter().map(|o| o.opened_values.clone()).collect(),
            input_paths: fri
                .input_openings
                .iter()
                .map(|o| digests(&o.opening_proof.sibling_hashes))
                .collect(),
            folds: fri.commit_phase_openings.iter().map(|o| o.sibling_values.clone()).collect(),
            fold_paths: fri
                .commit_phase_openings
                .iter()
                .map(|o| digests(&o.opening_proof.sibling_hashes))
                .collect(),
        };
        (out.sizes() == Self::blank(shape, [0; 8]).sizes()).then_some(out)
    }
}

/// The public values of a compressed proof, as hashed by its transcript,
/// for the eight words it speaks about.
pub fn public_items<H: Hashing>(b: &mut Builder, words: &[Word; 8]) -> Vec<H::Item> {
    let x = b.x();
    let mut out = vec![];
    let digest = b.digest_numbers(words);
    for (pair, whole) in words.chunks(2).zip(digest) {
        let mut halves = vec![];
        for w in pair {
            let v = b.word_value(*w);
            for half in [v & 0xffff, v >> 16] {
                let item = H::item(b, F::from_u32(half));
                halves.push(H::base(b, item));
                out.push(item);
            }
        }
        // Equal to a number whose coefficients are 16-bit halves.
        let sum = horner(b, &halves, x);
        b.assert_equal(sum, whole);
    }
    out
}

struct Claims<I> {
    items: Vec<I>,
    nums: Vec<Num>,
}
fn claims<H: Hashing>(b: &mut Builder, values: &[E]) -> Claims<H::Item> {
    use p3_field::BasedVectorSpace;
    let mut out = Claims { items: vec![], nums: vec![] };
    for v in values {
        let c: &[F] = v.as_basis_coefficients_slice();
        let items: [H::Item; 5] = core::array::from_fn(|i| H::item(b, c[i]));
        out.nums.push(H::number(b, &items));
        out.items.extend(items);
    }
    out
}

/// Where one matrix enters the sum of its height: the powers of the
/// batching challenge at `z` and at the next row.
struct Entry {
    at_z: Num,
    at_next: Option<Num>,
}

/// Check one compressed proof. `fixed` is the digest of its fixed columns
/// and `public` its public values, from [`public_items`].
pub fn verify<H: Hashing>(
    b: &mut Builder,
    shape: &Shape,
    fixed: &H::Digest,
    public: &[H::Item],
    proof: &ChildProof<H::Raw>,
) -> Result<(), BuildError> {
    let tables = &shape.tables;
    if public.len() != tables.iter().map(|t| t.public).sum::<usize>() {
        return Err(BuildError::Program("public values"));
    }
    let seed = |b: &mut Builder, t: &mut H::Transcript, s: &[F]| {
        let items: Vec<H::Item> = s.iter().map(|v| H::fixed_item(b, *v)).collect();
        H::observe(b, t, &items);
    };
    let one = [F::ONE, F::ZERO, F::ZERO, F::ZERO, F::ZERO];
    let zero = b.fixed(F::ZERO);
    let x = b.x();

    // Heights, columns and public values, then the bus challenges.
    let mut t = H::start(b, &shape.domain);
    seed(b, &mut t, &shape.seeds[0]);
    for table in tables {
        let mut bits = [F::ZERO; 5];
        bits[0] = F::from_usize(table.log_rows);
        seed(b, &mut t, &bits);
    }
    let roots: Vec<H::Digest> = proof.roots.iter().map(|r| H::digest(b, r)).collect();
    H::observe_digest(b, &mut t, &roots[0]);
    H::observe(b, &mut t, public);
    H::observe_digest(b, &mut t, fixed);
    let bus = H::challenges(b, &mut t, 2)?;
    let (bus_alpha, bus_beta) = (bus[0], bus[1]);
    H::observe_digest(b, &mut t, &roots[2]);
    let totals = claims::<H>(b, &proof.totals);
    H::observe(b, &mut t, &totals.items);
    let alpha = H::challenges(b, &mut t, 1)?[0];
    H::observe_digest(b, &mut t, &roots[1]);
    let z = H::challenges(b, &mut t, 1)?[0];

    // Claimed values, in the order of the trees.
    let row: Vec<_> = proof.tables.iter().map(|o| claims::<H>(b, &o.row)).collect();
    let next: Vec<_> = proof.tables.iter().map(|o| claims::<H>(b, &o.next)).collect();
    let quotient: Vec<Vec<_>> = proof
        .tables
        .iter()
        .map(|o| o.quotient.iter().map(|q| claims::<H>(b, q)).collect())
        .collect();
    let set: Vec<_> = proof.tables.iter().map(|o| claims::<H>(b, &o.fixed)).collect();
    let sums: Vec<[_; 2]> =
        proof.tables.iter().map(|o| [0, 1].map(|i| claims::<H>(b, &o.sums[i]))).collect();
    // `[tree][matrix]`: the claims at z and at the next row.
    let mut opened: Vec<Vec<(&Claims<H::Item>, Option<&Claims<H::Item>>)>> = vec![vec![]; 4];
    for (i, table) in tables.iter().enumerate() {
        opened[0].push((&row[i], table.next.then_some(&next[i])));
        opened[1].extend(quotient[i].iter().map(|q| (q, None)));
        opened[2].push((&set[i], None));
        if table.sums() > 0 {
            opened[3].push((&sums[i][0], Some(&sums[i][1])));
        }
    }
    seed(b, &mut t, &shape.seeds[1]);
    for (at_z, at_next) in opened.iter().flatten() {
        H::observe(b, &mut t, &at_z.items);
        if let Some(n) = at_next {
            H::observe(b, &mut t, &n.items);
        }
    }

    // Constraints of each table at z.
    let gamma = power(b, bus_beta, shape.message);
    let public_nums: Vec<Num> = public.iter().map(|i| H::base(b, *i)).collect();
    let mut public_left = public_nums.as_slice();
    let mut all = zero;
    let mut totals_left = totals.nums.iter();
    for (i, table) in tables.iter().enumerate() {
        let (own_public, rest) = public_left.split_at(table.public);
        public_left = rest;
        let z_n = b.power_of_2(z, table.log_rows);
        let zh = b.scale(F::ONE, z_n, F::NEG_ONE);
        b.inverse(zh);
        let periodic = periodic_at(b, &table.periodic, table.log_rows, z, z_n);
        let none = vec![zero; table.width];
        let next_row = if table.next { &next[i].nums } else { &none };
        let mut c = Constraints::new(b, [&row[i].nums, next_row], &set[i].nums, &periodic, own_public);
        let mut folded = zero;
        let mut push = |c: &mut Constraints<'_>, v: Affine| {
            folded = c.b.gate([Some(folded), Some(alpha), v.wire], [F::ONE, F::ZERO, v.s, v.k, F::ZERO]);
        };
        for e in &table.constraints {
            let v = c.eval(e)?;
            push(&mut c, v);
        }
        if table.sums() > 0 {
            let column = |b: &mut Builder, side: usize, j: usize| {
                horner(b, &sums[i][side].nums[5 * j..5 * j + 5], x)
            };
            // Each fraction column times its denominators is its numerator.
            let mut row_sum = zero;
            for (j, (lookup, bus)) in table.lookups.iter().zip(&table.buses).enumerate() {
                let base = c.b.linear(F::ONE, bus_alpha, F::from_usize(*bus), gamma, F::ZERO);
                let (mut numerator, mut denominator) = (zero, c.b.fixed(F::ONE));
                for (fields, count) in lookup.elements.iter().zip(&lookup.multiplicities) {
                    let mut message = zero;
                    for f in fields {
                        let f = c.eval(f)?;
                        message = c.b.gate(
                            [Some(message), Some(bus_beta), f.wire],
                            [F::ONE, F::ZERO, f.s, f.k, F::ZERO],
                        );
                    }
                    let term = c.b.sub(base, message);
                    let count = c.eval(count)?;
                    let count = c.num(count);
                    let up = c.b.mul(numerator, term);
                    numerator = c.b.mul_add(count, denominator, up);
                    denominator = c.b.mul(denominator, term);
                }
                let fraction = column(c.b, 0, j + 1);
                row_sum = c.b.add(row_sum, fraction);
                let v = c.b.gate(
                    [Some(denominator), Some(fraction), Some(numerator)],
                    [F::ONE, F::ZERO, F::NEG_ONE, F::ZERO, F::ZERO],
                );
                push(&mut c, Affine { wire: Some(v), s: F::ONE, k: F::ZERO });
            }
            // The running sum: 0 at first, and the total at last.
            let total = *totals_left.next().ok_or(BAD)?;
            let g_inv = F::two_adic_generator(table.log_rows).inverse();
            let (acc, acc_next) = (column(c.b, 0, 0), column(c.b, 1, 0));
            let from_first = c.b.scale(F::ONE, z, F::NEG_ONE);
            let to_last = c.b.scale(F::ONE, z, -g_inv);
            let first = c.b.inverse(from_first);
            let first = c.b.mul(first, zh);
            let last = c.b.inverse(to_last);
            let last = c.b.mul(last, zh);
            let after = c.b.add(acc, row_sum);
            let step = c.b.sub(acc_next, after);
            let end = c.b.sub(total, after);
            for (selector, v) in [(first, acc), (to_last, step), (last, end)] {
                let v = c.b.mul(selector, v);
                push(&mut c, Affine { wire: Some(v), s: F::ONE, k: F::ZERO });
            }
            all = c.b.add(all, total);
        }

        // Equal to the quotient times the vanishing polynomial.
        let vanishing: Vec<Num> = table
            .chunks
            .iter()
            .map(|d| b.scale(d.shift_inverse().exp_power_of_2(table.log_rows), z_n, F::NEG_ONE))
            .collect();
        let mut value = zero;
        for (k, (d, claim)) in table.chunks.iter().zip(&quotient[i]).enumerate() {
            let mut part = horner(b, &claim.nums, x);
            for (j, other) in table.chunks.iter().enumerate().filter(|(j, _)| *j != k) {
                let m = other.vanishing_poly_at_point(d.first_point()).inverse();
                part = b.gate([Some(part), Some(vanishing[j]), None], [m, F::ZERO, F::ZERO, F::ZERO, F::ZERO]);
            }
            value = b.add(value, part);
        }
        b.gate_into([Some(value), Some(zh), None], one, folded);
    }
    // What the buses gave and took is the same.
    b.assert_equal(all, zero);

    // FRI: challenges and queries.
    H::grinding(b, &mut t, proof.batch_pow, shape.settings.batch_grinding)?;
    let mix = H::challenges(b, &mut t, 1)?[0];
    seed(b, &mut t, &shape.seeds[2]);
    let (mut round_roots, mut betas) = (vec![], vec![]);
    for (c, pow) in proof.commits.iter().zip(&proof.fold_pow) {
        let c = H::digest(b, c);
        H::observe_digest(b, &mut t, &c);
        H::grinding(b, &mut t, *pow, shape.settings.commit_grinding)?;
        betas.push(H::challenges(b, &mut t, 1)?[0]);
        round_roots.push(c);
    }
    let final_poly = claims::<H>(b, &proof.final_poly);
    H::observe(b, &mut t, &final_poly.items);
    H::grinding(b, &mut t, proof.query_pow, shape.settings.query_grinding)?;
    let queries: Vec<IndexBits> =
        (0..shape.settings.queries).map(|_| H::index(b, &mut t)).collect::<Result<_, _>>()?;

    // Opened rows, tree by tree. A tree's leaf has the tallest tables,
    // and shorter ones join further up.
    let log_top = shape.log_top;
    let blowup = shape.settings.log_blowup;
    let matrices = shape.matrices();
    let mut values: Vec<Vec<Vec<Vec<H::Item>>>> = vec![];
    let tree_roots = [&roots[0], &roots[1], fixed, &roots[2]];
    for (tree, root) in tree_roots.into_iter().enumerate() {
        let items: Vec<Vec<Vec<H::Item>>> = proof.inputs[tree]
            .iter()
            .map(|rows| rows.iter().map(|r| r.iter().map(|v| H::item(b, *v)).collect()).collect())
            .collect();
        let rows: Vec<Rows<H::Item>> = items
            .iter()
            .map(|of_query| {
                let mut by_level: BTreeMap<usize, Vec<H::Item>> = BTreeMap::new();
                for ((log, _), r) in matrices[tree].iter().zip(of_query) {
                    by_level.entry(log_top - blowup - log).or_default().extend(r);
                }
                by_level.into_iter().collect()
            })
            .collect();
        H::open(b, &rows, &queries, 0, log_top, &proof.input_paths[tree], root)?;
        values.push(items);
    }

    // For each height, everything claimed at z in one sum and everything
    // claimed at the next row in another; powers run on through a height.
    let mut offsets: BTreeMap<usize, usize> = BTreeMap::new();
    let mut claimed: BTreeMap<usize, (Num, Num)> = BTreeMap::new();
    let mut entries: Vec<Vec<Entry>> = vec![];
    for (tree, list) in opened.iter().enumerate() {
        let mut of_tree = vec![];
        for ((log, _), (at_z, at_next)) in matrices[tree].iter().zip(list) {
            let offset = offsets.entry(*log).or_insert(0);
            let sum = claimed.entry(*log).or_insert((zero, zero));
            let mut enter = |b: &mut Builder, c: &Claims<H::Item>, sum: &mut Num| {
                let p = power(b, mix, *offset);
                *offset += c.nums.len();
                let v = horner(b, &c.nums, mix);
                *sum = b.mul_add(v, p, *sum);
                p
            };
            let at_z = enter(b, at_z, &mut sum.0);
            let at_next = at_next.map(|n| enter(b, n, &mut sum.1));
            of_tree.push(Entry { at_z, at_next });
        }
        entries.push(of_tree);
    }
    // `[query][log rows]`: the combined quotient at the query's point.
    let mut reduced: Vec<BTreeMap<usize, Num>> = vec![];
    for (q, query) in queries.iter().enumerate() {
        let mut own: BTreeMap<usize, (Num, Num)> = claimed.keys().map(|l| (*l, (zero, zero))).collect();
        for (tree, list) in entries.iter().enumerate() {
            for (m, e) in list.iter().enumerate() {
                let v = H::combine(b, &values[tree][q][m], mix);
                let sum = own.get_mut(&matrices[tree][m].0).ok_or(BAD)?;
                sum.0 = b.mul_add(v, e.at_z, sum.0);
                if let Some(p) = e.at_next {
                    sum.1 = b.mul_add(v, p, sum.1);
                }
            }
        }
        let mut out = BTreeMap::new();
        for (log, (own_z, own_next)) in own {
            let (all_z, all_next) = claimed[&log];
            let height = log + blowup;
            let g = F::two_adic_generator(height);
            let bits = &query.nums[log_top - height..log_top];
            let point = power_reversed(b, g, height, bits, F::GENERATOR);
            let near = b.sub(z, point);
            let near = b.inverse(near);
            let far = b.linear(F::two_adic_generator(log), z, F::NEG_ONE, point, F::ZERO);
            let far = b.inverse(far);
            let d = b.sub(all_z, own_z);
            let d = b.mul(d, near);
            let e = b.sub(all_next, own_next);
            out.insert(log, b.mul_add(e, far, d));
        }
        reduced.push(out);
    }

    // Folding: shorter tables join where their height is reached.
    let start = log_top - blowup;
    let mut folded: Vec<Num> =
        reduced.iter_mut().map(|r| r.remove(&start).ok_or(BAD)).collect::<Result<_, _>>()?;
    let mut done = 0;
    for (r, log_arity) in shape.log_arities.iter().enumerate() {
        let height = log_top - done;
        let mut rows = vec![];
        let below = height - log_arity;
        let weight = b.power_of_2(betas[r], *log_arity);
        for (q, query) in queries.iter().enumerate() {
            let place = query.value(b, log_top) >> done & ((1 << log_arity) - 1);
            let mut values = proof.folds[r][q].clone();
            values.insert(place, b.value(folded[q]));
            let row = claims::<H>(b, &values);
            rows.push(vec![(0, row.items)]);
            folded[q] =
                fold_row(b, row.nums, folded[q], betas[r], &query.nums, done, *log_arity, height);
            if let Some(joins) = below.checked_sub(blowup).and_then(|l| reduced[q].remove(&l)) {
                folded[q] = b.mul_add(weight, joins, folded[q]);
            }
        }
        done += log_arity;
        H::open(b, &rows, &queries, done, below, &proof.fold_paths[r], &round_roots[r])?;
    }
    if reduced.iter().any(|r| !r.is_empty()) {
        return Err(BAD);
    }
    for (query, folded) in queries.iter().zip(&folded) {
        let g = F::two_adic_generator(log_top);
        let point = power_reversed(b, g, log_top, &query.nums[done..log_top], F::ONE);
        let end = horner(b, &final_poly.nums, point);
        b.assert_equal(end, *folded);
    }
    Ok(())
}
