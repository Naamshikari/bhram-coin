//! How long the largest block takes to cut and seal, and how long 32
//! columns take to give one back:
//! `cargo run --release -p bhram-pieces --example measure`
use bhram_pieces::{column_roots, cut, restore, Seal, Sealer};
use std::time::{Duration, Instant};

const BLOCK: usize = 4 * 1024 * 1024;
const ROUNDS: usize = 15;

/// The middle and the worst of some runs.
fn time(name: &str, mut f: impl FnMut()) {
    let mut t: Vec<Duration> = (0..ROUNDS)
        .map(|_| {
            let s = Instant::now();
            f();
            s.elapsed()
        })
        .collect();
    t.sort();
    println!("{name}: {:?}, worst {:?}", t[ROUNDS / 2], t[ROUNDS - 1]);
}
fn seal(strips: &[Vec<u8>]) -> Seal {
    let mut s = Sealer::default();
    s.push(strips).unwrap();
    s.seal()
}
fn main() {
    let mut n = 1u64;
    let block: Vec<u8> = (0..BLOCK)
        .map(|_| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (n >> 56) as u8
        })
        .collect();
    let columns = cut(&block);
    println!("a block of 4 MiB, one thread");
    time("cut into 96 columns", || drop(cut(&block)));
    time("seal them", || drop(column_roots(&columns)));
    time("cut and seal", || {
        seal(&cut(&block));
    });
    time("cut and seal 2,000 bytes", || {
        seal(&cut(&block[..2_000]));
    });
    let whole = Seal::of(&columns).unwrap();
    let last: Vec<(u8, &[u8])> = (64..96).map(|c| (c as u8, columns[c].as_slice())).collect();
    time("give it back from the last 32", || {
        restore(&whole, &last).unwrap();
    });
}
