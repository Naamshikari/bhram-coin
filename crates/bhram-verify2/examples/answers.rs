//! Prints this verifier's answer for each entry of a file in the format of
//! vectors.json (proofs, then changes, then the transaction), one per line,
//! with the time of each check on stderr.
//!
//!     cargo run --release -p bhram-verify2 --example answers -- vectors.json

use bhram_verify2::transcript::unhex;
use bhram_verify2::{verify, Statement};
use serde_json::Value;
use std::path::Path;
use std::time::Instant;

fn h32(v: &Value) -> Result<[u8; 32], String> {
    let b = unhex(v.as_str().ok_or("hex")?).ok_or("hex")?;
    b.try_into().map_err(|_| "32 bytes".to_string())
}

fn statement(v: &Value) -> Result<Statement, String> {
    let num = |k: &str| -> Result<u64, String> {
        match &v[k] {
            Value::String(s) => s.parse().map_err(|_| format!("{k}")),
            other => other.as_u64().ok_or(format!("{k}")),
        }
    };
    Ok(Statement {
        root: h32(&v["root"])?,
        tree: num("tree")? as u32,
        nullifiers: [h32(&v["nullifiers"][0])?, h32(&v["nullifiers"][1])?],
        commitments: [h32(&v["commitments"][0])?, h32(&v["commitments"][1])?],
        value_in: num("value_in")?,
        value_out: num("value_out")?,
        context: h32(&v["context"])?,
    })
}

fn answer(st: &Statement, bytes: &[u8], times: &mut Vec<f64>) -> String {
    let t = Instant::now();
    let a = match verify(st, bytes) {
        Ok(()) => "ACCEPT".to_string(),
        Err(r) => r.name().to_string(),
    };
    times.push(t.elapsed().as_secs_f64() * 1000.0);
    a
}

fn main() -> Result<(), String> {
    let path = std::env::args().nth(1).ok_or("usage: answers <vectors.json>")?;
    let dir = Path::new(&path).parent().unwrap_or(Path::new("."));
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let read = |f: &Value| std::fs::read(dir.join(f.as_str().unwrap_or(""))).map_err(|e| e.to_string());
    let mut times = Vec::new();
    let proofs = v["proofs"].as_array().cloned().unwrap_or_default();
    for p in &proofs {
        let a = answer(&statement(&p["statement"])?, &read(&p["file"])?, &mut times);
        println!("{} {}", p["file"].as_str().unwrap_or(""), a);
    }
    if let Some(first) = proofs.first() {
        let base = read(&first["file"])?;
        let base_st = statement(&first["statement"])?;
        for c in v["changes"].as_array().cloned().unwrap_or_default() {
            let st = if c.get("statement").is_some() { statement(&c["statement"])? } else { base_st.clone() };
            let mut bytes = base.clone();
            if let Some(ch) = c.get("change") {
                let at = ch["at"].as_u64().ok_or("at")? as usize;
                let remove = ch["remove"].as_u64().ok_or("remove")? as usize;
                let mut insert = unhex(ch["insert"].as_str().ok_or("insert")?).ok_or("hex")?;
                insert.extend(std::iter::repeat_n(0u8, ch["zeros"].as_u64().unwrap_or(0) as usize));
                if at + remove > bytes.len() {
                    return Err(format!("change out of range: {}", c["name"]));
                }
                bytes.splice(at..at + remove, insert);
            }
            println!("{} {}", c["name"].as_str().unwrap_or(""), answer(&st, &bytes, &mut times));
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    if let (Some(lo), Some(hi)) = (times.first(), times.last()) {
        let med = times[times.len() / 2];
        eprintln!("{} checks: min {lo:.2} ms, median {med:.2} ms, max {hi:.2} ms", times.len());
    }
    Ok(())
}
