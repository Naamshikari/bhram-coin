//! `measure N log_blowup queries`: put N real pool proofs through the
//! circuit and report time, memory and size.
#[path = "../tests/common/mod.rs"]
mod common;
use bhram_fold::inner::{self, PoolProof, Shape};
use bhram_fold::system::{security, Prover, Settings, Verifier};
use bhram_fold::tables;
use bhram_fold::wires::{Builder, F};
use p3_field::PrimeField32;
use std::time::Instant;

fn status(key: &str) -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let l = s.lines().find(|l| l.starts_with(key)).unwrap();
    l.split_whitespace().nth(1).unwrap().parse::<f64>().unwrap() / 1024.0
}
fn cpu() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let f: Vec<&str> = s.rsplit(')').next().unwrap().split_whitespace().collect();
    (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / 100.0
}
struct Clock(Instant, f64);
impl Clock {
    fn new() -> Self {
        Self(Instant::now(), cpu())
    }
    fn say(&mut self, what: &str) {
        println!(
            "{what}: {:.2} s wall, {:.2} s cpu, now {:.0} MB, peak {:.0} MB",
            self.0.elapsed().as_secs_f64(),
            cpu() - self.1,
            status("VmRSS"),
            status("VmHWM")
        );
        *self = Self::new();
    }
}

fn main() {
    let arg = |i: usize, d: usize| std::env::args().nth(i).map_or(d, |a| a.parse().unwrap());
    let (n, log_blowup, queries) = (arg(1, 1), arg(2, 2), arg(3, 84));
    let settings = Settings {
        log_blowup,
        queries,
        query_grinding: 20,
        commit_grinding: 0,
        batch_grinding: 0,
        log_arity: 3,
        log_final: 5,
    };
    let mut c = Clock::new();
    let samples: Vec<_> = (0..n).map(|i| common::payment(i as u64)).collect();
    println!("raw proofs: {} bytes in all", samples.iter().map(|s| s.1 .0.len()).sum::<usize>());
    c.say("making the pool proofs");
    let shape = Shape::new().unwrap();
    let mut b = Builder::default();
    for (s, p) in &samples {
        let raw: inner::RawProof = postcard::from_bytes(&p.0).unwrap();
        let proof = PoolProof::new(&shape, &raw).unwrap();
        let words: Vec<_> =
            s.to_field().unwrap().iter().map(|v: &F| b.word(v.to_unique_u32())).collect();
        inner::verify(&mut b, &shape, &words, &proof).unwrap();
        let out = b.hash(&words);
        if b.program.public.is_empty() {
            for w in out {
                b.publish(w);
            }
        }
    }
    let (program, values) = b.finish().unwrap();
    c.say("running the circuit");
    for (air, used) in tables::FoldAir::verifier_side(&tables::log_heights(&program))
        .iter()
        .zip(tables::used_rows(&program))
    {
        println!("  {:8} {:8} rows, 2^{}", air.name(), used, used.next_power_of_two().ilog2());
    }
    let logs = tables::log_heights(&program);
    println!("proven security (unique, Johnson): {:?}", security(&settings, &logs));
    let public = core::array::from_fn(|i| match program.public[i] {
        bhram_fold::wires::Pin::Make(w) | bhram_fold::wires::Pin::Read(w) => values.words[w as usize],
        bhram_fold::wires::Pin::None => 0,
    });
    let prover = Prover::new(settings, [7; 32], program).unwrap();
    c.say("fixed columns");
    let proof = prover.prove(&values).unwrap();
    c.say("PROVING");
    println!("compressed proof: {} bytes", proof.len());
    let key = prover.key().unwrap();
    drop(prover);
    let v = Verifier::new(settings, &[7; 32], &key).unwrap();
    c.say("verifier setup");
    v.verify(&public, &proof).unwrap();
    c.say("VERIFYING");
}
