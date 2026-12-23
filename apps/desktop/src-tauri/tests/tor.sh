#!/bin/sh
# Runs src/tor_tests.rs in a network of its own (loopback only) with a real
# Tor network of our own in it. Needs Linux, the package "tor", and in the
# environment, each as a full path:
#   BHRAM_PROGRAM  the node, with bhram-route beside it, which was built
#                  with --features own-network
#   BHRAM_OWN_TOR  the example own-tor of crates/bhram-privnet
set -eu
cd "$(dirname "$0")/.."
exec sh ../../../crates/bhram-privnet/tests/own_network/enter.sh \
  cargo test --offline a_wallet_lives_behind_tor -- --ignored --nocapture
