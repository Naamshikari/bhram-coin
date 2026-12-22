# The second: one private payment from tap to final, step by step as in docs/ROOT-CAUSE.md section 6. Needs numpy.
# Delays between regions: Azure P50 round trips, 30 days to 30 July 2026. Everything marked [a] is an assumption, not a measurement.
import numpy as np, sys
rng = np.random.default_rng(7)
R = ['USE','USW','BRA','UK','EUW','ZAF','IND','SEA','JPN','AUS']; n = len(R)
T = """USE USW 68;USE BRA 118;USE UK 78;USE EUW 84;USE ZAF 220;USE IND 200;USE SEA 224;USE JPN 162;USE AUS 202;USW BRA 169;USW UK 140;USW EUW 145;USW ZAF 273;USW IND 218;USW SEA 170;USW JPN 108;USW AUS 140;BRA UK 180;BRA EUW 185;BRA ZAF 321;BRA IND 304;BRA SEA 330;BRA JPN 262;BRA AUS 295;UK EUW 11;UK ZAF 164;UK IND 141;UK SEA 167;UK JPN 229;UK AUS 261;EUW ZAF 166;EUW IND 140;EUW SEA 169;EUW JPN 233;EUW AUS 265;ZAF IND 131;ZAF SEA 177;ZAF JPN 247;ZAF AUS 328;IND SEA 53;IND JPN 122;IND AUS 145;SEA JPN 72;SEA AUS 95;JPN AUS 103"""
D = np.full((n, n), 2.0)                                   # inside a region, one way
for l in T.split(';'):
    a, b, v = l.split(); i, j = R.index(a), R.index(b); D[i, j] = D[j, i] = float(v)/2
world = np.array([14,7,9,8,17,8,14,12,8,3], float); world /= world.sum()     # [a] members and payers like people and business
europe = np.array([9.5,4,.7,8.7,67,0,.2,3.8,5.4,.7], float); europe /= europe.sum()  # stake as on Solana, Sept 2026
def ln(med, p99, size=1): return med*np.exp(rng.standard_normal(size)*np.log(p99/med)/2.326)
J = lambda size: ln(1.03, 1.4, size)                       # [a] queues on long lines
NAMES = ['tap proof', 'phone to stream', 'wait for the list', 'spread, 2 hops', 'check, write down', 'wait to vote', 'votes travel', 'count, pick pages', 'to the members, pages', 'wait to confirm', 'confirmations travel', 'count, pick pages', 'to the phone, check']
def run(spread=world, trials=1500, M=1500, silent=.05, target=.80, vote=100., lst=20., home=(6,40), phone=(18,110), tap=(80,200), down=60., hops=1, rounds=2, pages=487, cpu=1.0, retry=0., heavy=0., line=20.):
    tot, parts = [], []
    for _ in range(trials):
        p = rng.choice(n, p=world); reg = rng.choice(n, size=M, p=spread); H = lambda: ln(*home, M)
        share = target/(1-silent)                          # of those who answer
        s = [ln(*tap)[0], ln(*phone)[0]+1+(rng.random() < retry)*250., rng.uniform(0, lst)]
        t = sum(s); q = lambda x: float(np.quantile(x, share))
        def stage(name_at, start):                         # keeps the parts on the path of the median member
            parts_.append(float(np.median(name_at))-start); return float(np.median(name_at))
        parts_ = list(s); base = t
        got = t + D[p, reg]*J(M) + hops*H() + H() + 8; m = stage(got, base)      # list in coded pieces through relays
        got = got + heavy*8*1.35/ln(line, line/4, M) if heavy else got   # heavy: KB every member must have before he signs
        w = got + ln(2, 12, M) + 1 + (30 if heavy else 0); m = stage(w, m)                              # check two slips, write to disk
        v = w + rng.uniform(0, vote, M); m = stage(v, m)
        def collect(v, at):                                # votes to the collectors of region `at`, checked there, sums to the counter
            return q(v + H() + D[reg, at]*J(M) + H() + 15*cpu) + 6
        if rounds == 2:
            c = np.array([collect(v, r) for r in range(n)]); med = float(np.median(c[reg])); parts_.append(med-m); m = med
            c = c + 30*cpu; m2 = m + 30*cpu; parts_.append(30*cpu)               # tree, dice, fetch pages in the region, look for bad ones
            x = c[reg] + H() + 2*H() + 8 + 10*.5*cpu; m = stage(x, m2)           # root out, ten pages asked, answered, checked
            y = x + rng.uniform(0, vote, M); m = stage(y, m)
        else: y = v
        f = collect(y, p); parts_.append(f-m)
        f += 30*cpu; parts_.append(30*cpu)
        kb = pages*1.614
        last = ln(*phone)[0] + kb*8/max(ln(down, down/4)[0], 1.) + pages*.5/6*cpu; f += last; parts_.append(float(last))
        tot.append(f); parts.append(parts_ if rounds == 2 else None)
    a = np.array(tot); return a, (np.median(np.array(parts), axis=0) if rounds == 2 else None)
def show(name, **k):
    a, p = run(**k); print(f"{name:86} median {np.median(a):5.0f}  95% {np.quantile(a,.95):5.0f}  99% {np.quantile(a,.99):5.0f} ms   under 1 s: {100*np.mean(a<1000):5.1f}%", flush=True); return p
if __name__ == '__main__':
    print("PRIVATE payment, payer and payee stand together anywhere in the world, 10,000 members at home, 5% silent, two rounds")
    p = show("A. ten votes a second, count stops at 80%")
    for a, b in zip(NAMES, p): print(f"      {a:24}{b:5.0f}")
    print("Which count to wait for")
    for S, pg in ((.75,754),(.85,366),(.90,296)): show(f"   count stops at {S:.0%}, {pg} pages", target=S, pages=pg)
    print("Faster parts")
    show("B. twenty votes a second (17 instead of 8.5 Mbit/s for votes)", vote=50.)
    f = dict(vote=50., home=(1,4), lst=10.)
    show("C. members in data centres world-wide, twenty votes a second", **f)
    show("D. as C, and payer's proof 40 ms (measured on no phone)", tap=(40,100), **f)
    show("E. as B, stake spread like Solana (73% Europe)", vote=50., spread=europe)
    print("Size (10,000 = one level of collectors)")
    show("   100 members, votes sent to everybody", vote=50., hops=0)
    show("   1,000,000 members, one more hop each way", vote=50., hops=2)
    print("Bad days, twenty votes a second")
    show("   15% silent", vote=50., silent=.15)
    show("   20% silent, count stops at 75%", vote=50., silent=.20, target=.75, pages=754)
    show("   25% silent, count stops at 72%", vote=50., silent=.25, target=.72, pages=1153)
    show("   slow phone: proof 200 ms, 15 Mbit/s", vote=50., tap=(200,500), down=15.)
    show("   first stream does not answer in one of three payments, second asked after 250 ms", vote=50., retry=1/3)
    print("THE CHOSEN FORM: the first count is final. Twenty votes a second, one round (8.5 Mbit/s for votes)")
    o = dict(vote=50., rounds=1)
    show("   10,000 members at home, 5% silent, count stops at 80%", **o)
    show("   the same, count stops at 85%", target=.85, pages=366, **o)
    show("   100 members", hops=0, **o)
    show("   1,000,000 members", hops=2, **o)
    show("   members in data centres world-wide", home=(1,4), lst=10., **o)
    show("   stake spread like Solana", spread=europe, **o)
    show("   15% silent", silent=.15, **o)
    show("   20% silent, count stops at 75%", silent=.20, target=.75, pages=754, **o)
    show("   25% silent, count stops at 72%", silent=.25, target=.72, pages=1153, **o)
    show("   30% silent, count stops at 69%", silent=.30, target=.69, pages=2580, **o)
    show("   first stream silent in one of three payments, second asked after 250 ms", retry=1/3, **o)
    show("   one stream in ten is dead, two asked at once (both dead: 1 in 100)", retry=1/100, **o)
    show("   slow phone: proof 200 ms, 15 Mbit/s", tap=(200,500), down=15., **o)
    show("   slow phone, count stops at 90%", tap=(200,500), down=15., target=.90, pages=296, **o)
    print("Private payment with both proofs (158 + 135 KB) shown at the tap, every member reads and checks them")
    show("   members with 20 Mbit/s", heavy=293., **o)
    show("   members with 100 Mbit/s", heavy=293., line=100., **o)
    show("   first proof sent and checked before the tap, 20 Mbit/s", heavy=135., **o)
