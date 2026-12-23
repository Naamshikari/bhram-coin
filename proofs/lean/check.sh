#!/bin/sh
# Checks every proof from nothing. Needs Lean 4.20.0 (`lake` in PATH). Under a minute; about 2 GB of memory.
set -eu
cd "$(dirname "$0")"
rm -rf .lake/build
lake build
out=$(lake env lean Check.lean)
echo "$out"
if echo "$out" | grep -q sorryAx; then echo "GAP FOUND"; exit 1; fi
[ "$(echo "$out" | grep -c "depends on axioms")" = 11 ] || { echo "a result is missing"; exit 1; }
if echo "$out" | grep "depends on axioms" | sed 's/.*\[//; s/\]//; s/, /\n/g' | grep -vxE 'propext|Classical.choice|Quot.sound'; then echo "FOREIGN AXIOM"; exit 1; fi
echo "ALL PROOFS CHECKED"
