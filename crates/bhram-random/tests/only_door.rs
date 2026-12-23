//! No other way to random bytes in the source of the product. A second
//! generator, even an unused one, is what a silent fallback is made of.
#![allow(clippy::unwrap_used)]
use std::path::{Path, PathBuf};

/// Names of generators, in Rust, scripts and the phone apps.
const OTHERS: &[&str] = &[
    "getrandom::", "rand::", "OsRng", "SysRng", "thread_rng", "SmallRng", "StdRng", "from_entropy(&mut", "fastrand",
    "Math.random", "java.util.Random", "kotlin.random", "Random.Default", "arc4random", "drand48", "$RANDOM",
];
/// Where chance is no secret, or there is no secret.
const MAY: &[(&str, &str)] = &[
    ("crates/bhram-random/", "the door itself"),
    ("crates/bhram-net/src/", "whom to call and when; its key is handed in by the node"),
];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if p.is_dir() {
            if !["target", "node_modules", "dist", "tests", "test", "androidTest", "Tests", "fuzz", "build", "mock"].contains(&name.as_str()) && !name.starts_with('.') {
                walk(&p, out);
            }
        } else if ["rs", "ts", "js", "mjs", "kt", "swift", "sh", "ps1"].iter().any(|x| name.ends_with(&format!(".{x}"))) && name != "tests.rs" {
            out.push(p);
        }
    }
}

#[test]
fn there_is_only_one_door() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let mut files = Vec::new();
    for d in ["crates", "apps", "packaging"] {
        walk(&root.join(d), &mut files);
    }
    assert!(files.len() > 200, "looked in the wrong place");
    let mut bad = Vec::new();
    for f in files {
        let name = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if MAY.iter().any(|(p, _)| name.starts_with(p)) {
            continue;
        }
        for (n, line) in std::fs::read_to_string(&f).unwrap().lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            if let Some(w) = OTHERS.iter().find(|w| code.contains(**w)) {
                bad.push(format!("{name}:{}: {w}", n + 1));
            }
        }
    }
    assert!(bad.is_empty(), "random bytes past bhram-random:\n{}", bad.join("\n"));
}

/// Two places stretch bytes that came through the door: the numbers of a
/// private payment (`rng` in wallet.rs) and the masks of its proof (`prove`
/// in proof.rs). Both hash them with the payment itself first. Elsewhere
/// proof.rs starts its generator with zeros, to check or measure proofs,
/// which draws nothing.
#[test]
fn seeded_generators_are_known() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap();
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let with: Vec<_> = files.iter()
        .filter(|f| std::fs::read_to_string(f).unwrap().contains("Rng::from_seed(") && !f.ends_with("only_door.rs"))
        .map(|f| f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(with, ["bhram-private/src/proof.rs", "bhram-private/src/wallet.rs"]);
}
