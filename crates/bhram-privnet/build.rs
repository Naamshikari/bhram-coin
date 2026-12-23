//! Refuses a nightly compiler. Nym still brings curve25519-dalek 4, which on
//! nightly, and only there, takes a path for AVX-512 that can multiply
//! wrongly (RUSTSEC-2026-0620). It asks for the channel the same way.
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=RUSTC");
    println!("cargo:rerun-if-env-changed=RUSTC_BOOTSTRAP");
    println!("cargo:rerun-if-changed=build.rs");
    let rustc = std::env::var_os("RUSTC").expect("cargo names the compiler");
    let out = Command::new(rustc).arg("-vV").output().expect("the compiler answers");
    let said = String::from_utf8_lossy(&out.stdout);
    let release = said.lines().find_map(|l| l.strip_prefix("release: ")).expect("a version");
    assert!(!release.contains("nightly"), "bhram-route needs a stable compiler, not {release}: RUSTSEC-2026-0620");
}
