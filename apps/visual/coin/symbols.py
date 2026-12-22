"""Every sign on the coin, as exact shapes in a square from -1 to 1 (y up).

Drawn for this coin from geometry and measured data, nothing copied. A sign is
a list of strokes: ("line", points, width, closed), ("ring", x, y, r, width),
("disc", x, y, r), ("area", points), ("cut", stroke) takes metal away again.
The same lists give the relief, and the drawings on the website."""
import math
import numpy as np

T = math.tau
P = lambda r, a: (r * math.cos(a), r * math.sin(a))
def line(pts, w=.045, closed=False): return ("line", [tuple(map(float, p)) for p in pts], w, closed)
def ring(x, y, r, w=.045): return ("ring", x, y, r, w)
def disc(x, y, r): return ("disc", x, y, r)
def area(pts): return ("area", [tuple(map(float, p)) for p in pts])
def cut(s): return ("cut", s)
def arc(x, y, r, a, b, w=.045, n=48): return line([(x + r * math.cos(t), y + r * math.sin(t)) for t in np.linspace(a, b, n)], w)
def oval(a, b, tilt, w=.045, n=120, x=0, y=0, span=(0, T)):
    c, s = math.cos(tilt), math.sin(tilt)
    return line([(x + a * math.cos(t) * c - b * math.sin(t) * s, y + a * math.cos(t) * s + b * math.sin(t) * c) for t in np.linspace(*span, n)], w)
def star(x, y, r, k=4, thin=.16, turn=math.pi / 2):
    return area([(x + (r if i % 2 == 0 else r * thin) * math.cos(turn + i * math.pi / k), y + (r if i % 2 == 0 else r * thin) * math.sin(turn + i * math.pi / k)) for i in range(2 * k)])

def atom():
    out = [oval(.95, .33, a, .042) for a in (math.pi / 2, math.pi / 6, -math.pi / 6)]
    for a, t in ((math.pi / 2, .75), (math.pi / 6, 2.35), (-math.pi / 6, 5.35)):
        c, s = math.cos(a), math.sin(a); x, y = .95 * math.cos(t), .33 * math.sin(t); X, Y = x * c - y * s, x * s + y * c
        out += [cut(disc(X, Y, .115)), disc(X, Y, .078)]
    out += [cut(disc(0, 0, .205))] + [disc(*P(.085, a), .066) for a in np.arange(6) / 6 * T + .3] + [disc(0, 0, .066)]
    return out

def flower_of_life():
    r = 1 / 3 * .90; out = [ring(0, 0, .965, .07)]
    for i in range(-3, 4):
        for j in range(-3, 4):
            x, y = (i + j / 2) * r, j * r * math.sqrt(3) / 2
            if math.hypot(x, y) < 2.01 * r: out.append(ring(x, y, r, .038))
    return out

def metatron():
    r = .185; c = [(0, 0)] + [P(.385, a) for a in np.arange(6) / 6 * T + math.pi / 2] + [P(.77, a) for a in np.arange(6) / 6 * T + math.pi / 2]
    out = [line([c[i], c[j]], .017) for i in range(13) for j in range(i)]
    return out + [ring(x, y, r - .008, .036) for x, y in c]

def sri_yantra():
    """Nine interlocking triangles by the classical rule: the height in 48 parts."""
    R = .80; y = lambda n: R - 2 * R * n / 48; L = [6, 12, 17, 20, 23, 27, 30, 36, 42]; trim = [3, 5, 0, 16, 18, 16, 0, 4, 3]
    apex = [y(L[5]), y(L[8]), -R, y(L[7]), y(L[6]), y(L[1]), R, y(L[0]), y(L[2])]
    full = lambda i: math.sqrt(R * R - y(L[i]) ** 2)
    half = [full(i) * (1 - trim[i] / 24) for i in range(9)]
    side = lambda j, q: half[j] * (q - apex[j]) / (y(L[j]) - apex[j])                      # half-width of triangle j at height q
    pick = {}                                                                          # the three inner triangles end exactly on the side of another; solved together
    for i in (3, 4, 5):
        if trim[i]:
            q = y(L[i]); near = [(abs(side(j, q) - half[i]), j) for j in range(9) if j != i and min(y(L[j]), apex[j]) < q < max(y(L[j]), apex[j])]; pick[i] = min(near)[1]
    for _ in range(400):
        for i, j in pick.items(): half[i] += (side(j, y(L[i])) - half[i]) * .3
    out = []
    for i in range(9):
        w = half[i]; out.append(line([(-w, y(L[i])), (w, y(L[i])), (0, apex[i])], .030, True))
    return out + [ring(0, 0, R + .03, .036), ring(0, 0, .97, .045), disc(0, (y(20) + y(23)) / 2 - .012, .026)] + [line([P(R + .055, a - .09), P(.945, a), P(R + .055, a + .09)], .024) for a in np.arange(16) / 16 * T]

def ouroboros():
    """The snake that eats its tail."""
    n = 260; a0, a1 = math.radians(112), math.radians(112 + 336); out, inn = [], []; W = lambda t: .028 + .130 * min(1, t * 2.4) ** .8 * (1 - .22 * max(0, t - .84) / .16)
    for i in range(n + 1):
        t = i / n; a = a0 + (a1 - a0) * t; w = W(t); out.append(P(.76 + w, a)); inn.append(P(.76 - w, a))
    body = [area(out + inn[::-1])]
    for i in range(1, 25):
        t = .12 + i * .0325; a = a0 + (a1 - a0) * t; w = W(t) * .82; body.append(cut(line([P(.76 + w * q, a + .060 * (1 - q * q)) for q in np.linspace(-1, 1, 15)], .026)))
    c, s = math.cos(a1), math.sin(a1); tx, ty = -s, c
    H = lambda u, v: (.76 * c + (u - v * 0) * tx + (v - .30 * u * u) * c, .76 * s + u * ty + (v - .30 * u * u) * s)          # the head follows the bend of the ring
    top = [(-.06, .125), (.03, .150), (.10, .182), (.18, .182), (.27, .150), (.36, .105), (.42, .060), (.43, .030), (.36, .018), (.24, .012), (.15, -.002)]; low = [(.24, -.022), (.34, -.040), (.375, -.064), (.33, -.098), (.24, -.135), (.13, -.170), (.04, -.165), (-.06, -.125)]
    smooth = lambda q: [tuple(v) for v in np.stack([np.interp(np.linspace(0, len(q) - 1, 60), range(len(q)), [k[j] for k in q]) for j in (0, 1)], 1)]
    head = [H(*q) for q in smooth(top) + smooth(low)]
    return body + [cut(line(head, .07, True)), area(head), cut(disc(*H(.20, .098), .032)), cut(line([H(-.02, -.10), H(.0, 0), H(-.02, .10)], .026))]

def hummingbird():
    """After the lines on the Nazca plain: one line, never crossing itself."""
    h = [(1.0, .012), (.42, .030), (.33, .085), (.22, .085), (.165, .045)]                       # beak, head, neck
    w = []                                                                                     # wing feathers, long to short
    for i, (x, l) in enumerate([(.13, .86), (.045, .93), (-.04, .88), (-.125, .74), (-.21, .55)]):
        w += [(x, .13 + .02 * (i % 2)), (x - .02 - .05 * i / 4, l), (x - .062 - .05 * i / 4, l), (x - .047, .13)]
    t = [(-.34, .075), (-.42, .20), (-.455, .18), (-.43, .075), (-.60, .055), (-.93, .185), (-.955, .15), (-.70, .035), (-1.0, .055), (-1.0, .0)]
    up = h + w + t; return [line(up + [(x, -y) for x, y in up[::-1]], .036, True)]

def stonehenge():
    """The plan: thirty sarsens under their ring of lintels, bluestones, five trilithons, the altar stone."""
    def stone(r, a, w, d): c, s = math.cos(a), math.sin(a); return area([(r * c + u * c - v * s, r * s + u * s + v * c) for u, v in ((-d, -w), (d, -w), (d, w), (-d, w))])
    axis = math.radians(40); out = [ring(0, 0, .965, .040)]
    out += [stone(.80, axis + (i + .5) / 30 * T, .055, .034) for i in range(30)] + [ring(0, 0, .80, .026)]
    out += [disc(*P(.62, i / 40 * T), .024) for i in range(40)]
    for d, r in ((180, .40), (128, .41), (232, .41), (82, .43), (278, .43)):
        a = axis + math.radians(d); out += [stone(r, a - .20, .062, .038), stone(r, a + .20, .062, .038)]
    out += [disc(*P(.235, axis + math.radians(d)), .024) for d in range(60, 301, 20)]
    return out + [stone(.10, axis + math.pi, .11, .026), disc(*P(.97, axis), .05)]

def saturn():
    tilt = math.radians(20); c, s = math.cos(tilt), math.sin(tilt); E = ((.97, .285, .080), (.76, .205, .055))
    out = [oval(a, b, tilt, w) for a, b, w in E] + [cut(disc(0, 0, .50)), disc(0, 0, .44)] + [cut(oval(.44, .10, tilt, .026, x=-s * y, y=c * y, span=(math.pi, T))) for y in (.15, .30)]
    out += [cut(oval(a, b, tilt, w + .075, span=(math.pi + .35, T - .35))) for a, b, w in E] + [oval(a, b, tilt, w, span=(math.pi - .02, T + .02)) for a, b, w in E]
    return out + [star(.66, .74, .17, 4, .2), star(-.70, -.66, .13, 4, .2)]

def galaxy():
    out = [disc(0, 0, .15)]; rng = np.random.default_rng(3)
    for k in range(2):
        for off, w0, l in ((0, .115, 5.0), (.62, .05, 4.2)):
            pts, up, lo = [], [], []
            for t in np.linspace(0, l, 90):
                r = .15 * math.exp(.365 * t); a = t + k * math.pi - off; w = w0 * math.sin(math.pi * min(1, .12 + .88 * t / l)) ** .8 * .62 + .006
                if r > .96: break
                up.append(P(r + w * .6, a)); lo.append(P(r - w * .6, a))
            out.append(area(up + lo[::-1]))
    for _ in range(46):
        t = rng.uniform(1.2, 5); r = .15 * math.exp(.365 * t) + rng.normal(0, .05); a = t + rng.integers(2) * math.pi + rng.choice([.30, -.95]); 
        if .3 < r < .95: out.append(disc(*P(r, a), rng.uniform(.010, .020)))
    return out

def black_hole():
    """A dark disc; its light bent around it: the ring of the far side over and under."""
    out = [ring(0, 0, .47, .060), ring(0, 0, .40, .016)]
    for r, w in ((.60, .040), (.70, .026), (.79, .016)): out.append(arc(0, 0, r, math.radians(14), math.radians(166), w))
    for r, w in ((.565, .020),): out.append(arc(0, 0, r, math.radians(196), math.radians(344), w))
    out += [cut(line([(-.98, 0), (.98, 0)], .15))]
    for y, a, w in ((.0, .98, .052), (.055, .86, .020), (-.055, .86, .020)): out.append(area([(-a, y), (-a * .5, y + w * .5), (0, y + w * .62), (a * .5, y + w * .5), (a, y), (a * .5, y - w * .5), (0, y - w * .62), (-a * .5, y - w * .5)]))
    return out

def dna():
    out, n = [], 160; f = 1.62 * math.pi; tilt = math.radians(-28); c, s = math.cos(tilt), math.sin(tilt); R = lambda x, y: (x * c - y * s, x * s + y * c)
    ys = np.linspace(-.95, .95, n); A = [.27 * math.sin(f * y / .95) for y in ys]; Z = [math.cos(f * y / .95) for y in ys]
    for i in range(6, n - 5, 9):
        if abs(A[i]) > .05: out.append(line([R(-A[i], ys[i]), R(A[i], ys[i])], .030))
    def strand(sign, front):
        run = []
        for i in range(n):
            if (Z[i] * sign > 0) == front: run.append(R(A[i] * sign, ys[i]))
            else:
                if len(run) > 9: yield run
                run = []
        if len(run) > 9: yield run
    for sg in (1, -1):
        for r in strand(sg, False): out.append(line(r, .066))
    for sg in (1, -1):
        for r in strand(sg, True): out += [cut(line(r, .125)), line(r, .080)]
    return out

def golden_spiral():
    g = (1 + 5 ** .5) / 2; w, h = 1.86, 1.86 / g; x, y = -w / 2, -h / 2; out = [line([(x, y), (x + w, y), (x + w, y + h), (x, y + h)], .036, True)]; sp = []
    for i in range(9):
        k = i % 4
        if k == 0: q = h; c, a = (x + q, y), (math.pi, math.pi / 2); cutl = [(x + q, y), (x + q, y + h)]; x += q; w -= q
        elif k == 1: q = w; c, a = (x, y + h - q), (math.pi / 2, 0); cutl = [(x, y + h - q), (x + w, y + h - q)]; h -= q
        elif k == 2: q = h; c, a = (x + w - q, y + h), (0, -math.pi / 2); cutl = [(x + w - q, y), (x + w - q, y + h)]; w -= q
        else: q = w; c, a = (x + w, y + q), (-math.pi / 2, -math.pi); cutl = [(x, y + q), (x + w, y + q)]; y += q; h -= q
        if q > .06: out.append(line(cutl, .028))
        sp += [(c[0] + q * math.cos(t), c[1] + q * math.sin(t)) for t in np.linspace(*a, 24)]
    return out + [line(sp, .075)]

PULSARS = [  # galactic longitude, period in seconds
    (263.6, .0893), (184.6, .0331), (228.9, .2531), (47.4, .2265), (145.0, .7145), (197.0, .5307), (98.4, .5385), (68.1, .5580), (52.4, .3587),
    (14.1, .3877), (342.6, .8297), (313.9, .2634), (302.1, .3885), (183.9, 3.7455)]
def pulsar_map():
    """Fourteen pulsars seen from the Sun, at their true directions; ticks give each period in binary."""
    out = [disc(0, 0, .035)]
    for i, (l, p) in enumerate(PULSARS):
        a = math.radians(l); r = .52 + .40 * ((i * 5) % 14) / 13; out.append(line([P(.07, a), P(r, a)], .034))
        bits = bin(int(round(p * 1000)))[2:]
        for k, b in enumerate(bits):
            q = r - .035 - k * .048
            if q < .16: break
            c, s = math.cos(a), math.sin(a); e = .050 if b == "1" else .022; out.append(line([(q * c - e * s, q * s + e * c), (q * c + e * s, q * s - e * c)], .024))
    return out + [line([(0, 0), (.98, 0)], .034)]

def light_cone():
    """What can still be reached, above; what could have reached us, below; and one life through the middle."""
    k = .84; out = [line([(-.62, -k), (.62, k)], .050), line([(.62, -k), (-.62, k)], .050), oval(.62, .13, 0, .050, y=k), oval(.62, .13, 0, .050, y=-k)]
    out += [oval(.94, .20, 0, .026), cut(disc(0, 0, .13))]
    return out + [line([(.14 * math.sin(q * 3.1) * (1 - abs(q)) + .10 * q, q * .78) for q in np.linspace(-1, 1, 40)], .050), disc(0, 0, .085)]

def snow_crystal():
    out = []
    for i in range(6):
        a = i / 6 * T + math.pi / 2; out.append(line([(0, 0), P(.95, a)], .060))
        for r, l in ((.40, .17), (.60, .27), (.79, .16)):
            for q in (-1, 1): x, y = P(r, a); u, v = P(l, a + q * math.pi / 3); out.append(line([(x, y), (x + u, y + v)], .046))
        out.append(line([P(.22, a), P(.22, a + T / 6)], .046))
    return out

def sunflower():
    """Every seed turns by the golden angle from the one before; the spirals make themselves."""
    g = math.pi * (3 - 5 ** .5); return [disc(*P(.94 * math.sqrt((i + .6) / 120), i * g), .026 + .026 * math.sqrt(i / 120)) for i in range(120)]

def moon():
    """One month: eight phases around the Earth."""
    out = [disc(0, 0, .20)]
    for i in range(8):
        a = math.pi / 2 - i / 8 * T; x, y = P(.74, a); r = .185; f = 1 - 2 * abs(i / 8 - .5) * 1.0; out.append(ring(x, y, r, .030)); k = math.cos(i / 8 * T)
        if i == 0: continue
        w = 1 if i <= 4 else -1; t = np.linspace(-math.pi / 2, math.pi / 2, 24); out.append(area([(x + w * r * math.cos(q), y + r * math.sin(q)) for q in t] + [(x + w * k * r * math.cos(q), y + r * math.sin(q)) for q in t[::-1]]))
    return out

def eclipse():
    out = [ring(0, 0, .43, .085)]
    for i in range(24):
        a = i / 24 * T; l = (.96, .66, .80, .66)[i % 4]; w = (.050, .030, .040, .030)[i % 4]; c, s = math.cos(a), math.sin(a); out.append(area([(.53 * c - w * s, .53 * s + w * c), (l * c, l * s), (.53 * c + w * s, .53 * s - w * c)]))
    return out

def three_six_nine():
    """Doubling runs 1 2 4 8 7 5 and never meets 3, 6, 9; those three stand apart, as figures."""
    p = {i: P(.74, math.pi / 2 - i / 9 * T) for i in range(1, 10)}
    out = [ring(0, 0, .74, .030), line([p[i] for i in (1, 2, 4, 8, 7, 5)], .030, True), line([p[3], p[6], p[9]], .060, True)]
    for i, q in p.items(): out += [cut(disc(*q, .25 if i % 3 == 0 else .085))] + ([] if i % 3 == 0 else [disc(*q, .058)])
    def six(x, y, f=1): return [ring(x, y - .055 * f, .085, .055), line([(x + f * u, y + f * v) for u, v in ((-.085, -.05), (-.075, .06), (-.02, .145), (.065, .175))], .055)]
    x, y = p[3]; out += [arc(x - .01, y + .078, .078, math.radians(150), math.radians(-90), .055), arc(x - .01, y - .083, .088, math.radians(90), math.radians(-150), .055)]
    return out + six(*p[6]) + six(*p[9], -1)

def gears():
    """A pair of wheels from the oldest known computer: 64 teeth drive 38."""
    def gear(x, y, r, n, hub, spokes, turn=0):
        pts = []
        for i in range(n):
            for u, q in ((-.25, r), (.0, r + .058), (.25, r)): a = (i + u) / n * T + turn; pts.append((x + q * math.cos(a), y + q * math.sin(a)))
        o = [area(pts), cut(disc(x, y, r - .075)), ring(x, y, hub, .05)]
        for k in range(spokes): a = k / spokes * T + turn; o.append(line([(x + hub * math.cos(a), y + hub * math.sin(a)), (x + (r - .06) * math.cos(a), y + (r - .06) * math.sin(a))], .05))
        return o
    return gear(-.24, -.12, .62, 32, .12, 4, .4) + gear(.60, .45, .355, 19, .08, 3, .19)

def giza():
    """Khufu, Khafre and Menkaure, and over them the belt of Orion, whose three stars stand as they do."""
    def pyr(x, y, w, h, n):
        o = [area([(x - w, y), (x + w, y), (x + .10 * w, y + h)])]
        o += [cut(area([(x + .10 * w, y + h), (x + w, y), (x + .34 * w, y)]))]
        o += [area([(x + .115 * w + (.90 * w) * (1 - t0) - 0, y + h * t0) if False else (x + .10 * w + (.24 * w) * (1 - t0) + .035, y + h * t0) for t0 in (0.0, .94)] + [(x + w - .03, y + .0)])] if False else []
        for k in range(1, n): t = k / n; xl = x - w + (1.10 * w) * t; xr = x + .34 * w - .24 * w * t; o.append(cut(line([(xl - .03, y + h * t), (xr + .03, y + h * t)], .012)))
        for k in range(1, n): t = k / n; xl = x + .34 * w - .24 * w * t; xr = x + w - .90 * w * t; o.append(line([(xl + .035, y + h * t), (xr, y + h * t)], .013))
        return o + [line([(x + w, y), (x + .10 * w, y + h)], .020), line([(x + .34 * w, y), (x + w, y)], .020)]
    ground = -.62
    out = pyr(.60, ground + .02, .36, .42, 6)
    out += [cut(area([(-.02 - .56, ground), (-.02 + .58, ground), (-.02 + .056, ground + .82)]))] + pyr(-.02, ground, .54, .78, 10)
    out += [cut(area([(-.52 - .50, ground - .06), (-.52 + .52, ground - .06), (-.52 + .05, ground + .66)]))] + pyr(-.52, ground - .06, .48, .66, 9)
    return out + [star(-.50, .52, .20, 4, .13), star(-.08, .70, .20, 4, .13), star(.36, .82, .15, 4, .13), disc(-.50, .52, .05), disc(-.08, .70, .05), disc(.36, .82, .038)]

def eye_pyramid():
    out, y0, y1, w = [], -.80, .16, .86
    X = lambda y: w * (.86 - y) / (.86 - y0)
    out.append(area([(-X(y0), y0), (X(y0), y0), (X(.10), .10), (-X(.10), .10)]))
    rows = 7
    for k in range(1, rows): y = y0 + (.10 - y0) * k / rows; out.append(cut(line([(-1, y), (1, y)], .016)))
    for k in range(rows):
        a, b = y0 + (.10 - y0) * k / rows, y0 + (.10 - y0) * (k + 1) / rows
        for i in range(-6, 7):                                                         # joints stand over the middle of the stone below
            x = i * .19 + (.095 if k % 2 else 0)
            if abs(x) < X(b) - .03: out.append(cut(line([(x, a), (x, b)], .013)))
    cap = [(-X(.19), .19), (X(.19), .19), (0, .86)]
    out += [line(cap, .036, True)]
    lid = [(x, .335 + .115 * math.cos(x / .175 * math.pi / 2)) for x in np.linspace(-.175, .175, 24)]; low = [(x, .335 - .085 * math.cos(x / .175 * math.pi / 2)) for x in np.linspace(.175, -.175, 24)]
    out += [line(lid + low, .024, True), disc(0, .345, .058), cut(disc(0, .345, .022))]
    for i in range(-6, 7):
        a = math.pi / 2 + i * .235; c = (0, .36); r0 = .60 if abs(i) < 2 else .50; r1 = r0 + (.20 if i % 2 else .12)
        q0, q1 = (c[0] + r0 * math.cos(a), c[1] + r0 * math.sin(a)), (c[0] + r1 * math.cos(a), c[1] + r1 * math.sin(a))
        if q1[1] < 1.0 and abs(i) > 0 and q0[1] > .2: out.append(line([q0, q1], .022))
    return out

# --- the night sky, and the light in it
def stars(S, links, a0, d0, k, big=2.1):
    """S: right ascension and declination in degrees, size. East is to the left, as one sees it."""
    q = [((a0 - a) * k * math.cos(math.radians(d0)), (d - d0) * k) for a, d, _ in S]; out = [line([q[a], q[b]], .030) for a, b in links]
    for (x, y), (_, _, z) in zip(q, S): out += [cut(disc(x, y, z + .05)), star(x, y, z * big, 4, .30)]
    return out
def orion(): return stars([(88.79, 7.41, .085), (81.28, 6.35, .062), (83.00, -.30, .058), (84.05, -1.20, .062), (85.19, -1.94, .060), (86.94, -9.67, .056), (78.63, -8.20, .090)], ((0, 1), (1, 2), (2, 3), (3, 4), (4, 0), (4, 5), (5, 6), (6, 2)), 83.8, -1.1, .098)
def dipper(): return stars([(206.89, 49.31, .07), (200.98, 54.93, .07), (193.51, 55.96, .07), (183.86, 57.03, .06), (178.46, 53.69, .07), (165.46, 56.38, .07), (165.93, 61.75, .07)], ((0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (5, 6), (6, 3)), 186.5, 55.8, .075)
def cassiopeia(): return stars([(2.29, 59.15, .08), (10.13, 56.54, .09), (14.18, 60.72, .09), (21.45, 60.24, .075), (28.60, 63.67, .07)], ((0, 1), (1, 2), (2, 3), (3, 4)), 15.4, 60.1, .135)
def cross(): return stars([(186.65, -63.10, .11), (191.93, -59.69, .10), (187.79, -57.11, .095), (183.79, -58.75, .075), (185.34, -60.40, .05)], ((0, 2), (1, 3)), 187.8, -60.1, .27)
def pleiades(): return stars([(56.87, 24.11, .10), (57.29, 24.05, .075), (56.58, 24.37, .075), (56.46, 23.95, .075), (56.22, 24.11, .078), (56.30, 24.47, .068), (56.20, 24.29, .05), (57.30, 24.14, .045)], ((4, 6), (6, 5), (5, 2), (2, 0), (0, 3), (3, 4), (0, 1)), 56.75, 24.2, 1.35)
def comet(): return [disc(-.52, -.52, .20)] + [line([(-.52 + .20 * math.cos(a), -.52 + .20 * math.sin(a)), (-.52 + .20 * math.cos(a) + l * math.cos(b), -.52 + .20 * math.sin(a) + l * math.sin(b))], w) for a, b, l, w in ((2.0, .90, 1.10, .035), (1.45, .86, 1.45, .050), (.78, .785, 1.75, .060), (.12, .71, 1.45, .050), (-.43, .67, 1.10, .035))]
def spectrum():
    """Hydrogen's visible light: the four lines at 410.2, 434.0, 486.1 and 656.3 nanometres, spaced as they are."""
    X = lambda nm: -.90 + 1.80 * (nm - 390) / 290
    return [line([(-.95, -.62), (.95, -.62), (.95, .62), (-.95, .62)], .060, True)] + [line([(X(nm), -.52), (X(nm), .52)], w) for nm, w in ((410.17, .055), (434.05, .070), (486.13, .085), (656.28, .120))]
def orbits():
    out = [disc(0, 0, .13)]
    for i, r in enumerate((.26, .40, .54, .72, .94)): a = (2.2, 5.0, .7, 3.6, 1.2)[i]; out += [ring(0, 0, r, .032), cut(disc(*P(r, a), .10)), disc(*P(r, a), (.045, .055, .058, .078, .066)[i])]
    return out
def soft(p, n=60):
    """A smooth line through the points."""
    q = np.array([p[0]] + list(p) + [p[-1]], float); out = []
    for t in np.linspace(0, len(p) - 1 - 1e-6, n): i = int(t); f = t - i; a, b, c, d = q[i:i + 4]; out.append(.5 * (2 * b + (c - a) * f + (2 * a - 5 * b + 4 * c - d) * f * f + (3 * b - a - 3 * c + d) * f ** 3))
    return out
def planet(k):
    w = .105; plus = lambda y: [line([(0, y + .30), (0, y - .30)], w), line([(-.26, y), (.26, y)], w)]
    if k == "sun": return [ring(0, 0, .76, w), disc(0, 0, .17)]
    if k == "mercury": return [ring(0, .14, .34, w), arc(0, .82, .34, math.radians(200), math.radians(340), w)] + plus(-.54)
    if k == "venus": return [ring(0, .40, .42, w)] + plus(-.40)
    if k == "earth": return [ring(0, 0, .76, w), line([(0, .76), (0, -.76)], w), line([(-.76, 0), (.76, 0)], w)]
    if k == "mars": return [ring(-.16, -.18, .50, w), line([(.19, .17), (.74, .72)], w), line([(.32, .76), (.78, .76), (.78, .30)], w)]
    if k == "jupiter": return [line(soft([(-.52, .46), (-.40, .70), (-.16, .76), (.02, .54), (-.02, .20), (-.24, -.10), (-.54, -.26)]), w), line([(-.54, -.26), (.56, -.26)], w), line([(.26, .76), (.26, -.80)], w)]
    if k == "saturn": return [line([(-.22, .88), (-.22, -.44)], w), line([(-.52, .58), (.10, .58)], w), line(soft([(-.22, .04), (-.02, .26), (.22, .26), (.38, .06), (.34, -.18), (.16, -.40), (.12, -.62), (.26, -.80), (.44, -.68)]), w)]
    if k == "uranus": return [line([(-.48, .80), (-.48, .02)], w), line([(.48, .80), (.48, .02)], w), line([(-.48, .40), (.48, .40)], w), line([(0, .80), (0, -.32)], w), ring(0, -.56, .22, w)]
    return [line([(0, .80), (0, -.84)], w), arc(0, .56, .54, math.pi, T, w), line([(-.26, -.42), (.26, -.42)], w)] + [line([(x - .13, .56), (x, .82), (x + .13, .56)], w * .8) for x in (-.54, 0, .54)]
# --- Nikola Tesla
def coil():
    out = [area([(-.62, -.95), (.62, -.95), (.54, -.80), (-.54, -.80)])] + [oval(.52 - .05 * i, .085, 0, .038, y=-.70 + .085 * i, span=(math.pi, T)) for i in range(4)]
    out += [line([(-.15, -.40), (-.15, .42)], .040), line([(.15, -.40), (.15, .42)], .040)] + [line([(-.15, y), (.15, y + .035)], .032) for y in np.arange(-.34, .40, .090)]
    out += [oval(.44, .14, 0, .080, y=.56), line([(-.36, .56), (.36, .56)], .06)]
    return out + [line(b, .038) for b in ([(.44, .62), (.60, .72), (.58, .82), (.80, .95)], [(-.44, .62), (-.62, .70), (-.58, .84), (-.82, .93)], [(.47, .54), (.68, .50), (.72, .40), (.95, .36)], [(-.47, .54), (-.66, .52), (-.74, .38), (-.94, .40)], [(0, .70), (-.06, .82), (.05, .88), (0, .99)])]
def tower():
    """Wardenclyffe: a wooden tower under its dome, meant to send power through the earth."""
    out = [area([(.52 * math.cos(t), .48 + .44 * math.sin(t)) for t in np.linspace(0, math.pi, 40)]), cut(line([(-.6, .60), (.6, .60)], .030)), line([(-.56, .44), (.56, .44)], .07)] + [cut(line([(0, .48), (.44 * math.cos(t), .48 + .42 * math.sin(t))], .026)) for t in np.linspace(.35, math.pi - .35, 5)]
    L = lambda y: .30 + .30 * (.42 - y) / 1.35; ys = [.42, .10, -.24, -.58, -.93]
    for a, b in zip(ys[:-1], ys[1:]): out += [line([(-L(a), a), (L(b), b)], .038), line([(L(a), a), (-L(b), b)], .038), line([(-L(b), b), (L(b), b)], .045)]
    return out + [line([(s * L(.42), .42), (s * L(-.93), -.93)], .060) for s in (-1, 1)] + [line([(0, .40), (0, -.93)], .035)]
def turning_field():
    """Three pairs of poles, a third of a turn apart; the field between them goes round."""
    out = [ring(0, 0, .93, .060)]
    for i in range(6):
        a = i / 6 * T + math.pi / 2; c, s = math.cos(a), math.sin(a); R = lambda u, v: (u * c - v * s, u * s + v * c); out += [area([R(.93, .12), R(.62, .12), R(.56, .20), R(.56, -.20), R(.62, -.12), R(.93, -.12)])] + [cut(line([R(r, -.13), R(r, .13)], .034)) for r in (.70, .79)]
    for i in range(3): a = i / 3 * T + .3; out.append(arc(0, 0, .36, a, a + 1.45, .060)); x, y = P(.36, a + 1.45); t = a + 1.45 + math.pi / 2; out.append(area([(x + .19 * math.cos(t), y + .19 * math.sin(t)), (x + .11 * math.cos(t + 1.9), y + .11 * math.sin(t + 1.9)), (x + .11 * math.cos(t - 1.9), y + .11 * math.sin(t - 1.9))]))
    return out + [disc(0, 0, .11)]
def lightning():
    main = [(-.20, .98), (-.02, .66), (-.22, .50), (.06, .22), (-.12, .06), (.18, -.26), (.02, -.40), (.24, -.98)]; out = [area([(x - .085 * (1 - i / 7) - .014, y) for i, (x, y) in enumerate(main)] + [(x + .085 * (1 - i / 7) + .014, y) for i, (x, y) in reversed(list(enumerate(main)))])]
    for b, w in (([(-.02, .66), (.24, .52), (.22, .38), (.50, .22), (.46, .08), (.70, -.10)], .055), ([(.22, .38), (.44, .42), (.64, .34), (.86, .36)], .040), ([(-.22, .50), (-.44, .36), (-.38, .24), (-.66, .04), (-.62, -.12), (-.82, -.28)], .052), ([(-.38, .24), (-.60, .26), (-.84, .16)], .036), ([(.06, .02), (-.18, -.20), (-.14, -.34), (-.38, -.54), (-.36, -.70)], .050), ([(.18, -.26), (.42, -.40), (.40, -.54), (.62, -.72)], .044)): out.append(line(b, w))
    return out
def three_phase(): return [ring(0, 0, .95, .055), line([(-.84, 0), (.84, 0)], .028)] + [line([(x, .46 * math.sin(x * math.pi / .78 - i * T / 3)) for x in np.linspace(-.80, .80, 90)], .064) for i in range(3)]
def dipole():
    """Lines of a magnet: r grows with the square of the sine."""
    out = [area([(-.095, -.24), (.095, -.24), (.095, .24), (-.095, .24)]), cut(line([(-.11, 0), (.11, 0)], .040))]
    for L, e in ((.34, .42), (.60, .34), (.96, .27)): out += [line([(s * L * math.sin(t) ** 3, 1.12 * L * math.sin(t) ** 2 * math.cos(t)) for t in np.linspace(e, math.pi - e, 60)], .046) for s in (-1, 1)]
    return out + [line([(0, .24), (0, .94)], .046), line([(0, -.24), (0, -.94)], .046)]
# --- waves, matter, form
def packet(): return [line([(x, .86 * math.exp(-(x / .42) ** 2) * math.cos(x * 21)) for x in np.linspace(-.97, .97, 260)], .055)]
def two_slits():
    """One light, two openings: where the waves agree it is bright."""
    out = [line([(-.45, y0), (-.45, y1)], .07) for y0, y1 in ((-.95, -.36), (-.20, .20), (.36, .95))] + [line([(-.95, y), (-.60, y)], .032) for y in (-.56, -.28, 0, .28, .56)]
    for s in (-1, 1): out += [arc(-.45, s * .28, r, -1.05, 1.05, .028) for r in (.24, .44, .64, .84, 1.04)]
    return out + [line([(.78, y), (.98, y)], .085 * math.cos(y * 5.2) ** 2 + .012) for y in np.linspace(-.90, .90, 13)]
def orbital():
    lobe = lambda a: [(.94 * math.cos(t) ** 2 * math.cos(a + t * .62), .94 * math.cos(t) ** 2 * math.sin(a + t * .62)) for t in np.linspace(-math.pi / 2, math.pi / 2, 50)]; out = []
    for i in range(4): a = i * math.pi / 2 + math.pi / 4; out += [line(lobe(a), .060, True), line([(x * .60 + .10 * math.cos(a), y * .60 + .10 * math.sin(a)) for x, y in lobe(a)], .030, True)]
    return out + [cut(disc(0, 0, .13)), disc(0, 0, .085)]
def tesseract():
    q = [[(sx * a, sy * a) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))] for a in (.86, .40)]; return [line(q[0], .060, True), line(q[1], .060, True)] + [line([a, b], .046) for a, b in zip(*q)] + [disc(*p, .085) for k in q for p in k]
def koch():
    p = [P(.95, math.pi / 2 - i * T / 3) for i in range(4)]
    for _ in range(3):
        n = []
        for (x, y), (u, v) in zip(p[:-1], p[1:]): dx, dy = (u - x) / 3, (v - y) / 3; n += [(x, y), (x + dx, y + dy), (x + 1.5 * dx - .8660254 * dy, y + 1.5 * dy + .8660254 * dx), (x + 2 * dx, y + 2 * dy)]
        p = n + [p[-1]]
    return [line(p[:-1], .050, True), line([(x * .52, y * .52) for x, y in p[:-1]], .032, True), disc(0, 0, .10)]
def prism():
    out = [line([(0, .72), (-.62, -.52), (.62, -.52)], .070, True), line([(-.99, -.18), (-.30, .10)], .050)]; return out + [line([(-.26, .10), (.25, .16 - i * .05)], .022) for i in range(5)] + [line([(.28 + i * .02, .17 - i * .055), (.99, .22 - i * .20)], .038) for i in range(5)]
def solid(edges, w=.050): return [line([a, b], w) for a, b in edges]
def tetra(): a, b, c, d = (0, .92), (-.86, -.50), (.86, -.50), (.10, -.18); return solid(((a, b), (b, c), (c, a))) + solid(((a, d), (b, d), (c, d)), .034)
def cube(): p = [P(.92, math.pi / 6 + i * T / 6) for i in range(6)]; return [line(p, .055, True)] + solid([((0, 0), p[i]) for i in (0, 2, 4)]) + solid([((0, 0), p[i]) for i in (1, 3, 5)], .024)
def octa(): a, b, l, r, f, k = (0, .94), (0, -.94), (-.82, .06), (.82, -.06), (-.22, -.20), (.22, .20); return solid(((a, l), (a, r), (b, l), (b, r), (a, f), (b, f), (l, f), (f, r))) + solid(((l, k), (k, r), (a, k), (b, k)), .026)
def dodeca(): o, i = [P(.94, math.pi / 2 + k * T / 10) for k in range(10)], [P(.58, math.pi / 2 + k * T / 5) for k in range(5)]; return [line(o, .052, True), line(i, .052, True)] + solid([(i[k], o[2 * k]) for k in range(5)])
def icosa(): o, i = [P(.94, math.pi / 2 + k * T / 6) for k in range(6)], [P(.52, math.pi / 2 + k * T / 3) for k in range(3)]; return [line(o, .052, True), line(i, .052, True)] + solid([(i[k], o[(2 * k + j) % 6]) for k in range(3) for j in (-1, 0, 1)], .040)
def endless(): return [line([(.92 * math.cos(t) / (1 + math.sin(t) ** 2), 1.30 * math.sin(t) * math.cos(t) / (1 + math.sin(t) ** 2)) for t in np.linspace(0, T, 160)], w, True) for w in (.17,)] + [cut(line([(.92 * math.cos(t) / (1 + math.sin(t) ** 2), 1.30 * math.sin(t) * math.cos(t) / (1 + math.sin(t) ** 2)) for t in np.linspace(0, T, 160)], .045, True))]
def water():
    a = math.radians(104.5) / 2; h = [(.70 * math.sin(s * a), .30 - .70 * math.cos(a)) for s in (-1, 1)]; return [line([(0, .30), q], .10) for q in h] + [disc(0, .30, .36), cut(ring(0, .30, .24, .030))] + [s for q in h for s in (disc(*q, .24), cut(ring(*q, .14, .028)))] + [arc(0, .30, .56, -math.pi / 2 - a * .62, -math.pi / 2 + a * .62, .030)]
def medallion_b():
    """A triangle in a triangle around our own letter: a B in its diamond."""
    out = [line([(0, .98), (-.93, -.66), (.93, -.66)], .070, True), line([(0, .72), (-.70, -.53), (.70, -.53)], .026, True), ring(0, -.11, .40, .034), line([(0, -.62), (-.45, .16), (.45, .16)], .026, True), cut(area([(0, .36), (.30, -.11), (0, -.58), (-.30, -.11)])), line([(0, .30), (.25, -.11), (0, -.52), (-.25, -.11)], .046, True)]
    out += [line([(-.075, .06), (-.075, -.28)], .052)] + [line([(-.075, y0), (.02, y0), (.075, y0 - .04), (.075, y1 + .04), (.02, y1), (-.075, y1)], .048) for y0, y1 in ((.06, -.10), (-.10, -.28))]
    return out + [line([(s * .93, -.66), (0, -.11)], .022) for s in (-1, 1)] + [line([(0, .98), (0, .30)], .022)]
# nine parts of six signs; each part begins with a planet, and the third, sixth and ninth hold what belongs to Tesla
PL = lambda k: (k.capitalize(), lambda: planet(k))
RING = [PL("sun"), ("Flower of Life", flower_of_life), ("Golden spiral", golden_spiral), ("DNA", dna), ("Tetrahedron", tetra), ("Pleiades", pleiades),
        PL("mercury"), ("Sunflower", sunflower), ("Snow crystal", snow_crystal), ("Cube", cube), ("Comet", comet), ("Water", water),
        PL("venus"), ("Tesla coil", coil), ("Three-phase current", three_phase), ("Lightning", lightning), ("Magnet", dipole), ("Cassiopeia", cassiopeia),
        PL("earth"), ("Metatron's cube", metatron), ("Stonehenge", stonehenge), ("Octahedron", octa), ("Two slits", two_slits), ("Phases of the Moon", moon),
        PL("mars"), ("Hydrogen's light", spectrum), ("Pulsar map", pulsar_map), ("Eclipse", eclipse), ("Koch's curve", koch), ("Southern Cross", cross),
        PL("jupiter"), ("Turning magnetic field", turning_field), ("Wardenclyffe tower", tower), ("Antikythera wheels", gears), ("Dodecahedron", dodeca), ("Wave packet", packet),
        PL("saturn"), ("Saturn", saturn), ("Orbits", orbits), ("Orion", orion), ("Prism", prism), ("Icosahedron", icosa),
        PL("uranus"), ("Spiral galaxy", galaxy), ("Light cone", light_cone), ("Tesseract", tesseract), ("Ouroboros", ouroboros), ("Orbital", orbital),
        PL("neptune"), ("Three, six, nine", three_six_nine), ("Sri Yantra", sri_yantra), ("Hummingbird of Nazca", hummingbird), ("Endless", endless), ("The Plough", dipper)]
FIELD = {"atom": atom, "black hole": black_hole, "giza": giza, "eye": eye_pyramid}

# the words of the outer ring: the three laws of the money, and how much of it there will ever be
LAWS = ["NOTHING COMES FROM NOTHING", "ONE THING IS NOT IN TWO PLACES", "TIME GOES ONE WAY", "369 000 000"]
# one number for each of the nine parts; every digit shown is right (constants: CODATA 2022)
NUMBERS = ["π 3.14159265358979", "e 2.71828182845904", "φ 1.61803398874989", "c 299 792 458 m/s", "α^−^1 137.035 999", "H 1420.405 751 MHz", "h 6.626 070 15·10^−^3^4", "G 6.674 30·10^−^1^1", "369 000 000 · 3.69 %"]
LINES = ["(iγ^μ∂_μ − m)ψ = 0", "∇ × E = −∂B/∂t", "E = hν", "G_μ_ν = 8πG T_μ_ν / c^4", "S = k log W", "E = mc^2"]

def place(shapes, x, y, scale, turn=0.0, wide=1.0):
    """The same strokes somewhere else on the coin."""
    c, s = math.cos(turn), math.sin(turn); q = lambda p: (x + scale * (p[0] * wide * c - p[1] * s), y + scale * (p[0] * wide * s + p[1] * c))
    def one(k):
        if k[0] == "cut": return ("cut", one(k[1]))
        if k[0] == "line": return ("line", [q(p) for p in k[1]], k[2] * scale, k[3])
        if k[0] == "ring": return ("ring", *q(k[1:3]), k[3] * scale, k[4] * scale)
        if k[0] == "disc": return ("disc", *q(k[1:3]), k[3] * scale)
        return ("area", [q(p) for p in k[1]])
    return [one(k) for k in shapes]
def svg(shapes):
    """Paths for a viewBox of -100 -100 200 200. Class c takes away, l is a line, f a face."""
    n = lambda v: f"{v * 100:.1f}".rstrip("0").rstrip("."); out = []
    def one(k, c=""):
        if k[0] == "cut": return one(k[1], " c")
        if k[0] == "line": out.append(f'<path class="l{c}" stroke-width="{n(k[2])}" d="M' + "L".join(f"{n(x)} {n(-y)}" for x, y in k[1]) + ("Z" if k[3] else "") + '"/>')
        elif k[0] == "ring": out.append(f'<circle class="l{c}" stroke-width="{n(k[4])}" cx="{n(k[1])}" cy="{n(-k[2])}" r="{n(k[3])}"/>')
        elif k[0] == "disc": out.append(f'<circle class="f{c}" cx="{n(k[1])}" cy="{n(-k[2])}" r="{n(k[3])}"/>')
        else: out.append(f'<path class="f{c}" d="M' + "L".join(f"{n(x)} {n(-y)}" for x, y in k[1]) + 'Z"/>')
    for k in shapes: one(k)
    return "".join(out)

SS = 4
def draw(shapes, size, pad=1.06):
    """Coverage 0..1 of a sign in a square picture, drawn four times larger."""
    import cv2
    n = size * SS; m = np.zeros((n, n), np.uint8); k = n / 2 / pad
    q = lambda p: np.round((np.array(p, float) * (k, -k) + n / 2) * 16).astype(np.int32)
    def put(s, v):
        if s[0] == "cut": return put(s[1], 0)
        if s[0] == "line":
            p = np.array(s[1]); w = s[2] * k; cv2.polylines(m, [q(p)], s[3], v, max(1, int(round(w))), cv2.LINE_8, 4)
            for a in p[[0, -1]] if not s[3] else []: cv2.circle(m, tuple(int(x) for x in q(a)), int(w / 2 * 16), v, -1, cv2.LINE_8, 4)
        elif s[0] == "ring": cv2.circle(m, tuple(int(x) for x in q(s[1:3])), int(round(s[3] * k * 16)), v, max(1, int(round(s[4] * k))), cv2.LINE_8, 4)
        elif s[0] == "disc": cv2.circle(m, tuple(int(x) for x in q(s[1:3])), int(round(s[3] * k * 16)), v, -1, cv2.LINE_8, 4)
        elif s[0] == "area": cv2.fillPoly(m, [q(s[1])], v, cv2.LINE_8, 4)
    for s in shapes: put(s, 255)
    return m
if __name__ == "__main__":
    import cv2
    cells = [(n, f()) for n, f in RING] + [(n, f()) for n, f in FIELD.items()] + [('b', medallion_b())]; Z = 220; sheet = np.zeros((Z * 7, Z * 9), np.uint8)
    for i, (n, s) in enumerate(cells): sheet[i // 9 * Z:(i // 9 + 1) * Z, i % 9 * Z:(i % 9 + 1) * Z] = cv2.resize(draw(s, Z), (Z, Z), interpolation=cv2.INTER_AREA)
    cv2.imwrite("/home/claude/coinwork/symbols.png", sheet)
