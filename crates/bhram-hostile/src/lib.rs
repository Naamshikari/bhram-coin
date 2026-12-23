//! What the tests and the fuzz targets share.
//!
//! Every crate that reads bytes from outside has `tests/hostile/mod.rs`
//! with a `readers()` list: a name, valid examples, and a function that
//! reads any bytes and asserts what must hold for them. The list is used
//! twice: `tests/hostile_bytes.rs` runs [`storm`] over it on stable Rust,
//! and `fuzz/fuzz_targets/*.rs` runs the very same functions under
//! coverage guidance.
//!
//! `BHRAM_FUZZ=100000` sets the inputs per reader (default 400),
//! `BHRAM_FUZZ_SEED=7` starts somewhere else, `BHRAM_FUZZ_ONLY=vote`
//! picks readers by name.

mod mangle;
mod meter;
mod rng;

pub use mangle::{junk, mangle};
pub use meter::{peak, Meter};
pub use rng::Rng;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type Read = Box<dyn Fn(&[u8]) -> bool>;

pub struct Reader {
    pub name: &'static str,
    /// Valid examples; each must be accepted.
    pub seeds: Vec<Vec<u8>>,
    /// Reads any bytes, asserts every promise, says whether it took them.
    pub read: Read,
    /// Memory allowed: `base + times * input`.
    pub base: usize,
    pub times: usize,
    pub time: Duration,
    /// No cut of a valid message is valid (true for all of BHRAM's own
    /// encodings, not for text).
    pub whole: bool,
}

impl Reader {
    pub fn new(name: &'static str, seeds: Vec<Vec<u8>>, read: impl Fn(&[u8]) -> bool + 'static) -> Self {
        Self {
            name,
            seeds,
            read: Box::new(read),
            base: 256 * 1024,
            times: 64,
            time: Duration::from_secs(2),
            whole: true,
        }
    }
    /// Text, JSON and other forms where a part can be valid too.
    pub fn loose(mut self) -> Self {
        self.whole = false;
        self
    }
    /// More room, for readers that verify or run what they read.
    pub fn room(mut self, base: usize, times: usize) -> Self {
        (self.base, self.times) = (base, times);
        self
    }
    pub fn within(mut self, time: Duration) -> Self {
        self.time = time;
        self
    }
}

/// A closure for [`Reader::new`]: the type decodes, and what decodes is
/// written back as exactly the same bytes.
/// Needs `Decode` and `Encode` in scope.
#[macro_export]
macro_rules! canonical {
    ($t:ty) => {
        |b: &[u8]| match <$t>::from_bytes(b) {
            Ok(v) => {
                assert_eq!(v.to_bytes(), b, "a second encoding");
                true
            }
            Err(_) => false,
        }
    };
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}
/// Inputs per reader: `BHRAM_FUZZ`, or what the caller finds right.
pub fn rounds(default: usize) -> usize {
    env("BHRAM_FUZZ").map_or(default, |n| n as usize)
}
pub fn first_seed() -> u64 {
    env("BHRAM_FUZZ_SEED").unwrap_or(0xB4_4A)
}

/// Why these bytes are a fault, or whether they were accepted.
fn trial(r: &Reader, b: &[u8]) -> Result<bool, String> {
    let start = Instant::now();
    let (out, used) = peak(|| catch_unwind(AssertUnwindSafe(|| (r.read)(b))));
    let mut time = start.elapsed();
    let ok = out.map_err(|why| {
        let text = why
            .downcast_ref::<String>()
            .map(String::as_str)
            .or(why.downcast_ref::<&str>().copied());
        format!("panic: {}", text.unwrap_or("?"))
    })?;
    let most = r.base + r.times * b.len();
    if let Some(used) = used.filter(|n| *n > most) {
        return Err(format!("{used} bytes of memory, {most} allowed"));
    }
    // A busy machine is slow once, a bad reader every time.
    for _ in 0..3 {
        if time <= r.time {
            break;
        }
        let start = Instant::now();
        let _ = catch_unwind(AssertUnwindSafe(|| (r.read)(b)));
        time = time.min(start.elapsed());
    }
    if time > r.time {
        return Err(format!("{time:?}, {:?} allowed", r.time));
    }
    Ok(ok)
}

/// Fewer bytes with the same kind of fault, by leaving parts out.
fn shrink(r: &Reader, mut b: Vec<u8>, slow: bool) -> Vec<u8> {
    let mut part = b.len() / 2;
    let mut left = if slow { 30 } else { 3_000 };
    while part > 0 && left > 0 {
        let mut at = 0;
        while at < b.len() && left > 0 {
            left -= 1;
            let mut less = b.clone();
            less.drain(at..(at + part).min(b.len()));
            if trial(r, &less).is_err() {
                b = less;
            } else {
                at += part;
            }
        }
        part /= 2;
    }
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn fault(r: &Reader, b: Vec<u8>, why: &str) -> ! {
    let small = shrink(r, b, why.contains("allowed"));
    let dir = std::env::temp_dir().join("bhram-hostile");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(format!("{}-{}.bin", r.name.replace([' ', '/'], "-"), small.len()));
    let _ = std::fs::write(&file, &small);
    let shown = hex(small.get(..600).unwrap_or(&small));
    panic!(
        "{}: {why}\n{} bytes, also in {}\n{shown}",
        r.name,
        small.len(),
        file.display()
    );
}

/// The valid examples are taken, whole and only whole; then `rounds`
/// damaged or invented inputs per reader. Panics on the first fault, with
/// a shortened input.
pub fn storm(readers: &[Reader], rounds: usize) {
    let only = std::env::var("BHRAM_FUZZ_ONLY").unwrap_or_default();
    let all: Vec<&[u8]> = readers
        .iter()
        .flat_map(|r| r.seeds.iter().map(Vec::as_slice))
        .collect();
    for r in readers.iter().filter(|r| r.name.contains(&only)) {
        let mut g = Rng::new(first_seed());
        for (i, s) in r.seeds.iter().enumerate() {
            match trial(r, s) {
                Ok(true) => {}
                Ok(false) => panic!("{}: valid example {i} was refused", r.name),
                Err(why) => fault(r, s.clone(), &why),
            }
            if r.whole {
                for _ in 0..rounds.min(200) {
                    let cut = &s[..g.below(s.len())];
                    match trial(r, cut) {
                        Ok(false) => {}
                        Ok(true) => fault(r, cut.to_vec(), "part of a message was accepted"),
                        Err(why) => fault(r, cut.to_vec(), &why),
                    }
                }
                let longer = [s.as_slice(), &[0]].concat();
                assert_ne!(trial(r, &longer), Ok(true), "{}: a byte too many", r.name);
            }
        }
        let mut taken = 0usize;
        for _ in 0..rounds {
            let b = if r.seeds.is_empty() || g.one_in(8) {
                junk(&mut g)
            } else {
                let good = g.pick(&r.seeds).clone();
                let other = *g.pick(&all);
                mangle(&mut g, &good, other)
            };
            match trial(r, &b) {
                Ok(yes) => taken += usize::from(yes),
                Err(why) => fault(r, b, &why),
            }
        }
        println!("{:<28} {rounds} inputs, {taken} still valid", r.name);
    }
}

/// For a fuzz target: the first byte picks the reader.
pub fn one(readers: &[Reader], data: &[u8]) {
    if let Some((which, b)) = data.split_first() {
        if let Some(r) = readers.get(usize::from(*which) % readers.len().max(1)) {
            (r.read)(b);
        }
    }
}

/// The valid examples as a start corpus for [`one`].
pub fn write_corpus(readers: &[Reader], dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    for (n, r) in readers.iter().enumerate() {
        for (i, s) in r.seeds.iter().enumerate() {
            let file = dir.join(format!("{}-{i}", r.name.replace([' ', '/'], "-")));
            let which = u8::try_from(n).expect("at most 256 readers");
            std::fs::write(&file, [&[which], s.as_slice()].concat())?;
            out.push(file);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static METER: Meter = Meter;

    #[test]
    fn a_good_reader_passes_and_bad_ones_are_caught() {
        let good = |b: &[u8]| b.len() == 3 && b[0] == 2;
        storm(&[Reader::new("good", vec![vec![2, 7, 7]], good)], 2_000);
        let caught = |r: Reader| {
            catch_unwind(AssertUnwindSafe(|| storm(&[r], 2_000)))
                .expect_err("a fault")
                .downcast::<String>()
                .unwrap()
        };
        let panics = |b: &[u8]| {
            assert!(!b.contains(&0xff), "found it");
            true
        };
        let why = caught(Reader::new("panics", vec![vec![1; 90]], panics).loose());
        assert!(why.contains("found it") && why.contains("\n1 bytes"), "{why}");
        let eats = |b: &[u8]| {
            let n = b.first_chunk::<4>().map_or(0, |n| u32::from_le_bytes(*n));
            !std::hint::black_box(Vec::<u8>::with_capacity(n.min(1 << 26) as usize)).is_empty()
                || b == [1]
        };
        let why = caught(Reader::new("eats", vec![vec![1]], eats));
        assert!(why.contains("bytes of memory"), "{why}");
        let slow = |b: &[u8]| {
            if b.len() > 40 {
                std::thread::sleep(Duration::from_millis(3));
            }
            true
        };
        let r = Reader::new("slow", vec![vec![1; 41]], slow).loose();
        assert!(caught(r.within(Duration::from_millis(2))).contains("allowed"));
        let part = |b: &[u8]| b.starts_with(&[1, 2]);
        assert!(caught(Reader::new("part", vec![vec![1, 2, 3]], part)).contains("part of a"));
    }

    #[test]
    fn the_same_seed_gives_the_same_bytes() {
        let all = |seed| {
            let mut r = Rng::new(seed);
            (0..500)
                .map(|i| if i % 5 == 0 { junk(&mut r) } else { mangle(&mut r, &[7; 60], &[1, 2]) })
                .collect::<Vec<_>>()
        };
        assert_eq!(all(3), all(3));
        assert_ne!(all(3), all(4));
    }
}
