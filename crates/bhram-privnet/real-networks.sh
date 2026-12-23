#!/bin/sh
# Tries BHRAM's Tor and Nym on the real networks, on Linux or macOS. See
# real-networks.ps1 for Windows and for what it needs.
cd "$(dirname "$0")" || exit 1
cargo build --locked --release --bin bhram-route || exit 1
exe="${CARGO_TARGET_DIR:-target}/release/bhram-route"
{ ls -l "$exe"; date -u; "$exe" check; } 2>&1 | tee real-networks.txt
grep -q '^tor: WORKS' real-networks.txt && grep -q '^nym: WORKS' real-networks.txt
