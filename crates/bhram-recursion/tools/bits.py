"""Soundness bits of each round of the unique-decoding shapes, computed by us from the parameters.

Source of the round densities: Theorem A of note 000012, notes/short-proofs/self-verifying-proof-coding.md
(levels with a clear last row), with Fact M taken from Theorem 4.1 of Ben-Sasson, Carmon, Ishai, Kopparty
and Saraf (ePrint 2020/654) through Lemmas 2 and 5 there: E = s * n for s rows. Unique decoding means
J_l = 1 at every level, so the sample rounds have no bad challenge. Challenges lie in a field of q = 2^192.

Not counted here: the front's rounds before its folds (degree below 2^13 + 2^(3(b-5)) over q, far above
150 bits), the fold of accumulators (191 bad challenges of 2^192), the hash (random-oracle model), and the
recursion (an assumption). Run: python3 bits.py
"""
from math import ceil, log2

Q = 192  # log2 of the challenge field

# radius "unique": (b, R, k, levels (kappa, d, t, g)), Appendix A of the coding page
SHAPES = {
    "Pool": (14, 52, 405, [(6, 11, 145, 21), (4, 9, 122, 19), (3, 5, 131, 19)]),
    "Seal": (13, 50, 401, [(6, 12, 118, 23), (3, 9, 119, 22), (3, 5, 130, 20)]),
    "Big": (17, 106, 424, [(7, 11, 239, 20), (5, 9, 131, 20), (4, 5, 132, 19)]),
    "Mid": (14, 106, 384, [(7, 10, 148, 17), (4, 7, 135, 14), (2, 4, 151, 14)]),
}


def log2_sum(*terms):
    m = max(terms)
    return m + log2(sum(2 ** (t - m) for t in terms))


def shape_rounds(name, with_rows_factor):
    b, R, k, levels = SHAPES[name]
    J = len(levels) - 1
    ks = [0] * (J + 1)
    ks[J] = k
    for l in range(J - 1, -1, -1):
        ks[l] = (2 ** levels[l + 1][0]) * ks[l + 1]
    rounds = []
    m = b + 8
    for l, (kappa, d, t, g) in enumerate(levels):
        n, kl = t * 2 ** d, ks[l]
        m -= kappa
        assert m >= 0 and (l < J or kl <= 2 ** m), (name, l)
        a = ceil((n + kl) / 2)
        assert 2 * a >= n + kl, "unique decoding needs 2a >= n + D + 1"
        for i in range(kappa):
            s = 2 ** (kappa - 1 - i) if with_rows_factor else 1
            rounds.append((f"{name} level {l} fold {i}", log2(s * n + 2) - Q))
        test = log2_sum(t * log2((a - 1) / n), log2(t + 1) - Q) - g
        rounds.append((f"{name} test {l} (n {n}, k {kl}, a {a}, t {t}, g {g})", test))
    for i in range(m):
        rounds.append((f"{name} P sum round {i}", 1 - Q))
    return rounds


if __name__ == "__main__":
    for factor in (True, False):
        print("with the factor of rows (Lemma 2, first half)" if factor else "without it (Jo; DKT Lemma 7.6)")
        for name in SHAPES:
            r = shape_rounds(name, factor)
            worst = min(r, key=lambda x: -x[1])
            total = log2_sum(*[x[1] for x in r])
            print(f"  {name}: weakest round {-worst[1]:.2f} bits ({worst[0]}), all rounds together {-total:.2f}")
    print("tests:")
    for name in SHAPES:
        for label, d in shape_rounds(name, True):
            if "test" in label:
                print(f"  {label}: {-d:.2f}")
