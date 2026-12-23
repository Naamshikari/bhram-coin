#!/bin/sh
# Builds playground/pkg. Needs the wasm32-unknown-unknown target and
# wasm-bindgen-cli in exactly the version of the wasm-bindgen crate.
# RUSTC, CARGO and WASM_BINDGEN can point elsewhere.
set -eu
cd "$(dirname "$0")"
target=${CARGO_TARGET_DIR:-../../target}
"${CARGO:-cargo}" build -j 1 --release --locked --target wasm32-unknown-unknown -p bhram-script-wasm
rm -rf playground/pkg
"${WASM_BINDGEN:-wasm-bindgen}" --target web --out-dir playground/pkg "$target/wasm32-unknown-unknown/release/bhram_script_wasm.wasm"
