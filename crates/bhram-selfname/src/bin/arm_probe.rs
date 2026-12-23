//! Cost of one arming proof of a given shape: `arm_probe PAIRS DEPTH LOG_BLOWUP QUERIES`.
//! One shape per process, so the peak memory is that shape's own.
use bhram_selfname::circuit::Shape;
use bhram_selfname::proof;
use bhram_selfname::trace::Witness;
use std::time::Instant;

fn proc_line(file: &str, key: &str) -> u64 {
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        .unwrap_or(0)
}
/// Processor time of this process in milliseconds (100 ticks a second).
fn cpu_ms() -> u64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let rest = stat.rsplit(')').next().unwrap_or("");
    let f: Vec<u64> = rest
        .split_whitespace()
        .map(|x| x.parse().unwrap_or(0))
        .collect();
    (f.get(11).unwrap_or(&0) + f.get(12).unwrap_or(&0)) * 10
}

fn main() {
    let arg = |i: usize, or: usize| {
        std::env::args()
            .nth(i)
            .and_then(|a| a.parse().ok())
            .unwrap_or(or)
    };
    let shape = Shape {
        pairs: arg(1, Shape::V1.pairs),
        depth: arg(2, Shape::V1.depth),
        slot_bits: 1,
        log_blowup: arg(3, Shape::V1.log_blowup),
        queries: arg(4, Shape::V1.queries),
    };
    let h = |a: &str, i: usize| blake3::derive_key(a, &i.to_le_bytes());
    let w = Witness {
        s: h("probe s", 0),
        x0: (0..shape.pairs).map(|i| h("probe x", i)).collect(),
        slot: 1,
        epoch: 7,
        path: (0..shape.depth).map(|i| h("probe path", i)).collect(),
        position: 5,
    };
    let (t, c) = (Instant::now(), cpu_ms());
    let made = proof::prove(shape, &w, [9; 32], &[1; 32]);
    let (wall, cpu) = (t.elapsed(), cpu_ms() - c);
    let (st, p) = match made {
        Ok(x) => x,
        Err(e) => {
            println!("failed: {e}");
            std::process::exit(1)
        }
    };
    let t = Instant::now();
    let c = cpu_ms();
    for _ in 0..10 {
        if proof::verify(shape, &st, &p).is_err() {
            println!("refused");
            std::process::exit(1);
        }
    }
    println!(
        "rate 1/{} queries {} pairs {} depth {} slots {}/{} rows {}: prove+check {} ms cpu, {:.1} s wall; verify {} ms cpu, {:.0} ms wall; proof {} bytes; peak {} MB; bits {:?}, by the bound of 2020 {:.1?}",
        1 << shape.log_blowup, shape.queries, shape.pairs, shape.depth, shape.used_slots(), shape.slots(), shape.rows(),
        cpu, wall.as_secs_f64(), (cpu_ms() - c) / 10, t.elapsed().as_secs_f64() * 100.0,
        p.0.len(), proc_line("/proc/self/status", "VmHWM:") / 1024, proof::security(shape), proof::security_2020(shape)
    );
}
