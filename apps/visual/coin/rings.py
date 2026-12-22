"""Everything on the coin except the figure, as one exact plan.

  words   turns with the clock: the three laws and the supply, over 369 marks
  walls   turns against it: signs from Egyptian walls, on a deep ground of its own colour
  sky     turns with it, slower: the universe and Tesla in nine parts; 3, 6 and 9 divide it into three
  field   does not move: geometry, five rings of small numbers, worn ground like rock
  discs   stand above all of it and hold the rings: see DISCS

Heights are in coin radii. A bevel is the true distance to the outline, so a thin line
becomes a roof and a wide one a flat top with sloping sides."""
import math
import os
import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFont
import egypt
from symbols import *
WORK = os.environ.get("COIN_WORK", "/home/claude/coinwork"); WORDS = WORK + "/Mona-Sans-BoldWide.ttf"; MATH = "/usr/share/fonts/truetype/dejavu/DejaVuMathTeXGyre.ttf"; PLAIN = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
RIM = .957
R1, R2, R3 = (.900, .951), (.806, .894), (.676, .800)      # words, walls, sky: inside, outside
FIELD_R = .669
N = int(os.environ.get("COIN_N", 2560)); K = N / 2; SUB = 2; U = K * SUB; C2 = N * SUB / 2                # pixels across; pixels in a radius; masks are drawn twice as large
def canvas(): return np.zeros((N * SUB, N * SUB), np.uint8)
def put(m, shapes):
    q = lambda p: np.round((np.array(p, float) * (U, -U) + C2) * 16).astype(np.int32)
    def one(s, v):
        if s[0] == "cut": return one(s[1], 0)
        if s[0] == "line":
            w = max(1, int(round(s[2] * U))); cv2.polylines(m, [q(s[1])], s[3], v, w, cv2.LINE_8, 4)
            if not s[3]:
                for a in (s[1][0], s[1][-1]): cv2.circle(m, tuple(int(x) for x in q(a)), int(w * 8), v, -1, cv2.LINE_8, 4)
        elif s[0] == "ring": cv2.circle(m, tuple(int(x) for x in q(s[1:3])), int(round(s[3] * U * 16)), v, max(1, int(round(s[4] * U))), cv2.LINE_8, 4)
        elif s[0] == "disc": cv2.circle(m, tuple(int(x) for x in q(s[1:3])), int(round(s[3] * U * 16)), v, -1, cv2.LINE_8, 4)
        else: cv2.fillPoly(m, [q(s[1])], v, cv2.LINE_8, 4)
    for s in shapes: one(s, 255)
def clear(m, shapes):
    """Takes everything away under some shapes, so that signs do not run into each other."""
    t = canvas(); put(t, shapes); m[t > 0] = 0
def bevel(m, width, high, soft=.35):
    """Height of a raised shape with sloping sides, rounded where slope meets top."""
    t = cv2.distanceTransform(m, cv2.DIST_L2, 5); t *= 1 / (U * width); np.minimum(t, 1, out=t)
    for y in range(0, len(t), 512): q = t[y:y + 512]; t[y:y + 512] = np.where(q < 1 - soft, q / (1 - soft / 2), 1 - (1 - q) ** 2 / (2 * soft) / (1 - soft / 2))
    return (cv2.resize(t, (N, N), interpolation=cv2.INTER_AREA) * high).astype(np.float32)
def carved(body, cut, k=1.0):
    """A sign as a sculptor leaves it: a steep crisp edge, a full rounded body, and its inner lines cut deep and clean."""
    edge = bevel(body, .0030, .0125 * k, .45); full = cv2.distanceTransform(body, cv2.DIST_L2, 5); full *= 1 / (U * .020); np.minimum(full, 1, out=full); np.sqrt(full, out=full); cv2.GaussianBlur(full, (0, 0), .0022 * U, dst=full); full[body == 0] = 0
    b = edge + cv2.resize(full, (N, N), interpolation=cv2.INTER_AREA).astype(np.float32) * .0125 * k; cut = cv2.dilate(cut, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (3, 3)), iterations=max(1, round(N / 2560))); cu = bevel(cut, .0016, .0095 * k, .3)
    return b, np.minimum(cu, b * .62)
X = ((np.arange(N, dtype=np.float32) + .5 - N / 2) / K)[None]; Y = -X.T; R = np.hypot(X, Y)
step = lambda a, b, x: (lambda t: t * t * (3 - 2 * t))(np.clip((x - a) / (b - a), 0, 1))
band = lambda a, b, s: np.clip((R - a) / s, 0, 1) * np.clip((b - R) / s, 0, 1)
_f = {}
def font(path, px): k = (path, max(6, int(px))); _f[k] = _f.get(k) or ImageFont.truetype(*k); return _f[k]
_has = {}
def has(path, ch):
    if path not in _has:
        from fontTools.ttLib import TTFont; _has[path] = set(TTFont(path).getBestCmap())
    return ord(ch) in _has[path]
def letters(body, size, path, track):
    """^x raises x, _x lowers it. A letter the type does not have comes from the plain one."""
    run, i = [], 0
    while i < len(body):
        k = body[i] in "^_"; c = body[i + k]; run.append((c, .66 if k else 1.0, {"^": .34, "_": -.18}[body[i]] if k else 0.0, path if has(path, c) else PLAIN)); i += 1 + k
    px = size * U; return run, [font(p, px * k).getlength(c) + track * px for c, k, _, p in run], px
def width(body, size, path=WORDS, track=0.0): return sum(letters(body, size, path, track)[1]) / U
def text(m, body, r, size, t0, path=WORDS, track=0.0, bold=0, start=False):
    """Type along a circle, one letter at a time; t0 is its middle (or its start)."""
    run, adv, px = letters(body, size, path, track); a = t0 + (0 if start else sum(adv) / 2 / (r * U)); B = int(px * 2.2) + 4; h = B / 2
    for (c, k, lift, p), w in zip(run, adv):
        t = a - w / 2 / (r * U); a -= w / (r * U)
        if c == " ": continue
        fx, fy = C2 + r * U * math.cos(t) - h, C2 - r * U * math.sin(t) - h; ix, iy = math.floor(fx), math.floor(fy); g = Image.new("L", (B, B), 0)
        ImageDraw.Draw(g).text((h, h + px * (.35 - lift)), c, font=font(p, px * k), fill=255, anchor="ms", stroke_width=bold, stroke_fill=255); g = np.asarray(g.rotate(math.degrees(t) - 90, resample=Image.BICUBIC, center=(h, h), translate=(fx - ix, fy - iy)))
        if ix < 0 or iy < 0 or ix + B > len(m) or iy + B > len(m): continue
        v = m[iy:iy + B, ix:ix + B]; v[g > 120] = 255
def rock(seed, scale, octaves=5):
    g = np.random.default_rng(seed); out = np.zeros((N, N), np.float32); amp = 1.0
    for o in range(octaves): k = max(4, int(scale * 2 ** o)); out += amp * cv2.resize(g.normal(size=(k, k)).astype(np.float32), (N, N), interpolation=cv2.INTER_CUBIC); amp *= .55
    return out / out.std()

# --- numbers without end: each is worked out here, so every digit is right --------------------------------------------------
def digits(name, n):
    from decimal import Decimal as D, getcontext
    getcontext().prec = n + 20
    if name == "pi":
        v = 4 * (4 * _arctan(5, n + 15) - _arctan(239, n + 15))
    elif name == "e":
        v = D(1); t = D(1)
        for i in range(1, n): t /= i; v += t
    else: v = (1 + D(5).sqrt()) / 2
    return str(v)[:n + 2]
def _arctan(x, prec):
    from decimal import Decimal as D
    p = D(1) / x; s = p; k = 1; lim = D(10) ** -prec
    while abs(p) > lim: p /= -x * x; k += 2; s += p / k
    return s
def primes(n): return [p for p in range(2, n) if all(p % q for q in range(2, int(p ** .5) + 1))]
def _fib(n):
    o = [1, 1]
    while len(o) < n: o.append(o[-1] + o[-2])
    return o

# --- what stands above the rings: x, y, radius, height, sign ------------------------------------------------------------------
G = lambda *codes: ("walls", codes)
DISCS = [(-.405, -.615, .142, .040, atom), (.405, -.615, .142, .040, black_hole), (-.868, .000, .074, .016, G("G17")), (.868, .000, .074, .016, G("L1")), (-.602, .602, .052, .012, eclipse), (.602, .602, .052, .012, moon),
         (-.215, -.735, .052, .014, light_cone), (.215, -.735, .052, .014, galaxy), (-.508, -.402, .066, .010, turning_field), (.508, -.402, .066, .010, saturn), (-.545, -.165, .108, .006, metatron), (-.345, .535, .138, .012, giza)]
PLATES = [([(.33, .720), (.187, .425), (.473, .425)], .012, eye_pyramid, (.33, .553, .140)), ([(.560, -.018), (.438, -.232), (.682, -.232)], .006, medallion_b, (.560, -.158, .112))]
def words(m):
    r = .9295; size = .0448; bold = max(1, round(.0008 * U)); wide = lambda t, tr: math.degrees((width(t, size, WORDS, tr) - tr * size) / r); L = LAWS; mark = lambda d: put(m, place([ring(0, 0, .74, .26), disc(0, 0, .30)] + [disc(s * 1.7, 0, .24) for s in (-1, 1)], r * math.sin(math.radians(d)), r * math.cos(math.radians(d)), .0112, -math.radians(d)))
    def row(parts, a, b, tr):
        """Words from a to b, degrees clockwise from the top, with a small sun wherever a law ends."""
        g = (b - a - sum(wide(t, tr) for t in parts)) / max(1, len(parts) - 1)
        for i, t in enumerate(parts):
            w = wide(t, tr); text(m, t, r, size, math.pi / 2 - math.radians(a + w / 2) - tr * size / 2 / r, WORDS, tr, bold); a += w
            if i < len(parts) - 1: mark(a + g / 2); a += g
    # the scarab and the owl lie over this ring; the space between two words is under them, so no letter is lost
    top = wide(L[0], .60) / 2; one, thing = L[1].split(" IS "); d, z = L[3].split(" ", 1)
    row([L[0]], -top, top, .60); row(["IS " + thing, L[2], d], 95.6, 264.2, .745)
    w = wide(one, .60); row([one], 84.2 - w, 84.2, .60); mark((top + 84.2 - w) / 2); w = wide(z, .72); row([z], 275.8, 275.8 + w, .72); mark((360 - top + 275.8 + w) / 2)
    for i in range(369): t = math.pi / 2 - i / 369 * math.tau; l = .0072 if i % 41 == 0 else .0052 if i % 9 == 0 else .0034; put(m, [line([((.9035 + q) * math.cos(t), (.9035 + q) * math.sin(t)) for q in (0, l)], .0020)])
NINE = .150                                                    # the nine stands beside the hood, which would hide it at the very top
def sky(m, signs):
    """Nine parts. Above, one number of nature; below, six signs. 3, 6 and 9 stand between them at full height."""
    up, low = .7755, .7205; node = .118
    for k in range(9):
        t = math.pi / 2 - k / 9 * math.tau - (NINE if k == 0 else 0); c = 3 if k == 3 else 6 if k == 6 else 9 if k == 0 else None; at = lambda rr, a: (rr * math.cos(a), rr * math.sin(a)); wide = lambda q: node / 2 if q % 3 == 0 else .020
        if c: text(signs, str(c), .738, .128, t, WORDS, 0, bold=max(1, round(.0008 * U))); put(m, [line([at(rr, t + s * .064 / .738) for rr in (.687, .789)], .0030) for s in ((-1,) if k == 0 else (-1, 1))])
        else: put(m, [line([at(rr, t) for rr in (.687, .725)], .0030), line([at(rr, t) for rr in (.751, .789)], .0030)] + place([area([(0, 1), (.62, 0), (0, -1), (-.62, 0)])], *at(.738, t), .0105, t - math.pi / 2))
        a0, a1 = t - wide(k) / .738 - .008, math.pi / 2 - (k + 1) / 9 * math.tau + wide(k + 1) / .738 + .008; n = NUMBERS[k]; mid = (a0 + a1) / 2; z = min(.0330, .0330 * ((a0 - a1) * up - .012) / width(n, .0330)); w = width(n, z); text(m, n, up, z, mid)
        for s in (-1, 1):                                          # the room beside a number is ruled like a scale
            e = mid + s * (w / 2 + .012) / up; f = a0 if s > 0 else a1; cnt = int(abs(f - e) * up / .0082)
            for i in range(cnt + 1): q = e + (f - e) * i / max(1, cnt); put(m, [line([at(up - (.012 if i % 3 == 0 else .007), q), at(up + (.012 if i % 3 == 0 else .007), q)], .0022)])
        put(m, [line([at(.7575, a) for a in np.linspace(a0, a1, 40)], .0022)]); p = (a0 - a1) / 6
        for i in range(6): a = a0 - (i + .5) * p; put(signs, place(RING[(k * 6 + i) % 54][1](), *at(low, a), min(.0335, p * low * .485), a - math.pi / 2))
def geometry(m):
    """The construction: circles in the ratio of the golden section, a hexagram and a square drawn through them, and lines from disc to disc."""
    at = lambda rr, d: (rr * math.cos(math.radians(d)), rr * math.sin(math.radians(d))); w = .0024; g = (5 ** .5 - 1) / 2
    for rr in (.660, .628, .597, .566, .535, .504, .473, .442, .4105): put(m, [ring(0, 0, rr, .0017)])
    put(m, [line([at(.660, 90 + i * 120) for i in range(3)], w, True), line([at(.660, -90 + i * 120) for i in range(3)], w, True), line([at(.660, 45 + i * 90) for i in range(4)], w, True)] + [ring(*at(.330, i * 60), .330, w) for i in range(6)] + [line([at(.2, i * 30), at(.660, i * 30)], w) for i in range(12)])
def small(m):
    """Five rings of numbers in the ground, all of them right."""
    rows = [(.644, digits("pi", 260)), (.6125, digits("e", 250)), (.5815, "  ".join(map(str, primes(520)))), (.5505, digits("phi", 230)), (.5195, "  ".join(map(str, _fib(30)))), (.4885, "  ".join(str(2 ** i) for i in range(28))), (.4575, "   ".join(LINES * 2)), (.4265, "369  ".join(["", " 3+6+9=18  1+8=9  ", " 3·6·9=162  1+6+2=9  ", " 369=9·41  ", " "]) * 2)]
    for r, body in rows:
        size = .0205; n = len(body)
        while width(body[:n], size, WORDS, .16) > math.tau * r - .02 and n > 10: n -= 1
        text(m, body[:n].rstrip(), r, size, math.pi / 2 + .30, WORDS if r != .4575 else MATH, .16, 0, True)
def build():
    H = np.zeros((N, N), np.float32); raised = np.zeros((N, N), np.float32); ground = np.zeros((N, N), np.float32)
    def lay(m, w, h, up=1.0, soft=.35):
        nonlocal raised; b = bevel(m, w, h, soft); H[:] += b; raised = np.maximum(raised, np.clip(b / h, 0, 1) * up)
    floor = {R1: -.0190, R2: -.0290, R3: -.0225}; H[:] = -.040
    for (a, b), f in floor.items():
        q = band(a, b, .0028); wall = band(a + .0046, b - .0046, .0030); H[:] = np.where(q > 0, -.040 + q * .035 + wall * (f + .005), H); raised = np.maximum(raised, q * (1 - wall))
    a, b = R2; ground = band(a + .0068, b - .0068, .0015); deep = ground * rock(5, 90) * .00055                      # the deep ground, worked with the punch
    wavy = np.sin(np.arctan2(Y, X) * 369) * np.sin((R - a) * 900); deep += ground * wavy * .0006; worn = band(R3[0] + .006, R3[1] - .006, .002) * rock(6, 120) * .00022
    m = canvas(); words(m); lay(m, .0040, .0190, soft=.75)
    body, cut, n, gap = egypt.carve(N * SUB, U, .850, .0705); print("walls:", n, "places, gap", round(gap, 4)); b, cu = carved(body, cut); H += b - cu + deep * (1 - np.clip(b / .004, 0, 1)); raised = np.maximum(raised, np.clip(b / .016, 0, 1) - np.clip(cu / .006, 0, 1)); del body, cut
    for q in (R2[0] + .0076, R2[1] - .0076):                       # a row of pearls on either side
        m = canvas(); n = int(math.tau * q / .0085); put(m, [disc(q * math.cos(i / n * math.tau), q * math.sin(i / n * math.tau), .0026) for i in range(n)]); lay(m, .0024, .0070)
    m = canvas(); s = canvas(); sky(m, s); lay(m, .0022, .0120); s = cv2.dilate(s, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (3, 3)), iterations=max(1, int(.0004 * U))); lay(s, .0030, .0185, soft=.8); H += worn * (1 - np.clip(raised, 0, 1))
    # the field
    inside = R < FIELD_R; H = np.where(inside, -.0170, H); rough = rock(9, 26, 7) * .00085 + np.minimum(rock(12, 14, 6), 0) * .0016; H += inside * rough; H += .0090 * np.clip(1 - np.abs(R - (FIELD_R - .0045)) / .0042, 0, 1); raised = np.maximum(raised, np.clip(1 - np.abs(R - (FIELD_R - .0045)) / .0042, 0, 1))
    m = canvas(); geometry(m); lay(m, .0011, .0040, .55); m = canvas(); small(m); lay(m, .0012, .0042, .60)
    return H, raised, ground
def medals():
    """Discs and plates over everything: height, how raised, where, and the ground inside them."""
    H = np.full((N, N), -9., np.float32); raised = np.zeros((N, N), np.float32); m = canvas(); body, cut = canvas(), canvas()
    for x, y, q, z, sig in DISCS:
        d = q - np.hypot(X - x, Y - y); on = d > 0; e = max(.0065, q * .085); lip = np.sqrt(np.clip(1 - ((d - e / 2) / (e / 2)) ** 2, 0, 1)); h = z + np.where(d < e, .0085 * lip - .004, -.0065); H = np.where(on, h, H); raised = np.where(on, np.where(d < e, lip, 0), raised); inner = q - e
        if q > .1: H += on * .0022 * np.clip(1 - np.abs(d - e - .0085) / .0016, 0, 1)
        c = np.hypot(X - x, Y - y); turned = np.sin(c * 1150) * .5 + np.sin(np.arctan2(Y - y, X - x) * (72 if q > .1 else 45) + c * 60) * .5; H += (d > e + .002) * turned * .00055      # engine-turned ground
        if isinstance(sig, tuple):
            for c in sig[1]: b = egypt.sign(c)[0]; s = inner * 1.52 / math.hypot(b.shape[0] - 40, b.shape[1] - 40) * 1.12; egypt.stamp(c, body, cut, C2 + x * U, C2 - y * U, s * U, 0)
        else: put(m, place(sig(), x, y - (.010 if sig is giza else 0), inner * (.80 if q > .1 else .90)))
        if q > .1:                                               # degrees around the large ones
            put(m, [line([(x + (inner - .0125 + dr) * math.cos(t), y + (inner - .0125 + dr) * math.sin(t)) for dr in (0, .0055 if i % 9 else .0085)], .0018) for i, t in enumerate(np.arange(81) / 81 * math.tau + math.pi / 2)])
    for poly, z, sig, at in PLATES:
        t = canvas(); put(t, [area(poly)]); d = cv2.resize(cv2.distanceTransform(t, cv2.DIST_L2, 5), (N, N), interpolation=cv2.INTER_AREA) / U; on = d > 0; e = .0075; lip = np.sqrt(np.clip(1 - ((d - e / 2) / (e / 2)) ** 2, 0, 1)); H = np.where(on, z + np.where(d < e, .0085 * lip - .004, -.0065), H); raised = np.where(on, np.where(d < e, lip, 0), raised)
        k = canvas(); put(k, place(sig(), *at)); k[t == 0] = 0; m |= k
    b = bevel(m, .0032, .0110); on = H > -1; H += on * b; raised = np.maximum(raised, on * np.clip(b / .011, 0, 1)); b, cu = carved(body, cut, .8); H += on * (b - cu); raised = np.maximum(raised, on * (np.clip(b / .013, 0, 1) - np.clip(cu / .006, 0, 1))); return H, np.clip(raised, 0, 1)
if __name__ == "__main__":
    H, raised, ground = build(); mH, mr = medals(); np.savez_compressed(WORK + "/rings.npz", h=H.astype(np.float16), raised=(np.clip(raised, 0, 1) * 255).astype(np.uint8), ground=(ground * 255).astype(np.uint8), mh=mH.astype(np.float16), mr=(mr * 255).astype(np.uint8)); print("rings", H.min(), H.max())
