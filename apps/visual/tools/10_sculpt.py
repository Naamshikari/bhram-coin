"""From the emblem picture to a relief: height, normals, material.

The picture is antique bronze: what stands out is bright, what lies deep is
dark. That gives the detail. It does not give the large forms, so those are
modelled by hand below (dish, rims, bands, the figure's body, medallions,
trident), with the shapes measured in the picture. Noise and painted
highlights are taken out before anything becomes height."""
import sys
from pathlib import Path
import cv2
import numpy as np

here = Path(__file__).resolve().parent.parent
out = Path(sys.argv[1]) if len(sys.argv) > 1 else here / "build"
out.mkdir(exist_ok=True)
S = 1600
C = 799.5
im = cv2.imread(str(here / "source/emblem.webp")).astype(np.float32) / 255
lab = cv2.cvtColor(im, cv2.COLOR_BGR2LAB)
yy, xx = np.mgrid[0:S, 0:S].astype(np.float32)
r = np.hypot(xx - C, yy - C)
G = lambda a, s: cv2.GaussianBlur(a, (0, 0), s)
step = lambda e0, e1, x: (lambda t: t * t * (3 - 2 * t))(np.clip((x - e0) / (e1 - e0), 0, 1))

# --- lightness without noise --------------------------------------------
L = lab[..., 0] / 100
L[r > 797] = 0
u8 = (np.clip(L, 0, 1) * 255).astype(np.uint8)
cache = out / "quiet.png"
if not cache.exists():
    cv2.imwrite(str(cache), cv2.fastNlMeansDenoising(u8, None, h=9, templateWindowSize=5, searchWindowSize=15))
nl = cv2.imread(str(cache), 0).astype(np.float32) / 255
def guided(I, p, rad, eps):
    k = (2 * rad + 1,) * 2
    b = lambda a: cv2.blur(a, k)
    mI, mp = b(I), b(p)
    a = (b(I * p) - mI * mp) / (b(I * I) - mI * mI + eps)
    return b(a) * I + b(mp - a * mI)
base = guided(nl, nl, 4, .0016)
base = guided(base, base, 3, .0009)

# --- enamel ---------------------------------------------------------------
red = np.clip((lab[..., 1] - 9) / 16, 0, 1) * (np.abs(r - 650) < 36)
enamel = np.clip(G(red, 1.6) * 1.5 - .2, 0, 1)

# --- detail from lightness ------------------------------------------------
# Fine structure counts only where it runs in one direction (a line, an edge);
# speckle without direction is noise of the picture and becomes smooth metal.
gx, gy = cv2.Sobel(base, cv2.CV_32F, 1, 0), cv2.Sobel(base, cv2.CV_32F, 0, 1)
a, b, c = (G(t, 3.2) for t in (gx * gx, gx * gy, gy * gy))
coh = ((a - c) ** 2 + 4 * b * b) / ((a + c) ** 2 + 1e-7)
coh = np.clip(G(coh, 1.5) * 1.35, 0, 1)
detail = np.zeros((S, S), np.float32)
prev = base
bands = [(1.3, .8, 1), (2.6, 1.0, .8), (5.2, 1.0, .25), (10.4, .85, 0), (20.8, .42, 0), (41.6, .10, 0)]
for s, w, only in bands:
    low = G(base, s)
    d = prev - low
    prev = low
    e = np.sqrt(G(d * d, s * 5) + .022 ** 2)
    detail += w * s * np.tanh(.85 * d / e) * (1 - only * (1 - (.12 + .88 * coh)))

# --- large forms, modelled by hand ----------------------------------------
Q = 4  # they are smooth, so a quarter of the size is enough
q = S // Q
def poly(*pts):
    m = np.zeros((q, q), np.uint8)
    cv2.fillPoly(m, [np.round(np.array(pts, np.float32) / Q * 16).astype(np.int32)], 1, cv2.LINE_8, 4)
    return m
def disc(x, y, R):
    return (np.hypot(xx - x, yy - y) < R)[::Q, ::Q].astype(np.uint8)
def puff(m):
    """A cushion over the mask: steep at its border, round on top."""
    m = m.astype(np.float32)
    u = np.zeros_like(m)
    lv = [m]
    while min(lv[-1].shape) > 32:
        lv.append(cv2.resize(lv[-1], None, fx=.5, fy=.5, interpolation=cv2.INTER_AREA))
    u = np.zeros_like(lv[-1])
    for i, k in enumerate(reversed(lv)):
        if u.shape != k.shape:
            u = cv2.resize(u, k.shape[::-1], interpolation=cv2.INTER_LINEAR) * 4
        kk = (k > .5).astype(np.float32)
        for _ in range(140):
            u = (cv2.blur(u, (3, 3)) * 9 / 8 - u / 8 + .375) * kk
    return np.sqrt(np.maximum(u, 0))
up = lambda a, s=0: cv2.resize(G(a.astype(np.float32), s) if s else a.astype(np.float32), (S, S), interpolation=cv2.INTER_CUBIC)

robe = poly((795,470),(700,455),(645,465),(590,482),(560,512),(545,560),(525,625),(500,690),(480,735),(470,790),(452,830),(452,870),(470,905),(490,960),(505,1050),(522,1105),(548,1145),(590,1165),(612,1190),(640,1225),(665,1262),(672,1400),(664,1470),(930,1470),(926,1400),(930,1262),(960,1222),(1000,1182),(1012,1165),(1062,1150),(1084,1100),(1104,1000),(1124,950),(1146,890),(1158,835),(1160,780),(1112,722),(1092,640),(1072,580),(1046,520),(1002,478),(950,464),(890,455))
hood = poly((795,85),(762,150),(735,215),(704,300),(682,360),(660,400),(645,450),(655,505),(690,535),(735,552),(760,600),(795,560),(835,600),(860,552),(905,535),(938,505),(950,450),(932,400),(905,320),(872,250),(842,180),(818,120))
face_drawn = poly((797,245),(742,292),(738,325),(705,395),(676,440),(664,462),(690,500),(735,520),(797,470),(858,520),(902,500),(930,462),(918,440),(888,392),(856,325),(852,292))
handl = poly((468,800),(430,775),(395,745),(372,712),(358,684),(378,690),(394,730),(402,682),(418,684),(424,735),(436,690),(450,690),(446,738),(462,712),(470,722),(466,760),(500,790),(505,820))
handr = poly((1150,775),(1165,730),(1180,712),(1225,722),(1245,745),(1240,795),(1215,828),(1165,832),(1120,840),(1105,800))
arm = lambda *p, w: cv2.polylines(np.zeros((q, q), np.uint8), [np.round(np.array(p) / Q).astype(np.int32)], False, 1, max(1, round(w / Q)))
shaft = arm((1238,640),(1222,720),(1185,850),(1140,990),(1110,1100),(1085,1185), w=34)
fork = arm((1226,420),(1190,520),(1180,570),(1200,598),(1240,612),(1285,612),(1318,585),(1335,520),(1362,440), w=26) | arm((1240,610),(1262,520),(1292,415), w=26) | poly((1229,385),(1202,440),(1246,436)) | poly((1312,378),(1272,436),(1318,448)) | poly((1370,398),(1336,450),(1384,466))
wings = poly((500,460),(440,410),(330,500),(230,640),(200,740),(260,760),(360,700),(470,700),(540,560)) | poly((1080,470),(1110,455),(1230,520),(1380,650),(1390,760),(1250,700),(1130,700),(1050,560))
medals = [(533,375,97,9),(322,337,38,9),(1272,338,39,9),(100,810,63,16),(1503,812,63,16),(380,945,124,8),(347,1128,55,9),(1250,1127,62,9),(1347,815,58,7),(487,1300,123,22),(1105,1300,125,22),(647,1355,42,10),(942,1357,42,10),(370,625,52,8)]

H = np.zeros((S, S), np.float32)
rings = 5 * (step(683, 688, r) - step(693, 699, r)) + 5 * (step(604, 609, r) - step(616, 622, r)) \
    - 4 * (step(618, 626, r) - step(676, 684, r))            # thin rings and the bed of the enamel
cover = np.maximum(up(np.maximum(hood, robe), 1.2), 0)
for x, y, R, h in medals:
    cover = np.maximum(cover, 1 - step(R - 3, R + 5, np.hypot(xx - x, yy - y)))
H -= 7 * np.clip(1 - (r / 606) ** 2, 0, 1)                   # field, slightly hollow
H += (rings - 5 * (1 - step(596, 606, r))) * (1 - np.clip(cover, 0, 1))
H += 15 * (step(754, 763, r) - step(783, 790, r))            # the rim
bump = np.zeros((S, S), np.float32)
def over(top):                                               # the higher form hides the lower
    global bump
    bump = np.maximum(bump, top)
over(9 * up(puff(wings) / puff(wings).max(), 2))
for x, y, R, h in medals:
    d = np.hypot(xx - x, yy - y)
    over(h * (1 - step(R - 5, R + 4, d)) * (.72 + .28 * step(R * .72, R * .9, d)))
over(9 * up(poly((1062,236),(955,443),(1170,443)), .9))
over(8 * up(poly((1255,842),(1158,1010),(1352,1010)), .9))
body = puff(robe); body /= body.max()
over(up(7 * (robe > 0), 1.5) + 25 * up(body, 3))
# The hood is one heavy fold of cloth: a rolled hem around the opening, then a
# clean fall to the outline, with the crease that runs down from the point.
# Distances to the two drawn curves give it; the picture only adds the seams.
def curve(*pts):                                              # smooth closed outline through points
    p = np.array(pts, np.float32); n = len(p)
    t = np.linspace(0, n, 900, endpoint=False); i = t.astype(int); f = (t - i)[:, None]
    a, b, c, d = (p[(i + k) % n] for k in (-1, 0, 1, 2))
    q4 = .5 * (2 * b + (c - a) * f + (2 * a - 5 * b + 4 * c - d) * f * f + (3 * b - a - 3 * c + d) * f ** 3)
    m = np.zeros((S, S), np.uint8); cv2.fillPoly(m, [np.round(q4 * 16).astype(np.int32)], 1, cv2.LINE_8, 4)
    return m
outline = curve((795,84),(796,84),(818,122),(842,180),(872,250),(905,322),(932,400),(949,448),(940,500),(905,537),(860,556),(834,602),(797,640),(760,602),(735,554),(690,537),(656,502),(646,448),(660,400),(684,358),(706,300),(736,215),(764,150),(793,84))
opening = curve((797,262),(799,262),(826,280),(853,306),(858,335),(886,388),(914,434),(925,462),(900,492),(866,516),(846,548),(826,600),(797,636),(768,600),(748,548),(728,516),(694,492),(669,462),(680,434),(708,388),(736,335),(741,306),(768,280),(795,262))
din = cv2.distanceTransform(1 - opening, cv2.DIST_L2, 5); dout = cv2.distanceTransform(outline, cv2.DIST_L2, 5)
ring0 = outline * (1 - opening)
t = din / (din + dout + 1e-3)
hem = np.sqrt(np.clip(1 - ((din - 11) / 12) ** 2, 0, 1)) * (din < 23)
fall = np.sqrt(np.clip(1 - (np.clip(t, 0, 1) * .93) ** 2.2, 0, 1))
crease = 9 * np.exp(-np.abs(xx - 797) / 13) * step(262, 236, yy) * step(84, 120, yy)
cloth = (15 + 27 * fall + 7 * hem + crease) * ring0
cloth = G(cloth, 1.4)
over(cloth)
calm = G(np.maximum(ring0, 0).astype(np.float32), 5)          # here the picture speaks softly
for m, h in ((handl, 26), (handr, 30)):
    k = puff(m); over(up(8 * (m > 0), 1.2) + (h - 8) * up(k / k.max(), 2))
k = puff(shaft); over(up(10 * (shaft > 0) + 14 * k / k.max(), 1.0))
k = puff(fork); over(up(8 * (fork > 0) + 13 * k / k.max(), .9))
face = opening[::Q, ::Q]
f = puff(face); f /= f.max()
deep = 1 - step(400, 545, yy)                                # the hood is empty; the chest closes it below
well = up(face, 1.6) * (.35 + .65 * deep)
bump = bump * (1 - well) + well * (14 - 38 * up(f, 3) * deep)
plate = up(poly((658,1470),(934,1470),(934,1552),(658,1552)), .8)
bump = bump * (1 - plate) + 20 * plate
H += bump
inside = 1 - step(764, 772, r)
total = H + detail * .40 * inside * (1 - .62 * calm) * (1 - .9 * up(face, 3) * (1 - step(390, 440, yy)))
total = G(total, .7).astype(np.float32)
np.save(out / "height.npy", total)

# --- what the visual module loads -----------------------------------------
# Grey pictures only, one value per tile, because colour is stored coarser.
n = lambda ax: cv2.Scharr(total, cv2.CV_32F, *ax) / 32
nx, ny = -n((1, 0)), n((0, 1))                               # y up
ln = np.sqrt(nx * nx + ny * ny + 1)
hp = total - G(total, 14)
cavity = np.clip(.5 + hp / 16, 0, 1)                          # high places are polished by hands
tone = np.clip(base / (G(base, 60) * .55 + .24), 0, 1.6) / 1.6
patina = np.clip(.62 * tone + .5 * cavity - .12, 0, 1)
patina *= 1 - .96 * up(face, 2) * (1 - step(425, 560, yy))
patina = patina * inside + (1 - inside) * .66
lo, hi = -36.0, 60.0
assert total[r < 780].min() > lo and total.max() < hi, (total.min(), total.max())
tiles = lambda size, *a: np.vstack([cv2.resize(t.astype(np.float32), (size, size), interpolation=cv2.INTER_AREA) for t in a])
save = lambda name, a, k: cv2.imwrite(str(out / name), np.round(np.clip(a, 0, 1) * 255).astype(np.uint8), [cv2.IMWRITE_WEBP_QUALITY, k])
for size, name in ((1360, "relief-l"), (800, "relief-s")):
    save(f"{name}.webp", tiles(size, nx / ln * .5 + .5, ny / ln * .5 + .5), 88)
save("matter.webp", tiles(720, (total - lo) / (hi - lo), patina, enamel), 86)
