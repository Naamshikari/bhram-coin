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
    r = 1 / 3 * .90; out = [ring(0, 0, .97, .05), ring(0, 0, .905, .022)]
    for i in range(-3, 4):
        for j in range(-3, 4):
            x, y = (i + j / 2) * r, j * r * math.sqrt(3) / 2
            if math.hypot(x, y) < 2.01 * r: out.append(ring(x, y, r, .026))
    return out

def metatron():
    r = .185; c = [(0, 0)] + [P(.385, a) for a in np.arange(6) / 6 * T + math.pi / 2] + [P(.77, a) for a in np.arange(6) / 6 * T + math.pi / 2]
    out = [line([c[i], c[j]], .014) for i in range(13) for j in range(i)]
    return out + [ring(x, y, r, .034) for x, y in c]

def sri_yantra():
    """Nine interlocking triangles by the classical rule: the height in 48 parts."""
    R = .80; y = lambda n: R - 2 * R * n / 48; L = [6, 12, 17, 20, 23, 27, 30, 36, 42]; trim = [3, 5, 0, 16, 18, 16, 0, 4, 3]
    apex = [y(L[5]), y(L[8]), -R, y(L[7]), y(L[6]), y(L[1]), R, y(L[0]), y(L[2])]
    full = lambda i: math.sqrt(R * R - y(L[i]) ** 2)
    half = [full(i) * (1 - trim[i] / 24) for i in range(9)]
    side = lambda j, q: half[j] * (q - apex[j]) / (y(L[j]) - apex[j])                      # half-width of triangle j at height q
    for _ in range(60):                                                                 # corners come to lie exactly on a side of another triangle
        for i in range(9):
            if trim[i]:
                q = y(L[i]); near = [side(j, q) for j in range(9) if j != i and min(y(L[j]), apex[j]) < q < max(y(L[j]), apex[j])]
                near = [n for n in near if n > .03]
                if near: half[i] += (min(near, key=lambda n: abs(n - half[i])) - half[i]) * .5
    out = []
    for i in range(9):
        w = half[i]; out.append(line([(-w, y(L[i])), (w, y(L[i])), (0, apex[i])], .021, True))
    return out + [ring(0, 0, R + .03, .03), ring(0, 0, .97, .045), disc(0, (y(20) + y(23)) / 2 - .012, .026)] + [line([P(R + .055, a - .09), P(.945, a), P(R + .055, a + .09)], .018) for a in np.arange(16) / 16 * T]

def ouroboros():
    """The snake that eats its tail."""
    n = 220; a0, a1 = math.radians(112), math.radians(112 + 338); out, inn = [], []
    for i in range(n + 1):
        t = i / n; a = a0 + (a1 - a0) * t; w = .035 + .125 * min(1, t * 2.6) ** .8 * (1 - .25 * max(0, t - .8) / .2)
        out.append(P(.76 + w, a)); inn.append(P(.76 - w, a))
    body = [area(out + inn[::-1])]
    for i in range(1, 27):
        t = .10 + i * .0325; a = a0 + (a1 - a0) * t; w = (.035 + .125 * min(1, t * 2.6) ** .8) * .80
        pts = [P(.76 + w * s, a + .055 * (1 - s * s)) for s in np.linspace(-1, 1, 15)]; body.append(cut(line(pts, .020)))
    c, s = math.cos(a1), math.sin(a1); tx, ty = -s, c   # head looks along the tangent
    H = lambda u, v: (.76 * c + u * tx + v * c, .76 * s + u * ty + v * s)
    head = [H(-.05, .13), H(.06, .185), H(.19, .175), H(.33, .09), H(.36, .02), H(.20, .005), H(.36, -.03), H(.31, -.09), H(.18, -.165), H(.05, -.17), H(-.05, -.13)]
    return body + [cut(line(head, .06, True)), area(head), cut(disc(*H(.15, .085), .028))]

def hummingbird():
    """After the lines on the Nazca plain: one line, never crossing itself."""
    h = [(1.0, .012), (.42, .030), (.33, .085), (.22, .085), (.165, .045)]                       # beak, head, neck
    w = []                                                                                     # wing feathers, long to short
    for i, (x, l) in enumerate([(.13, .86), (.045, .93), (-.04, .88), (-.125, .74), (-.21, .55)]):
        w += [(x, .13 + .02 * (i % 2)), (x - .02 - .05 * i / 4, l), (x - .062 - .05 * i / 4, l), (x - .047, .13)]
    t = [(-.34, .075), (-.42, .20), (-.455, .18), (-.43, .075), (-.60, .055), (-.93, .185), (-.955, .15), (-.70, .035), (-1.0, .055), (-1.0, .0)]
    up = h + w + t; return [line(up + [(x, -y) for x, y in up[::-1]], .024, True)]

def stonehenge():
    """The plan: thirty sarsens under their ring of lintels, bluestones, five trilithons, the altar stone."""
    def stone(r, a, w, d): c, s = math.cos(a), math.sin(a); return area([(r * c + u * c - v * s, r * s + u * s + v * c) for u, v in ((-d, -w), (d, -w), (d, w), (-d, w))])
    axis = math.radians(40); out = [ring(0, 0, .97, .022)]
    out += [stone(.80, axis + (i + .5) / 30 * T, .055, .034) for i in range(30)] + [ring(0, 0, .80, .016)]
    out += [disc(*P(.62, i / 40 * T), .017) for i in range(40)]
    for d, r in ((180, .40), (128, .41), (232, .41), (82, .43), (278, .43)):
        a = axis + math.radians(d); out += [stone(r, a - .20, .062, .038), stone(r, a + .20, .062, .038)]
    out += [disc(*P(.235, axis + math.radians(d)), .017) for d in range(60, 301, 20)]
    return out + [stone(.10, axis + math.pi, .11, .026), disc(*P(.97, axis), .05)]

def saturn():
    tilt = math.radians(20); c, s = math.cos(tilt), math.sin(tilt)
    out = [disc(0, 0, .43)] + [cut(oval(.43, .10, tilt, .016, x=-s * y, y=c * y, span=(math.pi, T))) for y in (.12, .26)]
    for a, b, w in ((.96, .27, .070), (.80, .21, .046), (.67, .165, .030)):
        out += [cut(oval(a, b, tilt, w + .05, span=(math.pi, T))), oval(a, b, tilt, w, span=(math.pi - .28 * (.96 / a) ** .5, T + .28 * (.96 / a) ** .5))]
    return out + [star(.62, .68, .12), star(-.68, -.60, .09)]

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
    g = (1 + 5 ** .5) / 2; w, h = 1.86, 1.86 / g; x, y = -w / 2, -h / 2; out = [line([(x, y), (x + w, y), (x + w, y + h), (x, y + h)], .022, True)]; sp = []
    for i in range(9):
        k = i % 4
        if k == 0: q = h; c, a = (x + q, y), (math.pi, math.pi / 2); cutl = [(x + q, y), (x + q, y + h)]; x += q; w -= q
        elif k == 1: q = w; c, a = (x, y + h - q), (math.pi / 2, 0); cutl = [(x, y + h - q), (x + w, y + h - q)]; h -= q
        elif k == 2: q = h; c, a = (x + w - q, y + h), (0, -math.pi / 2); cutl = [(x + w - q, y), (x + w - q, y + h)]; w -= q
        else: q = w; c, a = (x + w, y + q), (-math.pi / 2, -math.pi); cutl = [(x, y + q), (x + w, y + q)]; y += q; h -= q
        if q > .06: out.append(line(cutl, .016))
        sp += [(c[0] + q * math.cos(t), c[1] + q * math.sin(t)) for t in np.linspace(*a, 24)]
    return out + [line(sp, .050)]

PULSARS = [  # galactic longitude, period in seconds
    (263.6, .0893), (184.6, .0331), (228.9, .2531), (47.4, .2265), (145.0, .7145), (197.0, .5307), (98.4, .5385), (68.1, .5580), (52.4, .3587),
    (14.1, .3877), (342.6, .8297), (313.9, .2634), (302.1, .3885), (183.9, 3.7455)]
def pulsar_map():
    """Fourteen pulsars seen from the Sun, at their true directions; ticks give each period in binary."""
    out = [disc(0, 0, .035)]
    for i, (l, p) in enumerate(PULSARS):
        a = math.radians(l); r = .52 + .40 * ((i * 5) % 14) / 13; out.append(line([P(.07, a), P(r, a)], .020))
        bits = bin(int(round(p * 1000)))[2:]
        for k, b in enumerate(bits):
            q = r - .035 - k * .036
            if q < .16: break
            c, s = math.cos(a), math.sin(a); e = .034 if b == "1" else .012; out.append(line([(q * c - e * s, q * s + e * c), (q * c + e * s, q * s - e * c)], .014))
    return out + [line([(0, 0), (.98, 0)], .012)]

def tree_of_life():
    n = [(0, .86), (.42, .60), (-.42, .60), (.42, .10), (-.42, .10), (0, -.12), (.42, -.40), (-.42, -.40), (0, -.60), (0, -.88)]
    e = [(0, 1), (0, 2), (0, 5), (1, 2), (1, 5), (1, 3), (2, 5), (2, 4), (3, 4), (3, 5), (3, 6), (4, 5), (4, 7), (5, 6), (5, 8), (5, 7), (6, 7), (6, 8), (6, 9), (7, 8), (7, 9), (8, 9)]
    out = [line([n[a], n[b]], .030) for a, b in e]
    for x, y in n: out += [cut(disc(x, y, .125)), ring(x, y, .105, .036), disc(x, y, .038)]
    return out

def three_six_nine():
    """Doubling runs 1 2 4 8 7 5 and never meets 3, 6, 9; those three stand apart."""
    p = {i: P(.78, math.pi / 2 - i / 9 * T) for i in range(1, 10)}
    out = [ring(0, 0, .97, .040), ring(0, 0, .78, .018), line([p[i] for i in (1, 2, 4, 8, 7, 5)], .018, True), line([p[3], p[6], p[9]], .050, True)]
    for i, q in p.items(): out += [cut(disc(*q, .085 if i % 3 == 0 else .06)), disc(*q, .062 if i % 3 == 0 else .036)]
    return out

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

RING = [("Flower of Life", flower_of_life), ("Saturn", saturn), ("Metatron's cube", metatron), ("Ouroboros", ouroboros), ("Golden spiral", golden_spiral),
        ("Stonehenge", stonehenge), ("DNA", dna), ("Sri Yantra", sri_yantra), ("Spiral galaxy", galaxy), ("Three, six, nine", three_six_nine),
        ("Hummingbird of Nazca", hummingbird), ("Pulsar map", pulsar_map), ("Tree of life", tree_of_life), ("Antikythera wheels", gears)]
FIELD = {"atom": atom, "black hole": black_hole, "giza": giza, "eye": eye_pyramid}

# --- the script of the outer ring --------------------------------------------
# Each letter is its place in the alphabet, written with five strokes on a stem:
# 16 and 8 hang from the top, 4 crosses the middle, 2 and 1 stand at the foot.
def letter(ch, w=.105):
    n = ord(ch) - 64; out = [line([(0, -1), (0, 1)], w * 1.25)]; s = .62
    for bit, stroke in ((16, [(0, 1), (-s, .52)]), (8, [(0, 1), (s, .52)]), (4, [(-s * .8, 0), (s * .8, 0)]), (2, [(-s, -.52), (0, -1)]), (1, [(s, -.52), (0, -1)])):
        if n & bit: out.append(line(stroke, w))
    return out
LAWS = ["NOTHING COMES FROM NOTHING", "ONE THING IS NOT IN TWO PLACES", "TIME GOES ONE WAY"]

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
    cells = [(n, f()) for n, f in RING] + [(n, f()) for n, f in FIELD.items()]; Z = 380; sheet = np.zeros((Z * 3, Z * 6), np.uint8)
    for i, (n, s) in enumerate(cells): sheet[i // 6 * Z:(i // 6 + 1) * Z, i % 6 * Z:(i % 6 + 1) * Z] = cv2.resize(draw(s, Z), (Z, Z), interpolation=cv2.INTER_AREA)
    cv2.imwrite("/home/claude/coinwork/symbols.png", sheet)
    row = np.hstack([cv2.resize(draw(letter(c), 140), (140, 140), interpolation=cv2.INTER_AREA)[:, 25:115] for c in "TIMEGOESONEWAY"]); cv2.imwrite("/home/claude/coinwork/letters.png", row)
