#!/bin/sh
# Runs tests/route.rs in a network of its own (loopback only) with a real
# Tor network of our own in it. Build first, all into one target folder:
#   cargo build --manifest-path crates/bhram-privnet/Cargo.toml \
#     --target-dir target --features own-network --bin bhram-route --example own-tor
#   cargo test -p bhram-node --features own-network --test route --no-run
# Needs Linux and the package "tor". Takes about five minutes.
set -eu
root=$(cd "$(dirname "$0")/../../.." && pwd)
export BHRAM_OWN_TOR="${CARGO_TARGET_DIR:-$root/target}/debug/examples/own-tor"
cd "$root"
exec sh crates/bhram-privnet/tests/own_network/enter.sh \
  cargo test --offline -p bhram-node --features own-network --test route -- --ignored --nocapture
