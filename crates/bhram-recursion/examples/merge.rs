//! Measures leaves and merges: `cargo run --release -p bhram-recursion --example merge [layers] [threads]`.
use bhram_recursion::fast::{is_hardware, threads};
use bhram_recursion::merge::{check, Params, Prover, Record};
use bhram_recursion::payment::example;
use std::time::Instant;

fn main() {
    let layers: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(2);
    if let Some(n) = std::env::args().nth(2) {
        std::env::set_var("BHRAM_PROVER_THREADS", n);
    }
    std::env::set_var("BHRAM_PROVER_CLOCK", "1");
    let p = Params::standard();
    println!("threads {}, hardware multiply {}; bits by unique decoding: leaf {:.2}, merge {:.2}", threads(), is_hardware(), p.leaf.shape.bits(), p.merge.shape.bits());
    let t = Instant::now();
    let pr = match Prover::new(p) {
        Ok(p) => p,
        Err(e) => return println!("no prover: {e:?}"),
    };
    println!("circuits built in {:.2} s: {:?}", t.elapsed().as_secs_f64(), pr.sizes);
    println!("table digest {}", pr.table.digest().iter().map(|b| format!("{b:02x}")).collect::<String>());
    for i in 0..pr.table.circuits() {
        println!("  circuit {i}: {} entries", pr.table.circuit(i).len());
    }
    let mut row: Vec<Record> = (0..1u64 << layers)
        .map(|i| {
            let (s, w) = example(i);
            let t = Instant::now();
            let r = pr.leaf(&s, &w, &[i, 1, 2, 3]).unwrap();
            let made = t.elapsed();
            let t = Instant::now();
            println!("leaf {i}: {:.3} s, {} bytes, check {:?} in {:.3} s", made.as_secs_f64(), 8 * r.proof.len(), check(&pr.params, &pr.table, &r), t.elapsed().as_secs_f64());
            r
        })
        .collect();
    for l in 1..=layers {
        row = row
            .chunks(2)
            .enumerate()
            .map(|(i, k)| {
                let t = Instant::now();
                let r = pr.merge([&k[0], &k[1]], &[i as u64, l as u64, 7, 7]).unwrap();
                let made = t.elapsed();
                let t = Instant::now();
                println!("layer {l} merge {i}: {:.3} s, {} bytes, check {:?} in {:.3} s", made.as_secs_f64(), 8 * (r.proof.len() + r.acc.len() + 6), check(&pr.params, &pr.table, &r), t.elapsed().as_secs_f64());
                r
            })
            .collect();
    }
    let mut bad = row[0].clone();
    bad.d[0].0 ^= 1;
    println!("another digest: {:?}", check(&pr.params, &pr.table, &bad));
    let mut bad = row[0].clone();
    bad.acc[5] ^= 1;
    println!("another accumulator: {:?}", check(&pr.params, &pr.table, &bad));
}
