"""Band A: signs from the walls of temples and pyramids, each carved as a body with its inner lines cut in.

The outlines come from Noto Sans Egyptian Hieroglyphs (OFL), named by Gardiner's list. What can be read, and is right:
  LIFE      ankh, wedja, seneb: life, prosperity, health
  SOUNDS    the signs for one sound each, in the order scholars use
  POWERS    1, 10, 100, 1 000, 10 000, 100 000, 1 000 000
  THREE     369: three coils, six hobbles, nine strokes
  NAME      in a ring, as names were written: b, h, r, a, m
  LORD      neb tawy, lord of the two lands
The GREAT signs are gods, animals and things of the sky; they stand for themselves and no sentence is claimed."""
import math
import re
import unicodedata
import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFont
from pathlib import Path
FONT = str(Path(__file__).resolve().parent.parent / "fonts/noto-hieroglyphs.ttf")
LIFE = ["S34", "U28", "S29"]
SOUNDS = ["G1", "M17", ("M17", "M17"), "D36", "G43", "D58", "Q3", "I9", "G17", ["N35", "D21"], "O4", "V28", ["Aa1", "F32"], ["O34", "N37"], "N29", ["V31", "W11"], ["X1", "V13"], "D46", "I10"]
POWERS = ["Z1", "V20", "V1", "M12", "D50", "I8", "C11"]
THREE = [("V1",) * 3, [("V20",) * 3] * 2, [("Z1",) * 3] * 3]
NAME = ["D58", ["O4", "D21"], "G1", "G17"]
LORD = [["V30", "N16", "N16"]]
GREAT1 = ["N5", "L1", "D10", "G5", "O24", "N14", "G26", "E23", "R11", "S40"]
GREAT2 = ["N8", "G31", "I12", "M9", "C6", "O25", ["N1", "N14"], "P3", "C3", "H6", "F35", "S38", "S45"]
GREAT3 = ["N27", "E26", "R4", "G14", "N11", "C2", "K1", "E34", "R8", "I3", "N28", "E1", "M4", "W19"]
OPEN = {"S34", "V10", "V13", "V28", "S38", "F32", "S39"}          # loops one can look through
P = 420; _memo = {}
def sign(code):
    """The sign as two pictures: its body, and the lines cut into it."""
    if code in _memo: return _memo[code]
    m = re.match(r"([A-Z][a-z]?)(\d+)", code); ch = unicodedata.lookup(f"EGYPTIAN HIEROGLYPH {m[1].upper()}{int(m[2]):03d}")
    f = ImageFont.truetype(FONT, P); b = f.getbbox(ch); im = Image.new("L", (b[2] - b[0] + 40, b[3] - b[1] + 40), 0); ImageDraw.Draw(im).text((20 - b[0], 20 - b[1]), ch, font=f, fill=255)
    ink = (np.asarray(im) > 110).astype(np.uint8); n, lab = cv2.connectedComponents(1 - ink, connectivity=4); out = np.zeros(n, bool); out[np.unique(np.concatenate([lab[0], lab[-1], lab[:, 0], lab[:, -1]]))] = True; out[lab[ink > 0]] = False
    outside = out[lab] & (ink == 0); near = cv2.dilate(outside.astype(np.uint8), np.ones((3, 3), np.uint8), iterations=11) > 0; first = np.zeros(n, bool); first[np.unique(lab[near & (ink == 0)])] = True
    hole = (ink == 0) & ~first[lab] & (code in OPEN); body = ~outside & ~hole; d = cv2.distanceTransform(body.astype(np.uint8), cv2.DIST_L2, 5); cuts = (ink > 0) & (d > 9)
    if not (body & (ink == 0)).any(): body = cv2.dilate(ink, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (15, 15))) > 0; cuts[:] = False      # drawn with one line: a rope
    _memo[code] = (body.astype(np.uint8) * 255, cuts.astype(np.uint8) * 255); return _memo[code]
def stamp(code, body, cut, X, Y, q, t):
    """One sign on the plate: centre in pixels, scale, turn."""
    for src, dst in zip(sign(code), (body, cut)):
        co, si = math.cos(t) * q, math.sin(t) * q; H, W = src.shape; R = int(math.hypot(W, H) * q / 2) + 3; x0, y0 = max(0, int(X) - R), max(0, int(Y) - R)
        M = np.array([[co, si, X - co * W / 2 - si * H / 2 - x0], [-si, co, Y + si * W / 2 - co * H / 2 - y0]]); small = cv2.GaussianBlur(src, (0, 0), .35 / q) if q < .8 else src
        d = cv2.warpAffine(small, M, (2 * R, 2 * R), flags=cv2.INTER_LINEAR); v = dst[y0:y0 + 2 * R, x0:x0 + 2 * R]; v[d[:v.shape[0], :v.shape[1]] > (127 if dst is body else 95)] = 255
def lay(item, h, w):
    """A place in the band: a sign, signs side by side (tuple) or one over the other (list). Gives pieces (code, x, y, scale), width, height."""
    if isinstance(item, str):
        b = sign(item)[0]; H, W = b.shape[0] - 40, b.shape[1] - 40; s = min(h / H, w / W, h / 300 * 1.5); return [(item, 0, 0, s)], W * s, H * s
    side = isinstance(item, tuple); k = len(item); g = h * .06
    q = [lay(i, h if side else (h - g * (k - 1)) / k, (w - g * (k - 1)) / k if side else w) for i in item]; out = []; tot = sum(a[1 if side else 2] for a in q) + g * (k - 1); u = -tot / 2
    for p, W, H in q:
        c = u + (W if side else H) / 2; out += [(n, x + (c if side else 0), y + (0 if side else -c), s) for n, x, y, s in p]; u += (W if side else H) + g
    return out, (tot if side else max(a[1] for a in q)), (max(a[2] for a in q) if side else tot)
# where something lies over the band, in degrees clockwise from the top: hood tip, moon, spear point, scarab, great disc, plate, great disc, owl, sun
COVER = [(358.8, 361.2), (41.0, 49.6), (53.6, 57.2), (85.0, 95.6), (138.2, 156.0), (166.0, 194.0), (204.0, 221.8), (264.4, 275.4), (310.8, 319.2)]
LOW = .5                                                       # what lies under a disc is cut smaller and nearer the middle, so that nothing of it peeps out
def spread(blocks, r, least):
    """Deals the blocks, in their order, over the open stretches and the covered ones, so that none lies half under a disc.
    Gives for every block its middle (degrees clockwise) and whether it is covered; None when they do not fit."""
    arcs = []; q = COVER + [(COVER[0][0], 0)]
    for (a, b), (c, _) in zip(q, q[1:]): arcs += [(a, b, True), (b - (360 if b > 360 else 0), c, False)]
    arcs = arcs[1:]; n = len(blocks); W = [b[1] for b in blocks]; best = [(0.0, [])] + [None] * n      # best[i]: the first i blocks are dealt
    for a, b, hid in arcs:
        L = math.radians(min(b - a, 11.5) if hid else b - a) * r; new = [None] * (n + 1)
        for i in range(n + 1):
            if best[i] is None: continue
            s = 0.0
            for j in range(i, n + 1):
                if j > i: s += W[j - 1] * (LOW if hid else 1)
                k = j - i; g = (L - s) / (k + 1) if not hid else L - s
                if g < (least if not hid else 0): break
                if hid and any(blocks[t][2] for t in range(i, j)): break
                c = best[i][0] + ((0 if hid else (k + 1) * (g / least - 1.35) ** 2 + (3 if k and (blocks[i][0] == "|" or blocks[j - 1][0] == "|") else 0)))
                if new[j] is None or c < new[j][0]: new[j] = (c, best[i][1] + [k])
        best = new
    if best[n] is None: return None
    out = []; i = 0
    for (a, b, hid), k in zip(arcs, best[n][1]):
        w = [W[t] * (LOW if hid else 1) for t in range(i, i + k)]; L = math.radians(b - a) * r; g = (L - sum(w)) / (k + 1) if not hid else min(.004, (math.radians(11.5) * r - sum(w)) / (k + 1)); u = math.radians(a) * r + (0 if not hid else (L - sum(w) - g * (k + 1)) / 2)
        for x in w: u += g + x / 2; out.append((u / r, hid)); u += x / 2
        i += k
    return best[n][0], out
def carve(size, unit, r, h):
    """Two masks of the whole face: bodies and cuts. unit is pixels per coin radius."""
    body, cut = np.zeros((size, size), np.uint8), np.zeros((size, size), np.uint8); seq = []
    for group in (LIFE, GREAT1, SOUNDS, THREE, GREAT2, POWERS, LORD, ["("] + NAME + [")"], GREAT3): seq += ["|"] + group
    inside = lambda i: "(" in seq[:i] and ")" not in seq[:i]
    p, q = seq.index("("), seq.index(")"); gap = .0060
    for wide in np.arange(1.5, .8, -.02):                       # as large as the ring allows, shoulder to shoulder
        items = [([], .008, h) if s == "|" else ([], .016, h) if s in ("(", ")") else lay(s, h * (.72 if inside(i) else 1), h * wide) for i, s in enumerate(seq)]
        blocks = [(s, a[1], False) for s, a in zip(seq[:p], items)] + [("name", sum(a[1] for a in items[p:q + 1]) + gap * (q - p), True)] + [(s, a[1], False) for s, a in zip(seq[q + 1:], items[q + 1:])]; deal = spread(blocks, r, gap)
        if deal: print("walls: width", round(float(wide), 2), "cost", round(deal[0], 2)); break
    where = list(deal[1]); m, hid = where[p]; u = m * r - blocks[p][1] / 2; inner = []
    for a in items[p:q + 1]: inner.append(((u + a[1] / 2) / r, hid)); u += a[1] + gap
    where[p:p + 1] = inner
    ends = {}; px = lambda p: (size / 2 + p[0] * unit, size / 2 - p[1] * unit); fine = lambda q: np.round(np.array([px(p) for p in q]) * 16).astype(np.int32); wd = lambda w: max(1, int(w * unit))
    for s, (pieces, w, _), (turn, hid) in zip(seq, items, where):
        mid = math.pi / 2 - turn; low = LOW if hid else 1; at = lambda x, y: ((r + y) * math.cos(mid - x / r), (r + y) * math.sin(mid - x / r))
        if s in ("(", ")"): ends[s] = mid; continue
        if s == "|":
            for dx in (-.0038, .0038): cv2.polylines(body, [fine([at(dx * low, q * h * .54 * low - (.020 if hid else 0)) for q in (-1, 1)])], False, 255, wd(.0024), cv2.LINE_8, 4)
            continue
        for code, x, y, k in pieces: stamp(code, body, cut, *px(at(x * low, y * low - (.020 if hid else 0))), k * unit * low, mid - x * low / r - math.pi / 2)
    A, B = ends["("], ends[")"]; f = h * .51; e = f / r * .5                    # the ring around the name, with its bar at the end
    arc = lambda rr, a0, a1: [(rr * math.cos(t), rr * math.sin(t)) for t in np.linspace(a0, a1, 60)]; end = lambda base, s: [((r + s * f * math.cos(t)) * math.cos(base - s * f * .8 * math.sin(t) / r), (r + s * f * math.cos(t)) * math.sin(base - s * f * .8 * math.sin(t) / r)) for t in np.linspace(0, math.pi, 30)]
    cv2.polylines(body, [fine(arc(r + f, A - e, B + e) + end(B + e, 1) + arc(r - f, B + e, A - e) + end(A - e, -1))], True, 255, wd(.0040), cv2.LINE_8, 4)
    t = B - e * .68; cv2.polylines(body, [fine([((r + q) * math.cos(t), (r + q) * math.sin(t)) for q in (-f, f)])], False, 255, wd(.0040), cv2.LINE_8, 4); return body, cut, len([s for s in seq if s not in ("|", "(", ")")]), gap
