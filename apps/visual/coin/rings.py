"""The turning rings and the fixed field, as one flat plan with exact bevels.

  outer   turns with the clock: the three laws and the supply cap, in the
          five-stroke script, every letter readable with the key
  signs   turns against it: fourteen signs of earth and universe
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
R1 = (.848, .948)      # outer ring: inside, outside
R2 = (.700, .840)      # signs
R3 = (.622, .692)      # scale
FIELD_R = .614
N = 2800               # pixels across the coin's radius are half of this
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
    d = cv2.distanceTransform(m, cv2.DIST_L2, 5) / (K * SUB)
    t = np.clip(d / width, 0, 1); t = np.where(t < 1 - soft, t / (1 - soft / 2), 1 - (1 - t) ** 2 / (2 * soft) / (1 - soft / 2) * 1.0)
    return (cv2.resize(t, (N, N), interpolation=cv2.INTER_AREA) * high).astype(np.float32)

yy, xx = np.mgrid[0:N, 0:N].astype(np.float32); X = (xx + .5 - N / 2) / K; Y = -(yy + .5 - N / 2) / K; R = np.hypot(X, Y)
step = lambda a, b, x: (lambda t: t * t * (3 - 2 * t))(np.clip((x - a) / (b - a), 0, 1))
band = lambda a, b, s: np.clip((R - a) / s, 0, 1) * np.clip((b - R) / s, 0, 1)

def glyph_text():
    words = LAWS + [None]; out = []; r = (R1[0] + R1[1]) / 2; h = .031
    seq = []
    for law in LAWS: seq += list(law) + ["*"]
    seq += ["#"]
    width = {" ": .55, "*": 1.35, "#": 6.6}
    w = np.array([width.get(c, 1.0) for c in seq]); a = np.cumsum(w) - w / 2; a = math.pi / 2 - a / w.sum() * math.tau; unit = math.tau / w.sum()
    for c, t in zip(seq, a):
        x, y = r * math.cos(t), r * math.sin(t); turn = t - math.pi / 2
        if c == " ": continue
        if c == "*": out += place([ring(0, 0, .60, .13), disc(0, 0, .22), ], x, y, h, turn); continue
        if c == "#":                                          # the supply cap in the same strokes: 3 6 9, then six zeros as open circles
            for i, d in enumerate("369000000"):
                q = t - (i - 4) * unit * .70; z = ord(d) - 48; X0, Y0, tt = r * math.cos(q), r * math.sin(q), q - math.pi / 2
                out += place(letter(chr(64 + z)) if z else [ring(0, 0, .40, .12)], X0, Y0, h, tt, .92)
            continue
        out += place(letter(c), x, y, h, turn, .92)
    return out

def text_mask(m, body, r, size, t0, font="/usr/share/fonts/truetype/dejavu/DejaVuMathTeXGyre.ttf"):
    """Type along a circle, one glyph at a time."""
    from PIL import Image, ImageDraw, ImageFont
    px = int(size * K * SUB); f = ImageFont.truetype(font, px); adv = [f.getlength(c) for c in body]; total = sum(adv); a = t0 + total / 2 / (r * K * SUB); full = Image.fromarray(m)
    for c, w in zip(body, adv):
        t = a - w / 2 / (r * K * SUB); a -= w / (r * K * SUB); g = Image.new("L", (px * 3, px * 3), 0); ImageDraw.Draw(g).text((px * 1.5, px * 1.80), c, font=f, fill=255, anchor="ms", stroke_width=max(1, px // 42), stroke_fill=255)
        g = g.rotate(math.degrees(t) - 90, resample=Image.BICUBIC, center=(px * 1.5, px * 1.5)); cx, cy = N * SUB / 2 + r * K * SUB * math.cos(t), N * SUB / 2 - r * K * SUB * math.sin(t)
        full.paste(255, (int(cx - px * 1.5), int(cy - px * 1.5)), g)
    m[:] = np.where(np.asarray(full) > 127, 255, 0)

def build():
    H = np.zeros((N, N), np.float32); raised = np.zeros((N, N), np.float32)
    def lay(m, w, h):
        nonlocal raised; b = bevel(m, w, h); H[:] += b; raised = np.maximum(raised, np.clip(b / h, 0, 1))
    floor = -.016
    for a, b in (R1, R2, R3):
        H += band(a, b, .0045) * .012 - .012                       # each ring is a body of its own, with sloped edges and a gap
        H += -.0085 * band(a + .0095, b - .0095, .0035); raised = np.maximum(raised, band(a, b, .003) * (1 - band(a + .0095, b - .0095, .003)))
    H += .024 * ((R < FIELD_R + .004) | (R > RIM - .004))           # undo for what is not a ring
    H[(R > R1[1]) & (R < RIM)] = -.030; H[(R > R2[1]) & (R < R1[0])] = -.030; H[(R > R3[1]) & (R < R2[0])] = -.030; H[(R > FIELD_R) & (R < R3[0])] = -.030
    m = canvas(); put(m, glyph_text()); lay(m, .0035, .0090)
    m = canvas(); r = (R2[0] + R2[1]) / 2; n = len(RING)
    for i, (_, f) in enumerate(RING):
        t = math.pi / 2 - (i + .5) / n * math.tau; x, y = r * math.cos(t), r * math.sin(t); put(m, place(f(), x, y, .0600, t - math.pi / 2))
        t = math.pi / 2 - i / n * math.tau                          # between two signs: a drop, a point, a drop
        for dr, z in ((.026, .0085), (0, .012), (-.026, .0085)): x, y = (r + dr) * math.cos(t), (r + dr) * math.sin(t); put(m, place([area([(0, 1), (.5, 0), (0, -1), (-.5, 0)])], x, y, z, t - math.pi / 2))
    lay(m, .0032, .0100)
    m = canvas(); ro = R3[1] - .0105
    for i in range(369):
        t = math.pi / 2 - i / 369 * math.tau; l = .0155 if i % 41 == 0 else .0105 if i % 9 == 0 else .0070
        put(m, [line([((ro - q) * math.cos(t), (ro - q) * math.sin(t)) for q in (0, l)], .0030)])
    for k in range(3):
        text_mask(m, "(iγᵘ∂ᵤ − m)ψ = 0", .6435, .030, math.pi / 2 - (k + .5) / 3 * math.tau, FONT); text_mask(m, "369"[k], .6435, .036, math.pi / 2 - k / 3 * math.tau, FONT)
    lay(m, .0024, .0065)
    # field
    m = canvas(); put(m, place(giza(), -.362, .322, .124)); put(m, place(eye_pyramid(), .352, .312, .122)); lay(m, .0040, .0130)
    H += .0080 * np.clip(1 - np.abs(R - .602) / .0060, 0, 1)
    # behind the figure light falls outward: one fine ray for every degree, longer on every fifth
    fine = canvas()
    for i in range(360): t = i / 360 * math.tau; put(fine, [line([(q * math.cos(t), q * math.sin(t)) for q in ((.40 if i % 5 == 0 else .50 if i % 5 in (2, 3) else .46), .590)], .0012)])
    keepout = canvas(); put(keepout, place([area([(-1.1, -.80), (1.1, -.80), (1.1, .1), (.6, 1.05), (-.75, .85), (-1.1, -.3)])], -.362, .322, .124) + [area([(.235, .20), (.47, .20), (.48, .43), (.36, .45), (.22, .43)])]); fine[keepout > 0] = 0
    H -= bevel(fine, .0010, .0016)
    return H, raised
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuMathTeXGyre.ttf"
if __name__ == "__main__":
    H, raised = build(); np.savez_compressed("/home/claude/coinwork/rings.npz", h=H.astype(np.float16), raised=(raised * 255).astype(np.uint8))
    sys.path.insert(0, "../tools"); from look import shade
    c = H[: N // 2, N // 4: N // 4 + N // 2] * K; im = shade(c.astype(np.float32), az=130, el=32); cv2.imwrite("/home/claude/coinwork/rings.jpg", im)
    print(H.min(), H.max())
