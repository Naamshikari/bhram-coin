//! How large a node of the fold tree is: the circuit that checks `k`
//! compressed proofs of its own size, written down and counted. Counts
//! are exact; memory and time are scaled from the measured record of one
//! payment by committed cells times the blowup.
//!
//! `tree_rows blake3|poseidon2 children log_blowup log_arity log_final [log_rows of six tables]`
//!
//! `poseidon2` counts what the first table would hold with that hash, one
//! row for a permutation of 16 elements instead of 32 for a compression.
//! That table has about as many columns (298, and its bus), so the width
//! stays; the other tables are left as BLAKE3 needs them, which is more
//! than an algebraic hash would. No such table exists in the circuit.
//!
//! The number of queries is the smallest for 100 bits by the bound of
//! 2020. Starts from given heights, or a record's, and repeats until the
//! node's own heights come out.
use bhram_fold::hashing::{Blake3, Hashing, IndexBits, Rows};
use bhram_fold::recursive::{self, ChildProof, Shape};
use bhram_fold::system::{security_2020, Settings};
use bhram_fold::tables::{log_heights, used_rows, FoldAir};
use bhram_fold::wires::{BuildError, Builder, Num, Program, Word};
use p3_air::BaseAir;
use p3_lookup::Lookups;
use std::cell::Cell;

type F = bhram_fold::wires::F;
type E = bhram_fold::wires::E;

thread_local!(static PERMUTATIONS: Cell<usize> = const { Cell::new(0) });
fn permute(n: usize) {
    PERMUTATIONS.set(PERMUTATIONS.get() + n);
}
/// Writes down the BLAKE3 circuit and counts the permutations a sponge
/// of rate 8 and digests of 8 elements would take in its place.
enum Algebraic {}
type Text = <Blake3 as Hashing>::Transcript;
impl Hashing for Algebraic {
    type Raw = <Blake3 as Hashing>::Raw;
    type Digest = [Word; 8];
    type Item = Word;
    /// With the elements observed since the last challenge.
    type Transcript = (Text, usize);

    fn blank() -> Self::Raw {
        Blake3::blank()
    }
    fn digest(b: &mut Builder, d: &Self::Raw) -> [Word; 8] {
        Blake3::digest(b, d)
    }
    fn item(b: &mut Builder, v: F) -> Word {
        Blake3::item(b, v)
    }
    fn fixed_item(b: &mut Builder, v: F) -> Word {
        Blake3::fixed_item(b, v)
    }
    fn base(b: &mut Builder, i: Word) -> Num {
        Blake3::base(b, i)
    }
    fn number(b: &mut Builder, i: &[Word; 5]) -> Num {
        Blake3::number(b, i)
    }
    fn combine(b: &mut Builder, items: &[Word], alpha: Num) -> Num {
        Blake3::combine(b, items, alpha)
    }
    fn start(b: &mut Builder, domain: &[u8; 32]) -> (Text, usize) {
        (Blake3::start(b, domain), 8)
    }
    fn observe(b: &mut Builder, t: &mut (Text, usize), items: &[Word]) {
        t.1 += items.len();
        Blake3::observe(b, &mut t.0, items);
    }
    fn observe_digest(b: &mut Builder, t: &mut (Text, usize), d: &[Word; 8]) {
        t.1 += 8;
        Blake3::observe_digest(b, &mut t.0, d);
    }
    fn challenges(b: &mut Builder, t: &mut (Text, usize), n: usize) -> Result<Vec<Num>, BuildError> {
        // Up to 10 elements: a second permutation for two challenges.
        permute(t.1.div_ceil(8).max(1) + n - 1);
        t.1 = 0;
        Blake3::challenges(b, &mut t.0, n)
    }
    fn grinding(b: &mut Builder, t: &mut (Text, usize), witness: F, bits: usize) -> Result<(), BuildError> {
        permute((t.1 + 1).div_ceil(8));
        t.1 = 0;
        Blake3::grinding(b, &mut t.0, witness, bits)
    }
    fn index(b: &mut Builder, t: &mut (Text, usize)) -> Result<IndexBits, BuildError> {
        permute(1);
        Blake3::index(b, &mut t.0)
    }
    fn open(
        b: &mut Builder,
        rows: &[Rows<Word>],
        queries: &[IndexBits],
        from: usize,
        height: usize,
        pruned: &[Self::Raw],
        root: &[Word; 8],
    ) -> Result<(), BuildError> {
        // The circuit shares the top four levels between all queries.
        permute(15 + queries.len() * (height - 4));
        for query in rows {
            let leaves: usize = query.iter().map(|r| r.1.len().div_ceil(8)).sum();
            permute(leaves + query.len() - 1);
        }
        Blake3::open(b, rows, queries, from, height, pruned, root)
    }
}

/// The node's program with `children` children.
fn node<H: Hashing>(children: usize, shape: &Shape) -> Program
{
    let blank = ChildProof::blank(shape, H::blank());
    let mut b = Builder::default();
    for _ in 0..children {
        let fixed = H::digest(&mut b, &H::blank());
        let public = b.digest(&[0; 8]);
        let items = recursive::public_items::<H>(&mut b, &public);
        recursive::verify::<H>(&mut b, shape, &fixed, &items, &blank).unwrap();
    }
    b.finish().unwrap().0
}

fn cells(logs: &[usize; 6]) -> f64 {
    FoldAir::verifier_side(logs)
        .iter()
        .zip(logs)
        .map(|(a, l)| {
            let sums = 5 * (Lookups::<F>::from_air::<E, FoldAir>(a).len() + 1);
            let w = BaseAir::<F>::width(a) + BaseAir::<F>::preprocessed_width(a) + sums + 10;
            w as f64 * 2f64.powi(*l as i32)
        })
        .sum()
}

fn main() {
    let algebraic = match std::env::args().nth(1).as_deref() {
        Some("blake3") => false,
        Some("poseidon2") => true,
        _ => panic!("which hash"),
    };
    let args: Vec<usize> = std::env::args().skip(2).map(|a| a.parse().unwrap()).collect();
    let [children, log_blowup, log_arity, log_final] = args[..4] else { panic!("arguments") };
    // A record of one payment, measured 22 Dec 2026: rate 1/4, 1.2 GB,
    // 8.3 s of processor time on the Ryzen 5 4600H.
    let record = [17, 16, 12, 14, 13, 7];
    let unit = cells(&record) * 4.0;
    let mut logs: [usize; 6] = args[4..].try_into().unwrap_or(record);
    for _ in 0..8 {
        let mut settings = Settings {
            log_blowup,
            queries: 1,
            query_grinding: 24,
            commit_grinding: 16,
            batch_grinding: 24,
            log_arity,
            log_final,
        };
        while security_2020(&settings, &logs)[3] < 100.0 && settings.queries < 300 {
            settings.queries += 1;
        }
        let bits = security_2020(&settings, &logs);
        if settings.queries == 300 {
            println!("rate 1/{}: 100 bits cannot be reached at {logs:?} ({:.1})", 1 << log_blowup, bits[3]);
            return;
        }
        let shape = Shape::new(settings, [0; 32], logs).unwrap();
        PERMUTATIONS.set(0);
        let program = if algebraic { node::<Algebraic>(children, &shape) } else { node::<Blake3>(children, &shape) };
        let (mut next, mut used) = (log_heights(&program), used_rows(&program));
        let hashes = if algebraic { PERMUTATIONS.get() } else { program.slots.len() };
        if algebraic {
            used[0] = hashes;
            next[0] = hashes.next_power_of_two().ilog2() as usize;
        }
        let lde = cells(&next) * 2f64.powi(log_blowup as i32) / unit;
        println!(
            "{children} of {logs:?} at rate 1/{}, {} queries, arity {}, final 2^{log_final}: {hashes} hashes, rows {:?} in {next:?}; about {:.1} GB, {:.0} s cpu; {:.1} bits (batch {:.1} fold {:.1} query {:.1})",
            1 << log_blowup, settings.queries, 1 << log_arity, used,
            1.2 * lde, 8.3 * lde, bits[3], bits[0], bits[1], bits[2]
        );
        if next == logs {
            println!("fixed point");
            return;
        }
        logs = next;
    }
}
