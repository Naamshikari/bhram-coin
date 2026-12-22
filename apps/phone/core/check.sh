#!/bin/sh
# Builds the core, tests it through generated Python bindings and writes the
# Kotlin and Swift bindings. With BHRAM_DEVNET set to apps/web/devnet's program
# it also pays on the real ledger. Needs neither Android nor Apple tools.
set -eu
cd "$(dirname "$0")"
target="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build -j 1 --features bindgen
lib="$target/debug/libbhram_phone.so"; [ -f "$lib" ] || lib="${lib%.so}.dylib"
out="$target/bindings"; rm -rf "$out"
for l in python kotlin swift; do "$target/debug/bindgen" generate --library "$lib" --language $l --config uniffi.toml --no-format --out-dir "$out/$l"; done
cp "$lib" "$out/python/"
python3 tests/core_test.py "$out/python"
