#!/bin/sh
# Checks every proof from nothing. Needs Lean 4.20.0 (`lake` in PATH). Under a minute; about 2 GB of memory.
set -eu
cd "$(dirname "$0")"
rm -rf .lake/build
lake build
out=$(lake env lean Check.lean | tr "\n" " " | sed "s/ 'Vote/\n'Vote/g"; echo)
echo "$out"
if echo "$out" | grep -q sorryAx; then echo "GAP FOUND"; exit 1; fi
[ "$(echo "$out" | grep -cE "depends on axioms|does not depend on any axioms")" = 55 ] || { echo "a result is missing"; exit 1; }
if echo "$out" | grep "depends on axioms" | sed 's/.*\[//; s/\]//; s/, */\n/g; s/ *$//' | grep -vxE 'propext|Classical.choice|Quot.sound'; then echo "FOREIGN AXIOM"; exit 1; fi
v=../../crates/bhram-vote/vectors/lean.txt
lake env lean --run Vectors.lean 300 | cmp - "$v" || { echo "the vectors in the crate are not those of the model"; exit 1; }
echo "ALL PROOFS CHECKED"
