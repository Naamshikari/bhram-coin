"""Second count, with the note's structure where it is better (docs/FOLD-STAGE2.md, "Where the factor
comes from"): queries one per stratum, Merkle nodes that swap by a control bit inside the block (no glue),
glue sums of eight products, index bits only as far as the path needs plus the rest of the word, levels
folding 6, 4, 3 rows. Prints the fixed point of a merge of two.

python3 size2.py [inverse rate of level 0] [grind]
"""
import sys
from math import ceil, log2

BITS, G = 128, int(sys.argv[2]) if len(sys.argv) > 2 else 20
INV = float(sys.argv[1]) if len(sys.argv) > 1 else 6.0


def comp(w):
    return max(1, ceil(w / 8))


def absorb(n):
    c = 0
    while True:
        p = min(n, 123)
        c += comp(5 + p)
        n -= p
        if n <= 0:
            return c


def level(m, kappa, first, inv):
    k = 2 ** m
    n_target = k * inv
    # per-query bits at this rate, then strata of 2^d with t * 2^d >= n_target
    a_frac = (1 + 1 / inv) / 2
    t = ceil((BITS - G) / -log2(a_frac))
    d = max(0, ceil(log2(n_target / t)))
    n = t * 2 ** d
    a = ceil((n + k) / 2)
    bits = t * -log2((a - 1) / n) + G
    while bits < BITS:
        t += 1
        n = t * 2 ** d
        a = ceil((n + k) / 2)
        bits = t * -log2((a - 1) / n) + G
    w = 2 ** kappa if first else 3 * 2 ** kappa
    return dict(m=m, kappa=kappa, t=t, d=d, n=n, w=w, bits=bits)


def shape(log_len, inv):
    sched = [int(x) for x in (sys.argv[3] if len(sys.argv) > 3 else "6,5,4,3").split(",")]
    out, m, i = [], log_len, 0
    while True:
        kap = sched[min(i, len(sched) - 1)]
        m -= kap
        out.append(level(m, kap, i == 0, inv))
        i += 1
        if m <= 9:
            return out


def child(log_len, nb, glue_log, lv):
    C = P = 0
    C += comp(8) + glue_log * (absorb(9) + 1) + absorb(9) + 3
    P += 3 * (glue_log + 4)
    C += (nb + 8) + absorb(189) + 1 + (nb + 8) * (absorb(9) + 1) + absorb(9) + 1 + 8 * (absorb(6) + 1) + absorb(192) + 2
    P += 3 * 63 + 3 * 6 + 3 * (nb + 8) + 64 * 64 * 3 + 64 * 3 + 64 * (nb + 8) * 3 + 64 * log_len * 3
    for i, v in enumerate(lv):
        C += v["kappa"] * (absorb(6) + 1) + absorb(4) + 2 + absorb(1) + ceil(v["t"] / 4) + 1
        # one query per stratum: path inside the stratum, leaf, and the tree over the t strata
        C += v["t"] * (v["d"] + comp(4 + v["w"])) + (v["t"] - 1)
        P += v["t"] * 64                         # bits of each index word (bit * bit = bit, no new word but the bit)
        rows = 2 ** v["kappa"]
        P += 3 * rows + v["t"] * (ceil(rows * (1 if i == 0 else 3) / 8) * 3 + 3 + 3 * v["m"])
        # opened columns are the message words of their leaf blocks: no stored copy
    last = lv[-1]
    C += last["m"] * (absorb(6) + 1)
    P += 3 * ceil(2 ** last["m"] / 8)
    return C, P


def fold(claims, bits=60):
    return absorb(3 * claims) + 1 + bits * (absorb(6) + 1), claims * (bits * 3 + 2 * 64 * 3)


def run():
    nb, L = 13, 22
    for _ in range(40):
        lv = shape(L, INV)
        c1, p1 = child(L, nb, L, lv)
        cf, pf = fold(6)
        C, P = 2 * c1 + cf + 40, 2 * p1 + pf
        # the hash region is the table without its last 2^-k part, which holds the glue words
        L2 = 8 + max(1, C.bit_length())
        while True:
            k = 1
            while k < 8 and 2 ** (L2 - k) >= P:
                k += 1
            k -= 1
            if k >= 1 and 2 ** (L2 - 8) * (1 - 2 ** -k) >= C and 2 ** (L2 - k) >= P:
                break
            L2 += 1
        nb2 = L2 - 8
        if (nb2, L2) == (nb, L):
            F = 24
            b = 32 + 3 * F * L + 70 * F + 3 * F * (nb + 8) + 2 * F * 8 + 64 * F
            for v in lv:
                b += 2 * F * v["kappa"] + 40 + v["t"] * 8 * (v["w"] + 4) + 32 * v["t"] * v["d"] + 32 * 0
            b += F * 2 ** lv[-1]["m"] + 2 * F * lv[-1]["m"] + 61 * F
            enc = sum(2 ** v["kappa"] * v["n"] * (1 if i == 0 else 3) for i, v in enumerate(lv))
            return nb, L, C, P, c1, lv, b, enc
        nb, L = nb2, L2


nb, L, C, P, c1, lv, b, enc = run()
print(f"inverse rate {INV}, grinding {G}: words 2^{L} (blocks 2^{nb}, the last part glue); compressions {C} (per child {c1}), glue words {P}")
for v in lv:
    print(f"  level: fold {v['kappa']}, row 2^{v['m']}, {v['t']} strata of 2^{v['d']} (n {v['n']}), column {v['w']} words, {v['bits']:.1f} bits")
print(f"  merged proof about {b/1000:.0f} kB; encoded elements {enc/1e6:.1f} M")
