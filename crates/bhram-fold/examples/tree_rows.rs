//! How large a node of the fold tree is: the circuit that checks `k`
//! compressed proofs of its own size, written down and counted. Counts
//! are exact; memory and time are scaled from the measured record of one
//! payment by committed cells times the blowup.
//!
//! `tree_rows children log_blowup log_arity log_final [log_rows of six tables]`
//!
//! The number of queries is the smallest for 100 bits by the bound of
//! 2020. Starts from given heights, or a record's, and repeats until the
//! node's own heights come out.
use bhram_fold::hashing::{Blake3, Hashing};
use bhram_fold::recursive::{self, ChildProof, Shape};
use bhram_fold::system::{security_2020, Settings};
use bhram_fold::tables::{log_heights, used_rows, FoldAir};
use bhram_fold::wires::Builder;
use p3_air::BaseAir;
use p3_lookup::Lookups;

type F = bhram_fold::wires::F;
type E = bhram_fold::wires::E;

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
    let args: Vec<usize> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect();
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
        let blank = ChildProof::blank(&shape, Blake3::blank());
        let mut b = Builder::default();
        for _ in 0..children {
            let fixed = b.digest(&[0; 8]);
            let public = b.digest(&[0; 8]);
            let items = recursive::public_items::<Blake3>(&mut b, &public);
            recursive::verify::<Blake3>(&mut b, &shape, &fixed, &items, &blank).unwrap();
        }
        let (program, _) = b.finish().unwrap();
        let next = log_heights(&program);
        let lde = cells(&next) * 2f64.powi(log_blowup as i32) / unit;
        println!(
            "{children} of {logs:?} at rate 1/{}, {} queries, arity {}, final 2^{log_final}: {} compressions, rows {:?} in {next:?}; about {:.1} GB, {:.0} s cpu; {:.1} bits (batch {:.1} fold {:.1} query {:.1})",
            1 << log_blowup, settings.queries, 1 << log_arity, program.slots.len(), used_rows(&program),
            1.2 * lde, 8.3 * lde, bits[3], bits[0], bits[1], bits[2]
        );
        if next == logs {
            println!("fixed point");
            return;
        }
        logs = next;
    }
}
