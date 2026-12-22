"""The turning rings and the fixed field, as one flat plan with exact bevels.

  outer   turns with the clock: the three laws and the supply, in plain words
  signs   turns against it: eighteen signs of earth and universe
  scale   turns with it, slower: 369 marks, Dirac's equation three times, 3 6 9
  field   does not move: pyramids of Giza under Orion's belt, the eye, atom, black hole

Heights are in coin radii. A bevel is the true distance to the outline, so a
thin line becomes a roof and a wide one a flat top with sloping sides."""
import math
import sys
import cv2
import numpy as np
from symbols import *

RIM = .955
R1 = (.866, .948)      # outer ring: inside, outside
R2 = (.702, .858)      # signs
R3 = (.636, .694)      # scale
FIELD_R = .628
N = 2560               # pixels across the coin's radius are half of this
K = N / 2
SUB = 2

def canvas(): return np.zeros((N * SUB, N * SUB), np.uint8)
def put(m, shapes):
    k = K * SUB; c = N * SUB / 2; q = lambda p: np.round((np.array(p, float) * (k, -k) + c) * 16).astype(np.int32)
    def one(s, v):
        if s[0] == "cut": return one(s[1], 0)
        if s[0] == "line":
            w = max(1, int(round(s[2] * k))); cv2.polylines(m, [q(s[1])], s[3], v, w, cv2.LINE_8, 4)
            if not s[3]:
                for a in (s[1][0], s[1][-1]): cv2.circle(m, tuple(int(x) for x in q(a)), int(w * 8), v, -1, cv2.LINE_8, 4)
        elif s[0] == "ring": cv2.circle(m, tuple(int(x) for x in q(s[1:3])), int(round(s[3] * k * 16)), v, max(1, int(round(s[4] * k))), cv2.LINE_8, 4)
        elif s[0] == "disc": cv2.circle(m, tuple(int(x) for x in q(s[1:3])), int(round(s[3] * k * 16)), v, -1, cv2.LINE_8, 4)
        else: cv2.fillPoly(m, [q(s[1])], v, cv2.LINE_8, 4)
    for s in shapes: one(s, 255)
def bevel(m, width, high, soft=.35):
    """Height of a raised shape with sloping sides, rounded where slope meets top."""
    t = cv2.distanceTransform(m, cv2.DIST_L2, 5); t *= 1 / (K * SUB * width); np.minimum(t, 1, out=t)
    for y in range(0, len(t), 512):                            # in strips, to stay small in memory
        q = t[y:y + 512]; t[y:y + 512] = np.where(q < 1 - soft, q / (1 - soft / 2), 1 - (1 - q) ** 2 / (2 * soft) / (1 - soft / 2))
    return (cv2.resize(t, (N, N), interpolation=cv2.INTER_AREA) * high).astype(np.float32)

X = ((np.arange(N, dtype=np.float32) + .5 - N / 2) / K)[None]; Y = -X.T; R = np.hypot(X, Y)
step = lambda a, b, x: (lambda t: t * t * (3 - 2 * t))(np.clip((x - a) / (b - a), 0, 1))
band = lambda a, b, s: np.clip((R - a) / s, 0, 1) * np.clip((b - R) / s, 0, 1)

def text_mask(m, body, r, size, t0, font=None, track=0.0, heavy=True):
    """Type along a circle, one glyph at a time. ^x raises x, _x lowers it."""
    from PIL import Image, ImageDraw, ImageFont
    run, i = [], 0
    while i < len(body):
        if body[i] in "^_": run.append((body[i + 1], .62, .34 if body[i] == "^" else -.20)); i += 2
        else: run.append((body[i], 1.0, 0.0)); i += 1
    U = K * SUB; px = int(size * U); f = {k: ImageFont.truetype(font or FONT, max(8, int(px * k))) for k in (1.0, .62)}
    adv = [f[k].getlength(c) + track * px for c, k, _ in run]; a = t0 + sum(adv) / 2 / (r * U); full = Image.fromarray(m)
    for (c, k, lift), w in zip(run, adv):
        t = a - w / 2 / (r * U); a -= w / (r * U); g = Image.new("L", (px * 3, px * 3), 0)
        ImageDraw.Draw(g).text((px * 1.5, px * (1.80 - lift)), c, font=f[k], fill=255, anchor="ms", stroke_width=max(1, px // 42) if heavy else 0, stroke_fill=255)
        fx, fy = N * SUB / 2 + r * U * math.cos(t) - px * 1.5, N * SUB / 2 - r * U * math.sin(t) - px * 1.5; ix, iy = math.floor(fx), math.floor(fy)
        g = g.rotate(math.degrees(t) - 90, resample=Image.BICUBIC, center=(px * 1.5, px * 1.5), translate=(fx - ix, fy - iy)); full.paste(255, (ix, iy), g)
    m[:] = np.where(np.asarray(full) > 127, 255, 0)

def build():
    H = np.zeros((N, N), np.float32); raised = np.zeros((N, N), np.float32)
    def lay(m, w, h):
        nonlocal raised; b = bevel(m, w, h); H[:] += b; raised = np.maximum(raised, np.clip(b / h, 0, 1))
    floor = -.016
    for a, b in (R1, R2, R3):
        H += band(a, b, .0045) * .012 - .012                       # each ring is a body of its own, with sloped edges and a gap
        H += -.0085 * band(a + .0052, b - .0052, .0030); raised = np.maximum(raised, band(a, b, .003) * (1 - band(a + .0052, b - .0052, .003)))
    H += .024 * ((R < FIELD_R + .004) | (R > RIM - .004))           # undo for what is not a ring
    H[(R > R1[1]) & (R < RIM)] = -.030; H[(R > R2[1]) & (R < R1[0])] = -.030; H[(R > R3[1]) & (R < R2[0])] = -.030; H[(R > FIELD_R) & (R < R3[0])] = -.030
    # plain words, spread so that the four sentences close the circle; a small sun stands between them
    m = canvas(); r = (R1[0] + R1[1]) / 2; size = .0565; from PIL import ImageFont
    f = ImageFont.truetype(WORDS, 400); length = lambda t, tr: sum(f.getlength(c) / 400 + tr for c in t) * size; gap = .085; track = .10
    for _ in range(30): track += (math.tau * r - 4 * gap - sum(length(t, track) for t in LAWS)) / size / sum(map(len, LAWS))
    a = math.pi / 2 + (length(LAWS[0], track) / 2) / r
    for t in LAWS:
        w = length(t, track) / r; text_mask(m, t, r + .0025, size, a - w / 2, WORDS, track, False); a -= w + gap / 2 / r; put(m, place([ring(0, 0, .72, .20), disc(0, 0, .26)], r * math.cos(a), r * math.sin(a), .0155, a - math.pi / 2)); a -= gap / 2 / r
    lay(m, .0030, .0110)
    m = canvas(); r = (R2[0] + R2[1]) / 2; n = len(RING)
    for i, (_, f) in enumerate(RING):
        t = math.pi / 2 - (i + .5) / n * math.tau; x, y = r * math.cos(t), r * math.sin(t); put(m, place(f(), x, y, .0660, t - math.pi / 2))
        t = math.pi / 2 - i / n * math.tau                          # between two signs: a drop, a point, a drop
        for dr, z in ((.030, .0085), (0, .013), (-.030, .0085)): x, y = (r + dr) * math.cos(t), (r + dr) * math.sin(t); put(m, place([area([(0, 1), (.5, 0), (0, -1), (-.5, 0)])], x, y, z, t - math.pi / 2))
    lay(m, .0030, .0115)
    m = canvas(); ro = R3[1] - .0085
    for i in range(369):
        t = math.pi / 2 - i / 369 * math.tau; l = .0140 if i % 41 == 0 else .0100 if i % 9 == 0 else .0066
        put(m, [line([((ro - q) * math.cos(t), (ro - q) * math.sin(t)) for q in (0, l)], .0030)])
    for k in range(3):
        text_mask(m, "(iγ^μ∂_μ − m)ψ = 0", .6545, .0290, math.pi / 2 - (k + .5) / 3 * math.tau); text_mask(m, "369"[k], .6545, .0300, math.pi / 2 - k / 3 * math.tau, WORDS, 0, False)
    lay(m, .0024, .0065)
    # field
    m = canvas(); put(m, place(giza(), *GIZA)); put(m, place(eye_pyramid(), *EYE)); lay(m, .0040, .0130)
    H += .0080 * np.clip(1 - np.abs(R - (FIELD_R - .012)) / .0060, 0, 1)
    # behind the figure light falls outward: a fine cut for every second degree, longer on every tenth
    fine = canvas()
    for i in range(180): t = (i + .5) / 180 * math.tau; put(fine, [line([(q * math.cos(t), q * math.sin(t)) for q in (.36 if i % 5 == 2 else .44 if i % 5 in (1, 3) else .50, FIELD_R - .024)], .0018)])
    keep = canvas(); put(keep, place([area([(-1.18, -.86), (1.08, -.86), (1.08, -.30), (.72, 1.2), (-.95, 1.2), (-1.18, -.3)])], *GIZA) + place([area([(-1.02, -.94), (1.02, -.94), (.60, .10), (.98, .30), (.7, 1.2), (-.7, 1.2), (-.98, .30), (-.60, .10)])], *EYE)); fine[keep > 0] = 0
    H -= bevel(fine, .0012, .0022)
    return H, raised
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuMathTeXGyre.ttf"
WORDS = "/home/claude/coinwork/Mona-Sans-BoldWide.ttf"
GIZA, EYE = (-.292, .425, .122), (.292, .425, .122)       # beside the hood
MEDALS = [(-.372, -.530, .128, "atom"), (.372, -.530, .128, "black hole")]
def medals():
    """Two fixed discs that hold the rings down: height, how raised, where."""
    H = np.full((N, N), -9., np.float32); raised = np.zeros((N, N), np.float32); m = canvas()
    for x, y, q, name in MEDALS:
        d = q - np.hypot(X - x, Y - y); H = np.maximum(H, np.where(d > 0, .010 * np.clip(d / .006, 0, 1) - .0165 * np.clip((d - .017) / .004, 0, 1) - .004, -9)); raised = np.maximum(raised, np.clip(d / .006, 0, 1) * (1 - np.clip((d - .017) / .004, 0, 1)))
        put(m, place(FIELD[name](), x, y, q - .027))
    b = bevel(m, .0050, .0135); return H + b, np.maximum(raised, np.clip(b / .0135, 0, 1))
if __name__ == "__main__":
    H, raised = build(); np.savez_compressed("/home/claude/coinwork/rings.npz", h=H.astype(np.float16), raised=(raised * 255).astype(np.uint8)); print("rings", H.min(), H.max())
