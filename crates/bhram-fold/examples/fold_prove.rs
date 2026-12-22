//! `fold-prove`: one compressed proof of real pool proofs, measured.
//!
//! Made to run on a machine other than the one it was built on:
//!
//! ```text
//! fold-prove                         prove and check, inputs beside the program
//! fold-prove --count 1               one payment per record (smallest circuit)
//! fold-prove --log-blowup 1 --queries 176
//!                                    other settings of the compressed proof
//!                                    (measuring only; such records are not valid)
//! fold-prove --circuit-only          fill and check the circuit, no proof (little memory)
//! fold-prove --no-forgery            skip the second proof, made by a lying compactor
//! fold-prove --inputs FILE           another inputs file
//! fold-prove make-inputs FILE N      write N real pool proofs (about 15 s each)
//! ```
//!
//! Threads: all cores by default; `RAYON_NUM_THREADS=1` for one.
//! Exit code 0 only if everything that was asked for passed.
#[path = "../tests/common/mod.rs"]
mod common;
use bhram_fold::epoch::{Checker, Compactor, Payment, Record, SETTINGS};
use bhram_fold::system::{security, security_2020, Settings};
use bhram_fold::{check, tables};
use bhram_private::circuit::Statement;
use bhram_private::proof::{self as pool, Proof};
use std::path::{Path, PathBuf};
use std::time::Instant;

const MAGIC: &[u8; 20] = b"BHRAM-FOLD-INPUTS-1\n";

/// Peak memory of this process in MB.
#[cfg(not(windows))]
fn peak() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            let l = s.lines().find(|l| l.starts_with("VmHWM"))?.to_owned();
            l.split_whitespace().nth(1)?.parse::<f64>().ok()
        })
        .map_or(0.0, |kb| kb / 1024.0)
}
/// Processor seconds of all threads so far.
#[cfg(not(windows))]
fn cpu() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let f: Vec<&str> = s.rsplit(')').next().unwrap_or("").split_whitespace().collect();
    let tick = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (tick(11) + tick(12)) / 100.0
}
/// Windows: asked of PowerShell, which needs no unsafe code here.
#[cfg(windows)]
fn ask(expr: &str) -> f64 {
    let cmd = format!("(Get-Process -Id {}).{expr}", std::process::id());
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &cmd])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().replace(',', ".").parse().ok())
        .unwrap_or(0.0)
}
#[cfg(windows)]
fn peak() -> f64 {
    ask("PeakWorkingSet64") / 1024.0 / 1024.0
}
#[cfg(windows)]
fn cpu() -> f64 {
    ask("TotalProcessorTime.TotalSeconds")
}
struct Clock(Instant, f64);
impl Clock {
    fn new() -> Self {
        Self(Instant::now(), cpu())
    }
    /// Prints and restarts; returns wall seconds.
    fn say(&mut self, what: &str) -> f64 {
        let wall = self.0.elapsed().as_secs_f64();
        println!(
            "{what}: {wall:.2} s wall, {:.2} s processor, peak memory so far {:.0} MB",
            cpu() - self.1,
            peak()
        );
        *self = Self::new();
        wall
    }
}

fn die(msg: &str) -> ! {
    println!("RESULT: FAILED ({msg})");
    std::process::exit(1)
}

fn put(out: &mut Vec<u8>, p: &Payment, proof: &Proof) {
    let s = &p.statement;
    out.extend(p.id);
    out.extend(s.root);
    out.extend(s.tree.to_le_bytes());
    s.nullifiers.iter().for_each(|n| out.extend(n));
    s.commitments.iter().for_each(|c| out.extend(c));
    out.extend(s.value_in.to_le_bytes());
    out.extend(s.value_out.to_le_bytes());
    out.extend(s.context);
    out.extend((proof.0.len() as u32).to_le_bytes());
    out.extend(&proof.0);
}

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn d(&mut self) -> Option<[u8; 32]> {
        self.take(32)?.try_into().ok()
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

fn read_inputs(path: &Path) -> Option<Vec<(Payment, Proof)>> {
    let bytes = std::fs::read(path).ok()?;
    let mut r = Reader(&bytes);
    if r.take(MAGIC.len())? != MAGIC {
        return None;
    }
    let n = r.u32()?;
    let mut out = vec![];
    for _ in 0..n {
        let id = r.d()?;
        let statement = Statement {
            root: r.d()?,
            tree: r.u32()?,
            nullifiers: [r.d()?, r.d()?],
            commitments: [r.d()?, r.d()?],
            value_in: r.u64()?,
            value_out: r.u64()?,
            context: r.d()?,
        };
        let len = r.u32()? as usize;
        if len > pool::MAX_PROOF_BYTES {
            return None;
        }
        let proof = Proof(r.take(len)?.to_vec());
        out.push((Payment { id, statement }, proof));
    }
    r.0.is_empty().then_some(out)
}

fn make_inputs(path: &str, n: u64) {
    let mut out = MAGIC.to_vec();
    out.extend((n as u32).to_le_bytes());
    for i in 0..n {
        let mut c = Clock::new();
        let (statement, proof) = common::payment(i + 1);
        let id = common::bytes(&mut common::rng(i + 100));
        put(&mut out, &Payment { id, statement }, &proof);
        c.say(&format!("pool proof {} of {n}, {} bytes", i + 1, proof.0.len()));
    }
    std::fs::write(path, out).unwrap_or_else(|e| die(&format!("cannot write {path}: {e}")));
    println!("wrote {path}");
}

/// A record a dishonest compactor makes for an unbalanced payment: the
/// pool proof is made from a false trace, the native check is skipped,
/// and the real prover runs on whatever the circuit then holds.
fn forge(compactor: &Compactor, size: usize) -> (Record, Vec<Payment>) {
    let mut c = Clock::new();
    let (s, w) = common::honest(9, [700, 300, 700, 400], 0, 0);
    let t = bhram_private::trace::generate(&w, s.tree, 0, 0);
    let p = pool::prove_trace(&s, t, [3; 32]).unwrap_or_else(|_| die("false pool proof"));
    if bhram_private::second::verify(&s, &p).is_ok() {
        die("the false pool proof passed the native check");
    }
    let list: Vec<Payment> = (0..size).map(|_| Payment { id: [1; 32], statement: s.clone() }).collect();
    let proofs: Vec<&Proof> = (0..size).map(|_| &p).collect();
    let (program, values) = compactor
        .run_unchecked(7, 0, &list, &proofs)
        .unwrap_or_else(|e| die(&format!("forgery: {e:?}")));
    let traces = tables::traces(&program, &values);
    let words: Vec<u32> = program
        .public
        .iter()
        .map(|p| match p {
            bhram_fold::wires::Pin::Make(w) | bhram_fold::wires::Pin::Read(w) => values.words[*w as usize],
            bhram_fold::wires::Pin::None => 0,
        })
        .collect();
    let proof = compactor
        .prover()
        .prove_traces(&traces, &bhram_fold::system::public_values(&words))
        .unwrap_or_else(|_| die("forgery: the prover stopped"));
    c.say("forged record made");
    let record = Record {
        system: bhram_fold::epoch::HASH_STARK,
        version: bhram_fold::epoch::VERSION,
        epoch: 7,
        first: 0,
        count: size as u32,
        proof,
    };
    (record, list)
}

fn machine() -> String {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = info
        .lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split(':').nth(1))
        .map(str::to_owned)
        .or_else(|| std::env::var("PROCESSOR_IDENTIFIER").ok())
        .unwrap_or_else(|| "unknown".into())
        .trim()
        .to_owned();
    let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
    let memory = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            let l = s.lines().find(|l| l.starts_with("MemTotal"))?.to_owned();
            l.split_whitespace().nth(1)?.parse::<f64>().ok()
        })
        .map_or(0.0, |kb| kb / 1024.0 / 1024.0);
    let pool = std::env::var("RAYON_NUM_THREADS").unwrap_or_else(|_| "all".into());
    format!(
        "{model}, {threads} hardware threads ({pool} used), {memory:.1} GB, avx2 {}",
        std::arch::is_x86_feature_detected!("avx2")
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("make-inputs") {
        let file = args.get(2).unwrap_or_else(|| die("make-inputs FILE N"));
        let n = args.get(3).and_then(|n| n.parse().ok()).unwrap_or(2);
        return make_inputs(file, n);
    }
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        Some(args.get(i + 1).cloned().unwrap_or_else(|| die(&format!("{name} needs a value"))))
    };
    let number = |name: &str| -> Option<usize> {
        value(name).map(|v| v.parse().unwrap_or_else(|_| die(&format!("{name}: not a number"))))
    };
    // Beside the program, else the copy in the repository (`cargo run`).
    let beside = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("fold-inputs.bin")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("inputs").join("fold-inputs.bin")
        });
    let inputs = value("--inputs").map_or(beside, PathBuf::from);
    let settings = Settings {
        log_blowup: number("--log-blowup").unwrap_or(SETTINGS.log_blowup),
        queries: number("--queries").unwrap_or(SETTINGS.queries),
        ..SETTINGS
    };
    let official = settings == SETTINGS;

    println!(
        "fold-prove, commit {}, built {}",
        option_env!("BHRAM_COMMIT").unwrap_or("unknown"),
        option_env!("BHRAM_BUILT").unwrap_or("unknown")
    );
    println!("machine: {}", machine());
    println!("inputs: {}", inputs.display());
    let all = read_inputs(&inputs)
        .unwrap_or_else(|| die(&format!("cannot read inputs {}", inputs.display())));
    let count = number("--count").unwrap_or(all.len()).min(all.len());
    if count == 0 {
        die("no payments");
    }
    let size = count.next_power_of_two();
    let (payments, proofs): (Vec<Payment>, Vec<Proof>) = all.into_iter().take(count).unzip();
    let raw_bytes: usize = proofs.iter().map(|p| p.0.len()).sum();

    let mut total = Clock::new();
    let mut c = Clock::new();
    for (p, proof) in payments.iter().zip(&proofs) {
        if bhram_private::second::verify(&p.statement, proof).is_err() {
            die("a pool proof in the inputs is not valid");
        }
    }
    let native = c.say(&format!("{count} pool proofs checked natively"));
    println!("  {:.1} ms each, {raw_bytes} bytes in all", 1000.0 * native / count as f64);

    let compactor = Compactor::with_settings(size, settings)
        .unwrap_or_else(|e| die(&format!("setting up the circuit: {e:?}")));
    let key = compactor.key().unwrap_or_else(|_| die("no key"));
    let program = compactor.prover().program();
    let rows = tables::used_rows(program);
    println!(
        "circuit for {size} payment(s), {count} real: {} BLAKE3 compressions",
        program.slots.len()
    );
    for (name, (used, log)) in ["blake3", "gates", "packs", "runs", "splits", "words"]
        .iter()
        .zip(rows.iter().zip(key.log_rows))
    {
        println!("  {name:7} {used:9} rows used of 2^{log}");
    }
    let (unique, johnson) = security(&settings, &key.log_rows);
    let [batch, fold, query, old] = security_2020(&settings, &key.log_rows);
    println!(
        "compressed proof settings: rate 1/{}, {} queries, grinding {}/{}/{} bits; proven {old:.1} bits by the bound of 2020 (batching {batch:.1}, folding {fold:.1}, queries {query:.1}), {johnson:.1} by the Johnson bound of 2026, {unique:.1} by unique decoding{}",
        1 << settings.log_blowup,
        settings.queries,
        settings.batch_grinding,
        settings.commit_grinding,
        settings.query_grinding,
        if official { "" } else { "; NOT the release settings, for measuring only" }
    );
    c.say("circuit and fixed columns committed");

    let refs: Vec<&Proof> = proofs.iter().collect();
    let (program, values) = compactor
        .run(7, 0, &payments, &refs)
        .unwrap_or_else(|e| die(&format!("filling the circuit: {e:?}")));
    let airs = tables::prover_side(&program);
    let traces = tables::traces(&program, &values);
    let words: Vec<u32> = program
        .public
        .iter()
        .map(|p| match p {
            bhram_fold::wires::Pin::Make(w) | bhram_fold::wires::Pin::Read(w) => {
                values.words[*w as usize]
            }
            bhram_fold::wires::Pin::None => 0,
        })
        .collect();
    let public = bhram_fold::system::public_values(&words);
    if let Some(at) = check::constraints(&airs, &traces, &public) {
        die(&format!("the circuit is not satisfied (table, row, constraint) {at:?}"));
    }
    if !check::buses(&airs, &traces, &public) {
        die("a value read is not the value made");
    }
    drop((airs, traces, program, values));
    c.say("circuit filled; every constraint and both buses hold");
    if flag("--circuit-only") {
        total.say("total");
        println!("RESULT: PASS (circuit only, no proof made)");
        return;
    }

    let record = compactor
        .compress(7, 0, &payments, &refs)
        .unwrap_or_else(|e| die(&format!("proving: {e:?}")));
    let prove = c.say("PROVE (compressed proof)");
    let forgery = if flag("--no-forgery") { None } else { Some(forge(&compactor, size)) };
    drop(compactor);
    let n = record.proof.len();
    println!(
        "PROOF SIZE: {n} bytes for {count} payment(s); the raw proofs were {raw_bytes} bytes ({:.1}x)",
        raw_bytes as f64 / n as f64
    );

    let checker = Checker::with_settings(&[(size, key)], settings)
        .unwrap_or_else(|_| die("checker"));
    c.say("checker set up");
    let t = Instant::now();
    let ok = checker.check(&record, &payments);
    let check_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!("CHECK: {check_ms:.1} ms, {}", if ok.is_ok() { "accepted" } else { "REFUSED" });
    if ok.is_err() {
        die("the program's own proof was refused");
    }
    // It must not accept what it should not.
    let mut bad = record.clone();
    bad.proof[n / 2] ^= 1;
    let moved = Record { first: 1, ..record.clone() };
    let mut other = payments.clone();
    other[0].id[0] ^= 1;
    let refused = checker.check(&bad, &payments).is_err()
        && checker.check(&moved, &payments).is_err()
        && checker.check(&record, &other).is_err();
    println!("tamper checks (damaged proof, moved record, other payment): {}", if refused { "all refused" } else { "ONE ACCEPTED" });
    if !refused {
        die("a changed record was accepted");
    }
    if let Some((forged, list)) = forgery {
        let caught = checker.check(&forged, &list).is_err();
        println!(
            "forgery (a compactor proves a payment that creates 100 units from nothing, with the real prover): {}",
            if caught { "refused" } else { "ACCEPTED" }
        );
        if !caught {
            die("a record for a false payment was accepted");
        }
    }
    total.say("total");
    println!(
        "SUMMARY: count {count}, rate 1/{}, {} queries, prove {prove:.1} s, peak {:.0} MB, proof {n} bytes, check {check_ms:.1} ms",
        1 << settings.log_blowup,
        settings.queries,
        peak()
    );
    println!("RESULT: PASS");
}
