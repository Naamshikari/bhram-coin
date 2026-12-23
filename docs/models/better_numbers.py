# Numbers for docs/BETTER.md. Standard library only: python3 better_numbers.py
from itertools import product
from fractions import Fraction as F
from math import log, log2, ceil

print("1. A payee checks the proof, members check only the slip. One member's line, 10,000 members, two notes per payment")
SLIP = 2*(32 + 592 + 24 + 32) + 32      # note number, one-time hash signature, position, path to one of 4 keys (2 x 16 B), payment id
PROOF, OVER = 293_000, 1.35             # both proof halves; passing on
for line in (20, 50, 100):
    for name, votes in (("hash votes, 20 a second", 8.5+1.8), ("ML-DSA votes, 5 a second", 20/4+1.8)):
        left = line - votes
        old, new = left*1e6/8/OVER/(PROOF+SLIP), left*1e6/8/OVER/SLIP
        print(f"   {line:3} Mbit/s, {name:26}: left {left:5.1f}; every member reads the proof {old:6.1f}/s; only slips {new:7.0f}/s; factor {new/old:.0f}")
print("   provers in the background at 4.4 core-seconds a payment (branch beyond, section 8):")
for n, c in ((7, 2), (100, 2), (1000, 2), (10_000, 1)): print(f"   {n:6} members giving {c} core(s): {n*c/4.4:7.0f} payments/s kept up with")
print(f"   what one prover's group of 1/k must download: at 800/s, {800*PROOF*8/1e6:.0f} Mbit/s in all, shared by the provers")

print("2. Pocket: cap c a member signs per cover D, if payees accept weight w (crooked b = 1/3)")
b = F(1, 3)
for w in (F(2,3), F(3,5), F(11,20), F(1,2), F(9,20), F(2,5)):
    print(f"   payee needs {float(w):.2f} of the weight: may be silent {float(1-w):.2f}; spendable share of the cover {float((w-b)/(1-b)):.3f}")
print("   brute force, 6 equal members, 1 crooked, payments of 1 or 2, each member signs at most c:")
for need in (2, 3, 4):
    worst = 0
    c = 2
    # up to 4 payments; honest members choose any set of payments with sum <= c; crooks sign all
    for am in product((0, 1, 2), repeat=4):
        sets = [s for s in range(16) if sum(am[i] for i in range(4) if s >> i & 1) <= c]
        seen = {(0, 0, 0, 0)}
        for _ in range(5): seen = {tuple(t[i] + (s >> i & 1) for i in range(4)) for t in seen for s in sets}
        worst = max(worst, max(sum(am[i] for i in range(4) if t[i] + 1 >= need) for t in seen))
    bound = F(c*5, need-1)
    print(f"   needs {need} of 6: worst total accepted {worst}, bound c(1-b)/(w-b) = {float(bound):.1f}"); assert worst <= bound
