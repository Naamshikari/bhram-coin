#!/bin/bash
# The long tests, on a computer of one's own. Nothing on GitHub can start it.
#   bash packaging/heavy-tests.sh [minutes for the simulator] [first seed]
# Results are in results/. Windows: run it in Git Bash.
set -uo pipefail
cd "$(dirname "$0")/.."
minutes=${1:-30}; seed=${2:-$(( $(date +%s) * 1000 ))}; mkdir -p results; bad=0
[[ $minutes =~ ^[0-9]{1,3}$ && $seed =~ ^[0-9]{1,18}$ ]] || { echo "minutes and seed are numbers"; exit 2; }
for c in core script ledger consensus sim zones offline private wallet; do
  [ -f "crates/bhram-$c/Cargo.toml" ] || { echo "NOT TESTED, not on this branch: bhram-$c" | tee -a results/summary.txt; continue; }
  more=(); [ "$c" = private ] && more=(--features ledger)
  cargo test --locked --release -p "bhram-$c" "${more[@]}" -- --test-threads 2 > "results/$c.txt" 2>&1 || bad=1
  { echo "bhram-$c"; grep -hE "^test result|FAILED" "results/$c.txt"; } | tee -a results/summary.txt
done
cargo build --locked --release -p bhram-sim || exit 1
sim=target/release/bhram-sim; end=$(( $(date +%s) + minutes * 60 )); next=$seed
while [ "$(date +%s)" -lt "$end" ]; do
  "$sim" "$next" 25 >> results/simulator.txt 2>&1 || { echo "FAILED: seeds $next to $(( next + 24 ))" | tee -a results/summary.txt; bad=1; break; }
  next=$(( next + 25 ))
done
echo "simulator: seeds $seed to $(( next - 1 ))" | tee -a results/summary.txt
exit $bad
