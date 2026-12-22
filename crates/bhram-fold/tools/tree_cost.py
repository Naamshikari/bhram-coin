#!/usr/bin/env python3
"""Cost of one fold-tree node: a proof that checks `k` child proofs of the
same kind, as a function of the hash and of the outer proof's settings.

An estimate, not a measurement. What is counted (per child):
  - Merkle paths: 4 input trees (fixed, main, LogUp, quotient) and one tree
    per FRI round, one path per query, minus the levels a cap removes;
    one extra node per table height injected below the top (6 tables).
  - Leaves: every opened row hashed (563 base elements per query over the
    four input trees; 5 * 2^arity per FRI round).
  - Transcript: commitments, caps, values at the random point, the final
    polynomial, the challenges.
  - Arithmetic (only where it is not dwarfed): one Run row per opened column
    per query, FRI folding gates, one Split per query and round, the
    constraints at the random point.
Prover memory and time are scaled from the measured run on the Ryzen 5
4600H (22 Dec 2026): a record of 1 payment, 2^17 BLAKE3 rows at rate 1/4,
peak 1.2 GB, 8.3 s CPU, 3.6 s wall on 4 threads. Memory and time are taken
to grow with committed cells (each table padded to a power of two) times
the blowup.

Strength: the bound of 2020 (BCIKS20, Thm 8.3), the same arithmetic as
system::security_2020, with the folding term for arity 2^a.
"""
import math, sys

FIELD = 5 * math.log2(0x78000001)
# Tables of the outer circuit: main and fixed widths (tables.rs, blake.rs).
MAIN = [331, 20, 10, 12, 4, 2]
FIXED = [5, 13, 10, 6, 6, 4]
LOGUP_EXT = 16          # extension columns of the LogUp traces, all tables
QUOT_EXT = 12           # 6 tables x 2 quotient chunks (degree 3)
BATCHED = 1100          # batched openings (system::batched_openings, about)
OPENED = sum(MAIN) + sum(FIXED) + 5 * LOGUP_EXT + 5 * QUOT_EXT   # 563
AT_Z = 5 * (2 * (sum(MAIN) + sum(FIXED)) + 2 * LOGUP_EXT + QUOT_EXT)  # words
CONSTRAINT_GATES = 6000  # the six tables' constraints at the random point

# Cells of one hash, in the circuit, and how much it takes in.
HASHES = {
    # 32 rows x (331 main + 5 fixed + 2 extension LogUp columns)
    "blake3": dict(cells=32 * 346, rate=16, node=1, rows=32),
    # one row: Poseidon2 BabyBear width 16 (299 columns), 24 wire pins with
    # number and count (48 fixed), about 13 LogUp extension columns
    "poseidon2": dict(cells=299 + 48 + 65, rate=8, node=1, rows=1),
}
RUN_CELLS = 12 + 6 + 10
GATE_CELLS = 20 + 13 + 20
SPLIT_CELLS = 32 * (4 + 6 + 10)
FINAL_LOG = 5

# Calibration: count 1, BLAKE3, b = 2: 129,152 used BLAKE3 rows in 2^17,
# the other tables about 15% more cells.
CAL_CELLS = (1 << 17) * 346 * 1.15
CAL_LDE = CAL_CELLS * 4
CAL_GB, CAL_CPU, CAL_WALL = 1.2, 8.3, 3.6


def bits2020(b, q, H, a, gb=20, gc=12, gq=24):
    rounds = math.ceil(max(H - FINAL_LOG, 0) / a)
    best = (0, 0, 0, 0)
    d = H + b
    for m in range(1, 64):
        gap = FIELD - (7 * math.log2(m + .5) - math.log2(3) + 1.5 * b + 2 * d)
        batch = gap - math.log2(BATCHED) + gb
        fold = gap - math.log2(2 ** a - 1) + gc
        query = q * -(math.log2(1 + 1 / (2 * m)) - b / 2) + gq
        tot = -math.log2(2 ** -batch + rounds * 2 ** -fold + 2 ** -query)
        if tot > best[0]:
            best = (tot, batch, fold, query)
    return best


def leaf(h, n):
    blocks = math.ceil(n / h["rate"])
    if h is HASHES["blake3"]:
        blocks += max(math.ceil(4 * n / 1024) - 1, 0)   # chunk parents
    return blocks


def child_cost(hash_name, b, q, H, a, c):
    """Hashes and other cells to check one child of height 2^H."""
    h = HASHES[hash_name]
    top = H + b
    rounds = math.ceil(max(H - FINAL_LOG, 0) / a)
    paths = 4 * (max(top - c, 0) + 5)
    leaves = leaf(h, OPENED)
    fri = 0
    log = top
    for _ in range(rounds):
        fri += leaf(h, 5 * 2 ** a) + max(log - a - c, 0)
        log -= a
    per_query = paths + leaves + fri
    trees = 4 + rounds
    transcript = (AT_Z + trees * 8 * 2 ** c + 5 * 2 ** FINAL_LOG) / h["rate"] + q / 8 + 40
    hashes = q * per_query + transcript
    other = (q * OPENED * RUN_CELLS + q * rounds * 3 * 2 ** a * GATE_CELLS
             + q * (1 + rounds) * SPLIT_CELLS + CONSTRAINT_GATES * GATE_CELLS)
    return hashes, other


def node(hash_name, b, q, a, c, k, extra_hashes=0):
    """Fixed point: a node of height 2^H checks k children of height 2^H."""
    h = HASHES[hash_name]
    H = 17
    for _ in range(20):
        hashes, other = child_cost(hash_name, b, q, H, a, c)
        hashes = k * hashes + extra_hashes
        hash_rows = hashes * h["rows"]
        new = max(math.ceil(math.log2(hash_rows)), 5)
        if new == H:
            break
        H = new
    cells = (1 << H) * h["cells"] / h["rows"] + k * other * 1.0
    lde = cells * 2 ** b
    gb = CAL_GB * lde / CAL_LDE
    cpu = CAL_CPU * lde / CAL_LDE
    return dict(H=H, hashes=hashes, fill=hash_rows / (1 << H), cells=cells, gb=gb,
                cpu=cpu, wall=cpu * CAL_WALL / CAL_CPU, bits=bits2020(b, q, H, a))


def min_queries(b, H, a, target=100.0):
    for q in range(8, 400):
        if bits2020(b, q, H, a)[0] >= target:
            return q
    return None


def sweep(hash_name, k, limit_gb=None, show=12):
    rows = []
    for b in range(1, 9):
        for a in (1, 2, 3, 4):
            for c in (0, 2, 4, 6, 8):
                H = 20
                q = None
                for _ in range(4):     # queries depend on H, H on queries
                    q = min_queries(b, H, a)
                    if q is None:
                        break
                    n = node(hash_name, b, q, a, c, k)
                    if n["H"] == H:
                        break
                    H = n["H"]
                if q is None:
                    continue
                n = node(hash_name, b, q, a, c, k)
                if n["bits"][0] < 100:
                    continue
                rows.append((n["gb"], b, q, a, c, n))
    rows.sort(key=lambda r: r[0])
    print(f"\n{hash_name}, {k} children per node: best settings by memory")
    print(" rate  q arity cap | node rows  hashes/node  full | cells    memory   CPU    wall(4t) | bits2020 (batch fold query)")
    for gbv, b, q, a, c, n in rows[:show]:
        bb = n["bits"]
        print(f" 1/{2**b:<3} {q:3} {2**a:4} {2**c:4} | 2^{n['H']:<2}  {n['hashes']:11,.0f}  {n['fill']:4.0%} |"
              f" {n['cells']/1e6:6.1f}M {n['gb']:6.1f} GB {n['cpu']:6.1f}s {n['wall']:6.1f}s |"
              f" {bb[0]:5.1f} ({bb[1]:.1f} {bb[2]:.1f} {bb[3]:.1f})")
    if limit_gb:
        ok = [r for r in rows if r[0] <= limit_gb]
        print(f" settings under {limit_gb} GB: {len(ok)}")
    return rows


if __name__ == "__main__":
    # Check against the measured outer settings: rate 1/4, 96 queries, 2^17.
    print("check: rate 1/4, 96 queries, arity 8, 2^17 rows: %.1f bits (system.rs gives 104.5)"
          % bits2020(2, 96, 17, 3)[0])
    h, o = child_cost("blake3", 2, 96, 17, 3, 0)
    print("check: BLAKE3 compressions to verify today's count-1 proof: %.0f (earlier estimate about 14,000)" % h)
    for k in (2, 1):
        sweep("blake3", k, limit_gb=3.4)
    for k in (2, 4):
        sweep("poseidon2", k, limit_gb=3.4, show=6)
