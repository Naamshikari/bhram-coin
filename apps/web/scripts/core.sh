#!/bin/sh
# Builds the wallet core from crates/bhram-wallet-wasm, and the compiler of
# BHRAM Script from crates/bhram-script-wasm, into apps/web/core.
# Needs Rust with the wasm32-unknown-unknown target, and wasm-bindgen of the
# exact version in that crate: cargo install --locked wasm-bindgen-cli --version <it>
set -eu
web="$(cd "$(dirname "$0")/.." && pwd)"; repo="${BHRAM_REPO:-$web/../..}"
crate="$repo/crates/bhram-wallet-wasm"
want="$(sed -n 's/^wasm-bindgen = "=\(.*\)"/\1/p' "$crate/Cargo.toml")"
have="$("${WASM_BINDGEN:-wasm-bindgen}" --version | cut -d' ' -f2)"
[ "$want" = "$have" ] || { echo "wasm-bindgen $want needed, found $have" >&2; exit 1; }
cd "$repo"
"${CARGO:-cargo}" build -j 1 --locked --release --target wasm32-unknown-unknown -p bhram-wallet-wasm
"${WASM_BINDGEN:-wasm-bindgen}" --target web --out-name bhram_wallet --out-dir "$web/core" "${CARGO_TARGET_DIR:-$repo/target}/wasm32-unknown-unknown/release/bhram_wallet_wasm.wasm"
if [ -d "$repo/crates/bhram-script-wasm" ]; then
  "${CARGO:-cargo}" build -j 1 --locked --release --target wasm32-unknown-unknown -p bhram-script-wasm
  "${WASM_BINDGEN:-wasm-bindgen}" --target web --out-name bhram_script_wasm --out-dir "$web/core" "${CARGO_TARGET_DIR:-$repo/target}/wasm32-unknown-unknown/release/bhram_script_wasm.wasm"
fi
