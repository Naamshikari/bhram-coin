#!/bin/bash
# Builds the Rust core for Android phones (arm64) and the emulator (x86_64)
# and puts it where Gradle packs it. Needs the NDK: ANDROID_NDK_HOME.
# ../core/check.sh must have run before; it writes the Kotlin bindings.
set -euo pipefail
cd "$(dirname "$0")/../core"
: "${ANDROID_NDK_HOME:?set it to the folder of the Android NDK}"
api=31
case "$(uname -s)" in Darwin) host=darwin-x86_64 ;; *) host=linux-x86_64 ;; esac
bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host/bin"
target="${CARGO_TARGET_DIR:-$PWD/target}"
for pair in aarch64-linux-android:arm64-v8a x86_64-linux-android:x86_64; do
  t="${pair%%:*}"; abi="${pair##*:}"
  rustup target add "$t"
  v="$(echo "$t" | tr a-z- A-Z_)"; w="$(echo "$t" | tr - _)"
  export "CARGO_TARGET_${v}_LINKER=$bin/$t$api-clang" "CC_$w=$bin/$t$api-clang" "AR_$w=$bin/llvm-ar"
  # 16 KB pages: required on newer phones.
  export "CARGO_TARGET_${v}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
  cargo build --locked --release --lib --features "${BHRAM_PHONE_FEATURES-tor}" --target "$t"
  mkdir -p "../android/app/src/main/jniLibs/$abi"
  cp "$target/$t/release/libbhram_phone.so" "../android/app/src/main/jniLibs/$abi/"
done
