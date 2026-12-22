# Numbers for docs/ROOT-CAUSE.md, round 2. Standard library only: python3 round2_numbers.py
from math import log, log2, exp, ceil, comb
Q = 2/3                                   # at most this much of the weight really signed, if a rival can also be counted
def kl(a, b): return (a*log(a/b) if a > 0 else 0) + ((1-a)*log((1-a)/(1-b)) if a < 1 else 0)   # nats
H = lambda x: -(x*log2(x) + (1-x)*log2(1-x))

print("1. Certificate with public dice, every page must be good: pages = 128 / log2(S/(2/3))")
def pages(S, bits=128): return ceil(bits/log2(S/Q))
PAGE = 592 + 448 + 96 + 128 + 100 + 250   # hash signature, its key path, Ed25519 signature and key, path to the stream, vector head, path in the count tree (shared top)
for S in (.70, .75, .80, .85, .90, .95, 1.0): print(f"   counted {S:.2f}: {pages(S):5} pages, {pages(S)*PAGE/1e3:6.0f} KB")

print("\n2. Pages each member keeps in round two so that 2/3 confirmations leave a whole proof with the honest")
# Weight in N equal shares. An honest confirmer holds k pages; if a set J of (1-t)M pages is missing he passes with t^k.
# Crooks hold just under 1/3 and confirm anything, so half of the honest 2/3 must pass.
# Failure <= 2^80 roots tried * C(M,(1-t)M) sets J * P[half of the honest pass]
def need(N, S, bits=80, grind=80):
    best = None
    for t in [x/200 for x in range(150, 199)]:
        rho = Q/S
        if t <= rho + .005: continue
        M = 128/(kl(t, rho)/log(2))
        lo = 1
        for k in range(1, 4000):
            p = t**k
            if p < .5 and kl(.5, p)/log(2)*(2*N/3) >= bits + grind + H(1-t)*M: break
        else: continue
        if best is None or k < best[0]: best = (k, t, ceil(M))
    return best
CP = PAGE + 32*20                         # here the page shows the whole vector of streams
for N in (300, 1000, 10_000, 1_000_000):
    for S in (.75, .80, .90, .95):
        b = need(N, S)
        print(f"   {N:>9} shares, counted {S:.2f}: " + (f"{b[0]:4} pages each ({b[0]*CP/1e3:6.1f} KB), whole proof {b[2]} pages of which {b[1]:.3f} must be good" if b else "none found"))

print("\n3. One year of trying (question 2)")
print(f"   public dice 128 bit, 2^80 roots tried: chance 2^-{128-80}; 2^40 tries: 2^-{128-40}")
print(f"   secret dice 60 bit, 2^40 live tries against honest payees: 2^-{60-40}; that is {2**40/31557600:,.0f} asks a second for a year")
print(f"   silence: a crooked member can only stay out of the count. Secret dice over the whole weight line, 95% honest: 258 asked, 233 needed")

print("\n4. Question 5: one member, 10,000 members, two marks per payment; Mbit/s")
def member(T, slip, votes_per_s=10, regions=10, r=3, k=None, S=.90, N=10_000, over=1.35):
    k = k or need(N, S)[0]
    V = 592+448+96+32*20                  # a vote on the vector of streams
    lists = T*slip*over                   # everybody receives all lists, and passes on as much
    v = votes_per_s*2*regions*r*V         # two rounds; every member also collects as many as he sends
    pg = votes_per_s*k*CP                 # pages of his own region's counts
    cert = 0
    body = T*3000*3/N + T*.0              # pieces of payment data, 3x coded
    B = [lists, v, pg, body]
    return [x*8/1e6 for x in B]
rows = [("hash signature on every slip (2 notes)", 2*(32+592+24)+32), ("Ed25519 on every slip (2 notes)", 2*(32+64)+32), ("only marks, slips proven in a folded proof", 2*10+16)]
for T in (1000, 2500, 25_000):
    for nm, sl in rows:
        x = member(T, sl); print(f"   {T:>6}/s, {nm:44} lists {x[0]:6.1f} + votes {x[1]:4.1f} + pages {x[2]:4.1f} + data {x[3]:4.2f} = {sum(x):6.1f} each way")
h = .0005                                 # one hash signature w=256, about 2,300 short hashes [assumed 0.5 ms a core]
vs = 10*2*10*3
print(f"   signatures checked by one member: {vs}/s votes + {10*need(10_000,.9)[0]}/s pages = {(vs+10*need(10_000,.9)[0])*h*100/4:.0f}% of 4 cores;"
      f" slips at 2,500/s: {5000*h*100/4:.0f}%, at 25,000/s: {50000*h*100/4:.0f}% (hash), {50000/25000*100/4:.0f}% (Ed25519 in batches, 25,000/s a core assumed)")
for T in (1000, 2500, 25_000):
    print(f"   marks at {T}/s, two per payment, 32 B each: 20 minutes {T*2*1200*32/1e9:5.2f} GB in memory, one day {T*2*86400*32/1e9:6.1f} GB on disk; kept for ever at 10 B: {T*2*86400*365*10/1e12:5.1f} TB a year")
print(f"   proofs to be folded at 25,000/s, 12.5/s per strong PC: {25000/12.5:,.0f} strong PCs")
