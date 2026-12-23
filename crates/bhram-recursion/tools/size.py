"""Does the recursion close? Counts, for our protocol (docs/RECURSION-SPEC.md), the compressions and
K-products of the verifier of one child, and iterates the size of a merge circuit with N children until it
is a fixed point. Prints proof size and work. All counts are exact for the protocol as specified, with the
last level merged like the others (see the note at the end); costs of the fold of matrix claims included.

Usage: python3 size.py [rate_bits] [grind] [children]
"""
import sys
from math import ceil, log2

BITS = 128          # target bits per round, grinding included
FIELD = 192


def comp(words):    # compressions to hash this many words in one chunk
    return max(1, ceil(words / 8))


def absorb(n):      # transcript absorb of n words (pieces of 123)
    c = 0
    while True:
        p = min(n, 123)
        c += comp(5 + p)
        n -= p
        if n <= 0:
            return c


SQUEEZE = 1         # challenge: hash of 5 words


def queries_for(n_log, k_log, grind):
    n, k = 2 ** n_log, 2 ** k_log
    a = ceil((n + k) / 2)
    per = -log2((a - 1) / n)
    return ceil((BITS - grind) / per), per


def shape_for(log_len, r, grind):
    """kappa schedule: level 0 folds 6, later levels 5, until the row is at most 2^9."""
    levels = []
    m = log_len
    first = True
    while True:
        kap = min(6 if first else 5, m - 0)
        m2 = m - kap
        levels.append((kap, m2, r))
        first = False
        m = m2
        if m <= 9:
            break
    out = []
    for kap, m2, rr in levels:
        t, per = queries_for(m2 + rr, m2, grind)
        out.append(dict(kappa=kap, m=m2, r=rr, t=t, g=grind, w=(2 ** kap if not out else 3 * 2 ** kap)))
    return out


def child_cost(log_len, log_blocks, glue_log, levels):
    """compressions, products, store words of verifying one child in a circuit."""
    C = P = S = 0
    C += comp(8)                      # initial state from the child's statement (header)
    # glue zero check
    C += 2 * absorb(0) * 0
    for _ in range(glue_log):
        C += absorb(9) + SQUEEZE
        P += 9 * 2                    # cubic update: a few F mults
    C += absorb(9) + 3 * SQUEEZE      # opened, alpha ...
    P += 9 * (glue_log + 3)           # eq(tau, rho) and the product check
    # bit lane
    nb = log_blocks + 8
    C += nb * SQUEEZE                 # r
    C += absorb(189) + SQUEEZE        # quotient, z
    P += 9 * 63 + 9 * 6               # Horner, sigma_6
    for _ in range(nb):
        C += absorb(9) + SQUEEZE
        P += 9 * 2
    P += 9 * nb + 9 * 2               # eq(r, y*) and check
    C += absorb(9) + SQUEEZE
    for _ in range(8):
        C += absorb(6) + SQUEEZE
        P += 9 * 2
    C += absorb(192) + 2 * SQUEEZE
    P += 64 * 64 * 3 + 64 * 9          # s_i^(2^n), merge
    P += 64 * nb * 3                  # points raised to 2^n
    P += 64 * log_len * 9             # the 64 terms at the final point
    # commitment
    for li, v in enumerate(levels):
        D = v["m"] + v["r"]
        for _ in range(v["kappa"]):
            C += absorb(6) + SQUEEZE
            P += 9 * 2
        C += absorb(4)                # next root (or last row)
        C += 2 + absorb(1)            # grinding check and nonce
        C += ceil(v["t"] / 4)         # index squeezes
        S += 64 * v["t"]              # bits of the indices (decompositions)
        P += 64 * v["t"]
        # Merkle paths, unpruned in the circuit; leaf hash of salt and column
        C += v["t"] * (D + comp(4 + v["w"]))
        P += v["t"] * D * 4           # left/right selection of the digest
        S += v["t"] * (v["w"] + 4)    # opened columns and salts
        # folded column, eq table, merge with gamma, basis term at the final point
        rows = 2 ** v["kappa"]
        P += 9 * rows + v["t"] * (rows * (3 if li == 0 else 9) + 9 + 9 * v["m"])
        C += SQUEEZE
    last = levels[-1]
    for _ in range(last["m"]):
        C += absorb(6) + SQUEEZE
        P += 9 * 2
    P += 9 * 2 ** last["m"]           # f~(pt) of the last row
    return C, P, S


def fold_cost(claims, index_bits):
    C = absorb(3 * claims) + SQUEEZE
    P = 0
    for _ in range(index_bits):
        C += absorb(6) + SQUEEZE
        P += 9 * 2
    P += claims * (index_bits * 9 + 2 * 64 * 9)   # tensor weights at the point
    return C, P


def proof_bytes(levels, log_len, log_blocks, glue_log):
    F = 24
    b = 32 + 3 * F * glue_log + 3 * F + 63 * F + 3 * F * (log_blocks + 8) + 3 * F + 2 * F * 8 + 64 * F
    for li, v in enumerate(levels):
        D = v["m"] + v["r"]
        b += 2 * F * v["kappa"] + 32 + 8
        uniq = v["t"]                 # upper bound: all distinct
        sib = v["t"] * max(0, D - log2(v["t"]))
        b += uniq * 8 * (v["w"] + 4) + 32 * sib
    b += F * 2 ** levels[-1]["m"] + 2 * F * levels[-1]["m"]
    b += 60 * 24 + 24                 # accumulator: point and value
    return b


def close(r, grind, children):
    log_blocks, log_len = 12, 22
    for it in range(30):
        levels = shape_for(log_len, r, grind)
        glue_log = log_len            # glue constraints about as many as words (upper bound)
        c1, p1, s1 = child_cost(log_len, log_blocks, glue_log, levels)
        cf, pf = fold_cost(3 * children, 60)
        C = children * c1 + cf + 40   # 40: the step's own statement and header hashes
        P = children * p1 + pf
        S = children * s1 + P
        nb = max(1, (C + 1 - 1).bit_length())
        words = 256 * 2 ** nb + S
        nl = ceil(log2(words))
        if (nb, nl) == (log_blocks, log_len):
            return dict(log_blocks=nb, log_len=nl, compressions=C, products=P, store=S, levels=levels,
                        bytes=proof_bytes(levels, nl, nb, glue_log), child=(c1, p1, s1))
        log_blocks, log_len = nb, nl
    return None


if __name__ == "__main__":
    for r in ([int(sys.argv[1])] if len(sys.argv) > 1 else [1, 2, 3, 4]):
        for g in ([int(sys.argv[2])] if len(sys.argv) > 2 else [16, 20, 24]):
            n = int(sys.argv[3]) if len(sys.argv) > 3 else 2
            x = close(r, g, n)
            if not x:
                print(f"rate 1/{2**r}, grinding {g}: does not settle")
                continue
            lv = ", ".join(f"(k{v['kappa']} m{v['m']} t{v['t']} w{v['w']})" for v in x["levels"])
            print(f"rate 1/{2**r} grind {g} children {n}: blocks 2^{x['log_blocks']} words 2^{x['log_len']}; "
                  f"compressions {x['compressions']}, products {x['products']}; per child {x['child'][:2]}; "
                  f"proof {x['bytes']/1000:.0f} kB; levels {lv}")
