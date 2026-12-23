# Traffic of the vote, docs/TRAFFIC.md. Standard library only: python3 traffic.py. Arithmetic, not a measured network.
from math import log2, ceil
OVER = 1.35                                   # passing on in coded pieces
SIG = 1 + 64 + 3309                           # vote signature: Ed25519 + ML-DSA-65
VOTE = 113 + SIG
STREAMS = 20                                  # packers that wallets prefer in one epoch
HEADS = 40 * STREAMS                          # place and count of every stream that grew
REGION, COUNTERS = 32, 3
PATH = 32 * (5 + 18)                          # stream among the heads, payment in the stream
BITS = 256 + 32 * 9                           # chunk of the exception bits and its path
OPEN = VOTE + 68 + PATH + BITS                # one opened vote for one payment
mb = lambda bytes_, seconds: bytes_ * 8 / 1e6 / seconds

def fixed(n, rate, rows=None):
    own = COUNTERS * mb(VOTE + HEADS, 1 / rate)                 # my votes to my three counters
    duty = mb(min(n, REGION) * (VOTE + HEADS), 1 / rate)        # what comes in while I am a counter
    k = n if n <= 100 else ceil(128 / log2(1.5 * .9))           # certificate for all members: all votes, or public dice
    every = 5 if n <= 1000 else 10
    cert = mb(k * (VOTE + HEADS), every) * OVER
    rep = mb(n * (VOTE + HEADS), 600) * OVER                    # reports, once an epoch
    block = {7: 5, 100: 5, 1000: 60, 10_000: 600}[n]            # seconds between blocks; every member signs twice
    blk = mb(2 * n * VOTE, block) * OVER
    return own, duty, cert, rep, blk

def count(n): return (ceil(2 * n / 3) if n <= 100 else min(ceil(2 * n / 3), ceil(60 / log2(1.5 * .9)))) * OPEN
SLIPS = [("private, half one: all read the proof", 1355 + 293_000), ("private, half two: slip only", 1355), ("public, today's signatures", 7_350 + 300)]
print(f"one opened vote {OPEN} B; a payee's count: " + ", ".join(f"{n}: {count(n)/1e3:.0f} KB" for n in (7, 100, 1000, 10_000)))
for n in (7, 100, 1000, 10_000):
    f = fixed(n, 5); print(f"{n:6} members, fixed Mbit/s: own votes {f[0]:.2f}, while counting {f[1]:.2f}, certificate {f[2]:.2f}, reports {f[3]:.2f}, blocks {f[4]:.2f} = {sum(f):.1f}")
for name, size in SLIPS:
    print(name)
    for line in (20, 50, 100):
        out = []
        for n in (100, 1000, 10_000):
            left = .8 * line - sum(fixed(n, 5))                 # a fifth of the line stays free
            per = (size + 40) * 8 * OVER / 1e6 + count(n) * 8 / 1e6 / n   # slip to everybody; my share of serving payees
            out.append(f"{n}: {left/per:7.1f}/s")
        print(f"   {line:3} Mbit/s  " + "  ".join(out))
print("as the rules stood (all votes to all, 5 a second, whole count sent to 3 members who pass it to all)")
for n in (100, 1000):
    raw = n * 5 * (VOTE + 68 * n) * 8 / 1e6
    raw1 = n * (VOTE + 68 * n) * 8 / 1e6
    whole = ceil(2*n/3) * OPEN
    print(f"   {n} members: votes alone {raw:.0f} Mbit/s at five a second, {raw1:.0f} at one; count {whole/1e6:.2f} MB a payment = {whole*8/1e6*OVER:.1f} Mbit to every member, so {20*.8/(whole*8/1e6*OVER):.1f} payments/s at most on 20 Mbit/s even with free votes")
