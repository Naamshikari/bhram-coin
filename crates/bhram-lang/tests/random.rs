//! Random programs: source and bytecode must mean the same, bounds must
//! hold, coins must add up. More rounds: `ROUNDS=20000 cargo test ...`.
mod gen;
use bhram_lang::{compile, format};
use bhram_vm::{verify, Package};
use gen::{program, Life, Rng};

pub fn rounds(default: u64) -> u64 {
    std::env::var("ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(default)
}

#[test]
fn source_and_bytecode_agree_on_random_programs() {
    let (mut ok, mut large, mut calls, mut accepted) = (0, 0, 0, 0);
    let n = rounds(400);
    let start: u64 = std::env::var("SEED").map_or(0, |s| s.parse().unwrap());
    for seed in start..start + n {
        let mut r = Rng(seed);
        let source = program(&mut r);
        let c = match compile(&source) {
            Ok(c) => c,
            Err(e)
                if e.message.contains("costs too much")
                    || e.message.contains("memory")
                    || e.message.contains("nested too deeply")
                    || e.message.contains("one call may do") =>
            {
                large += 1;
                continue;
            }
            Err(e) => panic!("seed {seed}: {}\n{source}", e.show(&source)),
        };
        ok += 1;
        assert_eq!(Package::from_bytes(&c.bytes).unwrap().to_bytes(), c.bytes);
        let tidy = format(&source).unwrap();
        assert_eq!(format(&tidy).unwrap(), tidy, "seed {seed}");
        assert_eq!(compile(&tidy).unwrap().bytes, c.bytes, "seed {seed}");
        let bounds = verify(&c.package).unwrap();
        let hook = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for life in 0..3 {
                let mut l = Life::new(&c.package);
                for _ in 0..12 {
                    l.step(&c.package, Some(&c), &bounds, &mut r);
                    if l.inst.is_none() && l.accepted > 0 {
                        break;
                    }
                }
                let _ = life;
                calls += l.calls;
                accepted += l.accepted;
            }
        }));
        if hook.is_err() {
            panic!("seed {seed}:\n{tidy}");
        }
    }
    println!("{ok} programs, {large} too large, {calls} calls, {accepted} accepted");
    assert!(
        ok * 10 > n * 7 && accepted * 4 > calls,
        "{ok} of {n} programs, {accepted} of {calls} calls"
    );
}
