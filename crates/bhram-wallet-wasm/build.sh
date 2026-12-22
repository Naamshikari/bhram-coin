#!/bin/sh
# Builds pkg/ from source. Needs the wasm32-unknown-unknown target and
# wasm-bindgen-cli in exactly the version of the wasm-bindgen crate.
# RUSTC, CARGO and WASM_BINDGEN can point elsewhere.
set -eu
cd "$(dirname "$0")"
target=${CARGO_TARGET_DIR:-../../target}
"${CARGO:-cargo}" build --release --locked --target wasm32-unknown-unknown -p bhram-wallet-wasm
rm -rf pkg
"${WASM_BINDGEN:-wasm-bindgen}" --target web --out-dir pkg "$target/wasm32-unknown-unknown/release/bhram_wallet_wasm.wasm"
