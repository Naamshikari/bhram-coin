#!/bin/bash
# Builds the Rust core for iPhones and simulators and makes the Xcode project.
# Needs a Mac with Xcode, Rust and XcodeGen (brew install xcodegen).
#
#   ./make.sh                         for the simulator, no Apple account
#   BHRAM_APPLE_TEAM=ABCDE12345 ./make.sh   to run on your own iPhone
#
# NFC and App Attest need a paid developer account. With a free one, leave
# out the entitlements: BHRAM_NO_ENTITLEMENTS=1. The app then has every other
# way across, and registers without chip evidence.
set -euo pipefail
cd "$(dirname "$0")/../core"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
target="${CARGO_TARGET_DIR:-$PWD/target}"
out="$PWD/../ios/Generated"
rm -rf "$out"; mkdir -p "$out/headers"
targets="aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios"
rustup target add $targets
for t in $targets; do cargo build --locked --release --lib --features "${BHRAM_PHONE_FEATURES-tor}" --target "$t"; done

# The bindings are written from a library of this computer.
cargo build --locked --features bindgen
lib="$target/debug/libbhram_phone.dylib"
"$target/debug/bindgen" generate --library "$lib" --language swift --config uniffi.toml --no-format --out-dir "$out"
mv "$out/BhramCoreFFI.h" "$out/headers/"
mv "$out/BhramCoreFFI.modulemap" "$out/headers/module.modulemap"
lipo -create "$target/aarch64-apple-ios-sim/release/libbhram_phone.a" "$target/x86_64-apple-ios/release/libbhram_phone.a" -output "$out/sim.a"
mkdir -p "$out/simlib"; mv "$out/sim.a" "$out/simlib/libbhram_phone.a"
xcodebuild -create-xcframework \
  -library "$target/aarch64-apple-ios/release/libbhram_phone.a" -headers "$out/headers" \
  -library "$out/simlib/libbhram_phone.a" -headers "$out/headers" \
  -output "$out/BhramCoreFFI.xcframework"
rm -rf "$out/simlib"

cd "$out/.."
export BHRAM_APPLE_TEAM="${BHRAM_APPLE_TEAM:-}"
if [ -n "$BHRAM_APPLE_TEAM" ] && [ -z "${BHRAM_NO_ENTITLEMENTS:-}" ]; then export BHRAM_ENTITLEMENTS=BHRAM.entitlements; else export BHRAM_ENTITLEMENTS=; fi
xcodegen generate
echo "Open apps/phone/ios/BHRAM.xcodeproj"
