#!/usr/bin/env python3
"""The balance swap on MODEL DATA. No market data is read or imitated.

Price model, hourly steps: two moods, calm and storm, switching at
random; in each a normal log step with the mood's yearly volatility;
plus rare jumps (a Poisson count, normal log size, mean below zero). The
drift is set so that the mean price never changes: the model promises
neither a rise nor a fall. The numbers below are choices, not fits.

  python3 swap_model.py            all tables (about a minute)
  python3 swap_model.py --check    only the exact arithmetic
"""
import sys
import numpy as np

HOURS = 24 * 365
SCALE = 1_000_000
COINS = {
    # yearly volatility calm and storm; mean days in each mood;
    # jumps per year, mean and spread of their log size
    "older coin": dict(calm=0.55, storm=1.40, days=(60, 10), jumps=6, mean=-0.05, spread=0.10),
    "young coin": dict(calm=1.10, storm=2.80, days=(40, 12), jumps=15, mean=-0.08, spread=0.18),
}


def paths(coin, days, n, seed):
    """n price paths that start at 1, hour by hour, with the start."""
    c, rng = COINS[coin], np.random.default_rng(seed)
    calm, storm = (1 / (24 * d) for d in c["days"])  # chance to leave a mood
    mood = rng.random(n) < calm / (calm + storm)
    pull = np.exp(c["mean"] + c["spread"] ** 2 / 2) - 1
    out = np.zeros((n, 24 * days + 1), dtype=np.float32)
    x = np.zeros(n)
    for t in range(1, out.shape[1]):
        s = np.where(mood, c["storm"], c["calm"]) / np.sqrt(HOURS)
        k = rng.poisson(c["jumps"] / HOURS, n)
        x += s * rng.standard_normal(n) - s * s / 2
        x += k * c["mean"] + np.sqrt(k) * c["spread"] * rng.standard_normal(n)
        x -= c["jumps"] / HOURS * pull
        out[:, t] = x
        mood ^= rng.random(n) < np.where(mood, storm, calm)
    return np.exp(out)


def claim(owed, price, pot):
    """The contract's own arithmetic, in whole numbers."""
    if owed * SCALE >= price * pot:
        return pot
    return owed * SCALE // price


def median(said):
    """The contract's own search for the middle word, 0 is silence."""
    def ranked(k):
        found = 0
        for p in said:
            if p > 0:
                below = sum(1 for q in said if 0 < q < p)
                same = sum(1 for q in said if q == p)
                if below <= k < below + same:
                    found = p
        return found
    n = sum(1 for p in said if p > 0)
    low, high = ranked((n - 1) // 2), ranked(n // 2)
    return low + (high - low) // 2


def check():
    rng = np.random.default_rng(1)
    for _ in range(50_000):
        owed, price, pot = (int(2 ** rng.uniform(0, 50)) for _ in range(3))
        got = claim(owed, price, pot)
        assert 0 <= got <= pot
        # Whole to one unit, or everything; and never more than owed.
        assert got == pot or (got + 1) * price > owed * SCALE
        assert got * price <= owed * SCALE
    for _ in range(50_000):
        n = int(rng.integers(1, 6))
        said = [int(v) for v in rng.integers(1, 9, n)] + [0] * (5 - n)
        rng.shuffle(said)
        words = sorted(p for p in said if p)
        a, b = words[(n - 1) // 2], words[n // 2]
        assert median([int(v) for v in said]) == a + (b - a) // 2
        # Fewer than half of the speakers lie: the middle stays between
        # honest words.
        liars = (n - 1) // 2
        honest = [int(v) for v in rng.integers(100, 110, n - liars)]
        lies = [int(v) for v in rng.integers(1, 1000, liars)]
        assert min(honest) <= median(honest + lies + [0] * (5 - n)) <= max(honest)
    print("exact arithmetic: 100,000 random cases agree\n")


def table(head, rows):
    print("| " + " | ".join(head) + " |")
    print("|" + "---|" * len(head))
    for r in rows:
        print("| " + " | ".join(r) + " |")
    print()


def pc(x, digits=1):
    return f"{100 * x:.{digits}f} %"


def exact():
    """100 BHRAM at 2.00, so 200 owed; what each side has at the end."""
    print("### Exact numbers: 100 BHRAM at 2.00\n")
    rows = []
    for move in (-80, -50, -20, 0, 50, 100, 400):
        price = 2 * SCALE * (100 + move) // 100
        row = [f"{move:+d} %", f"{price / SCALE:.2f}"]
        for margin in (50, 100, 300):
            pot = (100 + margin) * SCALE
            mine = claim(200 * SCALE, price, pot)
            a, b = mine * price / SCALE**2, (pot - mine) * price / SCALE**2
            row.append(f"{mine / SCALE:.2f} = {a:.0f}")
            row.append(f"{(pot - mine) / SCALE:.2f} = {b:.0f} ({b / (2 * margin) - 1:+.0%})")
        rows.append(row)
    table(["Price moves", "to"] + [f"{s}, margin {m}" for m in (50, 100, 300) for s in ("steady", "swing")], rows)


def model(n=20_000):
    for coin in COINS:
        p = paths(coin, 90, n, 7)
        print(f"### MODEL DATA, {coin}: {n} paths\n")
        end = {d: p[:, 24 * d] for d in (7, 30, 90)}
        table(["", "7 days", "30 days", "90 days"],
              [[f"price below {pc(1 - f, 0)} of the start"] + [pc((end[d] < 1 - f).mean(), 2) for d in end]
               for f in (0.2, 0.5, 0.8)])
        # The price counts as of the end, the coins may come a day later.
        late = p[:, 24 * 8] / end[7]
        print(f"- Paid a day after the end: worth less than 95 % in {pc((late < 0.95).mean())} of cases, less than 90 % in {pc((late < 0.9).mean())}, less than 80 % in {pc((late < 0.8).mean(), 2)}\n")
        rows = []
        for m in (0.25, 0.5, 1, 2, 3):
            k = 1 / (1 + m)
            for d in end:
                e = end[d]
                got = np.minimum(1, (1 + m) * e)
                swing = np.maximum(0, (1 + m) * e - 1)
                bad = got < 1
                worst = np.sort(got)[: n // 100].mean()
                # Leave early: the first hour below k * 1.15, priced an hour later.
                q = p[:, : 24 * d + 1]
                hit = q[:, :-1] < k * 1.15
                first = np.where(hit.any(1), hit.argmax(1) + 1, 24 * d)
                early = np.minimum(1, (1 + m) * q[np.arange(n), first])
                rows.append([f"{m:g}", pc(1 - k), str(d), pc(bad.mean(), 2), pc(1 - got[bad].mean()) if bad.any() else "-",
                             pc(1 - worst), pc((1 - got).mean(), 2), pc((early < 1).mean(), 2), pc((1 - early).mean(), 2),
                             pc((swing < m).mean(), 0), pc(np.median(swing) / m - 1, 0)])
        table(["Margin per coin", "Safe fall", "Days", "Not whole", "then short by", "worst 1 % short by", "mean short = fair price of the risk",
               "not whole, leaving early", "mean short, leaving early", "swing side loses money", "its median result"], rows)

        # A year of weekly renewals, each with fresh margin.
        for m in (0.5, 1, 3):
            bad = (end[7] * (1 + m) < 1).mean()
            print(f"- 52 weekly swaps with margin {m:g}: not whole at least once in {pc(1 - (1 - bad) ** 52)} of years (weeks taken as independent)")
        print()

        # What a standing offer costs: the steady side uses it only when
        # the true price is above it.
        rows = []
        step = p[:, 1:] / p[:, :-1]
        day = p[:, 24::24] / p[:, :-24:24]
        for w in (0.0, 0.01, 0.02, 0.05):
            rows.append([pc(w, 0)] + [pc(np.maximum(0, s / (1 + w) - 1).mean(), 3) for s in (step, day)])
        table(["Offer above the true price by", "loss per renewal, 1 hour", "loss per renewal, 1 day"], rows)


if __name__ == "__main__":
    check()
    exact()
    if "--check" not in sys.argv:
        model()
