//! Two explorations, each under a time limit:
//!
//!   explore cells             map every trace cell that no constraint reads
//!                             (a change of it alone leaves all 823 zero)
//!   explore damage <dir> <secs> <out.json>
//!                             random damage of the valid proofs: never
//!                             ACCEPT, no panic, time per check; writes the
//!                             cases in the vectors.json format with this
//!                             verifier's answers, for the first program
//!                             to answer too.

#[path = "../tests/support/witness.rs"]
mod witness;

use bhram_verify2::air::{self, ROWS, WIDTH};
use bhram_verify2::field::F;
use bhram_verify2::transcript::unhex;
use bhram_verify2::{verify, Statement};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;

fn group(col: usize) -> &'static str {
    match col {
        0..=127 => "b",
        128..=255 => "d",
        256..=263 => "a",
        264..=271 => "c",
        272..=279 => "k",
        280..=311 => "m",
        312..=327 => "nk",
        328 => "dir",
        329 => "pos",
        330 => "lo",
        331 => "hi",
        _ => "real",
    }
}

fn slot_kind(s: usize) -> String {
    match s {
        0 | 31 => "OWNER".into(),
        1 | 32 => "NOTE".into(),
        2 | 33 => "NULL".into(),
        62 | 63 => "OUT".into(),
        _ => "NODE".into(),
    }
}

fn cells() {
    let b = witness::build(&witness::sample());
    assert!(witness::failures(&b.trace, &b.pubv).is_empty());
    let table = air::table();
    let mut t = b.trace.clone();
    // (group, slot kind, row in slot) -> count of free cells, and slots seen
    let mut free: BTreeMap<(String, String, usize), (usize, Vec<usize>)> = BTreeMap::new();
    let start = Instant::now();
    for r in 0..ROWS {
        for col in 0..WIDTH {
            let old = t[r][col];
            // A bit is flipped, anything else moved by one.
            t[r][col] = if col < 256 { F::ONE.sub(old) } else { old.add(F::ONE) };
            let breaks = witness::failures_near(&t, &b.pubv, &table, r);
            t[r][col] = old;
            if !breaks {
                let e = free
                    .entry((group(col).to_string(), slot_kind(r / 32), r % 32))
                    .or_insert((0, Vec::new()));
                e.0 += 1;
                if !e.1.contains(&(r / 32)) {
                    e.1.push(r / 32);
                }
            }
        }
    }
    println!("cell map in {:.1} s", start.elapsed().as_secs_f64());
    for ((g, k, row), (n, slots)) in &free {
        println!("{g:5} {k:6} row {row:2}: {n:5} free cells in {} slots", slots.len());
    }
}

fn statement(v: &Value) -> Statement {
    let h = |x: &Value| -> [u8; 32] { unhex(x.as_str().unwrap_or("")).unwrap_or_default().try_into().unwrap_or([0; 32]) };
    let num = |k: &str| v[k].as_str().and_then(|s| s.parse().ok()).or(v[k].as_u64()).unwrap_or(0);
    Statement {
        root: h(&v["root"]),
        tree: num("tree") as u32,
        nullifiers: [h(&v["nullifiers"][0]), h(&v["nullifiers"][1])],
        commitments: [h(&v["commitments"][0]), h(&v["commitments"][1])],
        value_in: num("value_in"),
        value_out: num("value_out"),
        context: h(&v["context"]),
    }
}

/// A small deterministic generator (xorshift), so a run can be repeated.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn damage(dir: &str, secs: f64, out: &str) {
    let text = std::fs::read_to_string(format!("{dir}/vectors.json")).unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let base_entry = &v["proofs"][0];
    let base = std::fs::read(format!("{dir}/{}", base_entry["file"].as_str().unwrap_or(""))).unwrap_or_default();
    let st = statement(&base_entry["statement"]);
    assert_eq!(verify(&st, &base), Ok(()));
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut changes = Vec::new();
    let mut worst = 0f64;
    let start = Instant::now();
    let mut n = 0usize;
    while start.elapsed().as_secs_f64() < secs {
        let at = rng.below(base.len());
        let kind = rng.below(10);
        let (remove, insert): (usize, Vec<u8>) = match kind {
            // one byte changed (most of the cases)
            0..=5 => (1, vec![(base[at] ^ (1 + rng.below(255) as u8))]),
            // four bytes: a field element replaced by a random u32
            6 => (4.min(base.len() - at), (rng.next() as u32).to_le_bytes().to_vec()),
            // a byte removed
            7 => (1, vec![]),
            // a byte added
            8 => (0, vec![rng.below(256) as u8]),
            // a run of up to 64 bytes cut
            _ => ((1 + rng.below(64)).min(base.len() - at), vec![]),
        };
        let mut bytes = base.clone();
        bytes.splice(at..at + remove, insert.iter().copied());
        let t = Instant::now();
        let r = verify(&st, &bytes);
        worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
        let name = match r {
            Ok(()) => "ACCEPT",
            Err(e) => e.name(),
        };
        if r.is_ok() {
            eprintln!("ACCEPTED damage at {at}: remove {remove}, insert {}", hex(&insert));
        }
        *counts.entry(name).or_insert(0) += 1;
        changes.push(json!({
            "name": format!("random {n}"),
            "expect": name,
            "change": {"at": at, "remove": remove, "insert": hex(&insert)},
        }));
        n += 1;
    }
    println!("{n} damaged proofs in {secs} s, slowest check {worst:.1} ms");
    for (k, c) in &counts {
        println!("  {k}: {c}");
    }
    let file = json!({
        "format": 1,
        "about": "random damage of valid-1.proof; expect = bhram-verify2's answer",
        "proofs": [base_entry],
        "changes": changes,
    });
    let _ = std::fs::write(out, serde_json::to_string(&file).unwrap_or_default());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("cells") => cells(),
        Some("damage") => damage(
            args.get(2).map(|s| s.as_str()).unwrap_or("."),
            args.get(3).and_then(|s| s.parse().ok()).unwrap_or(60.0),
            args.get(4).map(|s| s.as_str()).unwrap_or("damage.json"),
        ),
        _ => eprintln!("explore cells | explore damage <dir> <secs> <out.json>"),
    }
}
