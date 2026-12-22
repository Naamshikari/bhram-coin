#!/bin/sh
# Builds the proof, runs it through Python bindings, and writes the Kotlin and
# Swift bindings. Needs crates/bhram-wallet. Does not need Android or Apple tools.
set -eu
cd "$(dirname "$0")"
target="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build -j 1 --features bindgen
lib="$target/debug/libbhram_phone_proof.so"; [ -f "$lib" ] || lib="${lib%.so}.dylib"
out="$target/bindings"
for l in python kotlin swift; do "$target/debug/bindgen" generate --library "$lib" --language $l --no-format --out-dir "$out/$l"; done
cp "$lib" "$out/python/"
python3 tests/proof.py "$out/python"
