"""The owner's emblem as a struck relief, faithful to the picture. replica.py <pixels across, a multiple of 1600>

The picture is the plan. Rings, rim, teeth, medallion edges and the shaft are measured in it and drawn exactly;
figure, medallions and signs get their large heights from masks, snapped to the
edges in the picture; everything fine is taken from the picture itself, whose worn tops are bright and whose hollows are dark.
Written as separate layers (ground, signs, red signs, field, medallions, figure) so that parts can be exchanged and rings turned.
Heights in units of the 1600 plan."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from relief import *
HERE = Path(__file__).resolve().parent; SRC = HERE.parent.parent / "source/emblem.webp"
n = int(sys.argv[1]); k = n / 1600; CX, CY = 800., 798.
G = lambda a, s: cv2.GaussianBlur(a, (0, 0), s * k)
small = cv2.imread(str(SRC)); small = cv2.fastNlMeansDenoisingColored(small, None, 2.2, 2.2, 5, 13)
im = np.clip(cv2.resize(small, (n, n), interpolation=cv2.INTER_LANCZOS4), 0, 255).astype(np.float32) / 255
y, x = np.mgrid[0:n, 0:n].astype(np.float32); x = (x + .5) / k; y = (y + .5) / k; r = np.hypot(x - CX, y - CY); th = np.arctan2(y - CY, x - CX)
L = np.log(np.maximum(im.max(2) ** 2.2, .004)); step = lambda a, b, v: (lambda t: t * t * (3 - 2 * t))(np.clip((v - a) / (b - a), 0, 1))
def norm(s, floor=.22): m = G(L, s); return (L - m) / np.sqrt(G((L - m) ** 2, s) + floor ** 2)
def poly(p): m = np.zeros((n, n), np.uint8); cv2.fillPoly(m, [np.round((np.array(p, float) * k - .5) * 256).astype(np.int32)], 255, cv2.LINE_AA, 8); return m.astype(np.float32) / 255
def snap(m, s=7, eps=.012):
    """Guided filter: the mask's edge moves to the edge in the picture."""
    I = np.clip((L + 5.5) / 5.5, 0, 1); b = lambda a: cv2.blur(a, (int(2 * s * k) + 1,) * 2); mi, mp = b(I), b(m); a = (b(I * m) - mi * mp) / (b(I * I) - mi * mi + eps); return G(np.clip(b(a) * I + b(mp - a * mi), 0, 1), 1.6)
def swell(m, w, high):
    d = cv2.distanceTransform((m > .5).astype(np.uint8), cv2.DIST_L2, cv2.DIST_MASK_PRECISE) / k; t = np.clip(d / w, 0, 1); return G((high * np.sqrt(1 - (1 - t) ** 2)).astype(np.float32), 1.2)
def track(r0, w=9):
    """A ring in the picture is not a perfect circle; its radius is followed round and smoothed."""
    A = np.linspace(-np.pi, np.pi, 1440, endpoint=False); Rr = np.arange(r0 - w, r0 + w + .1, .5); Lb = cv2.GaussianBlur(cv2.resize(L, (1600, 1600), interpolation=cv2.INTER_AREA), (0, 0), 1.6)
    p = cv2.remap(Lb, (CX - .5 + Rr[None] * np.cos(A)[:, None]).astype(np.float32), (CY - .5 + Rr[None] * np.sin(A)[:, None]).astype(np.float32), cv2.INTER_LINEAR); top = Rr[p.argmax(1)]; c = np.ones_like(A); q = None
    B = np.stack([np.ones_like(A)] + [f(j * A) for j in range(1, 6) for f in (np.cos, np.sin)], 1)
    for pull in (0, .02, .06, .15):                                  # first freely, then only near the curve found before
        if pull: top = Rr[(p - pull * (Rr[None] - (B @ q)[:, None]) ** 2).argmax(1)]
        c = np.ones_like(A)
        for _ in range(12): q = np.linalg.lstsq(B * c[:, None], top * c, rcond=None)[0]; e = np.abs(B @ q - top); c = 1 / (1 + (e / 1.2) ** 2)
    out = q[0] + sum(q[1 + 2 * (j - 1)] * np.cos(j * th) + q[2 * j] * np.sin(j * th) for j in range(1, 6)); print("ring", r0, "->", round(float(q[0]), 1), "off by", round(float(np.median(e)), 2)); return out.astype(np.float32)
def trace(N1, lo, hi, least=10):
    """Clean shapes out of the picture: what is brighter than its surroundings, without specks."""
    m = (N1 > lo).astype(np.uint8); c, lab, st, _ = cv2.connectedComponentsWithStats(m, connectivity=8); keep = (st[:, cv2.CC_STAT_AREA] > least * k * k); keep[0] = False; mx = np.zeros(c, np.float32); np.maximum.at(mx, lab.ravel()[::3], N1.ravel()[::3]); keep &= mx > hi; return keep[lab]
def bevel(m, w, high): d = cv2.distanceTransform(m.astype(np.uint8), cv2.DIST_L2, cv2.DIST_MASK_PRECISE) / k; t = np.clip(d / w, 0, 1); return (high * np.sqrt(1 - (1 - t) ** 2)).astype(np.float32)

Lf = G(L, .55); fine = norm(9, .30); mid = norm(26, .36); fineS = G(fine, .6)
# ---- rings
ra, rb = track(690), track(629, 13); edge = 759.
torus = lambda R0, w, high: np.where(np.abs(r - R0) < w, high * np.sqrt(np.maximum(0, 1 - ((r - R0) / w) ** 2)) - 1, -99)
ground = np.where(r > (ra + 690) / 2, -4., -11.); ground = np.where(r < rb, 0., ground).astype(np.float32); ground = G(ground, .8)
copper = torus(ra + 1.5, 7.0, 8.0); inner = torus(rb, 5.6, 9.0)
a = np.linspace(-np.pi, np.pi, 14400, endpoint=False); ring = cv2.remap(cv2.resize(L, (1600, 1600), interpolation=cv2.INTER_AREA), (CX + 791 * np.cos(a)).astype(np.float32)[None], (CY + 791 * np.sin(a)).astype(np.float32)[None], cv2.INTER_LINEAR)[0]
f = np.fft.rfft(ring - ring.mean()); teeth = 150 + int(np.abs(f[150:260]).argmax()); phase = np.angle(f[teeth]); print("teeth", teeth)
local = [];  W = 1800                                                # the teeth in the picture are not quite even: their phase is followed round
for i in range(0, 14400, 300): idx = (np.arange(i - W // 2, i + W // 2) % 14400); w = np.hanning(W); z = (ring[idx] - ring[idx].mean()) * w; local.append(np.angle((z * np.exp(-1j * teeth * a[idx])).sum()))
local = np.unwrap(np.array(local + local[:1])); drift = np.interp(((th + np.pi) / (2 * np.pi) * 14400).ravel(), np.arange(0, 14401, 300), local).reshape(th.shape).astype(np.float32)
tooth = step(-.42, -.02, np.cos(teeth * th + drift)); rim = 17 * step(757.5, 762, r) - 2.2 * step(777, 784, r) * 1.0
gap = (1 - tooth) * step(782.5, 786, r); rim = rim - gap * 26; rim = np.where(r > 797.6, -60, rim).astype(np.float32)
# ---- signs on both bands and in the field
band1 = step(698, 701, r - (ra - 690) * .5) * (1 - step(755, 757.5, r)); band2 = step(4.5, 6.5, r - rb) * (1 - step(-8, -6.5, r - ra))
t1 = trace(fineS, .30, .9, 14); s1 = G(bevel(t1, 3.6, 8.0), .35) + np.clip(fineS, -1.2, 1.8) * 1.0
Lr = G(norm(8, .16), .6); t2 = trace(Lr, .45, 1.1, 14); s2 = G(bevel(t2, 3.2, 6.5), .35) + np.clip(Lr, -1, 1.8) * .8
busy = step(.16, .40, np.sqrt(G((L - G(L, 5)) ** 2, 9))); rough = np.clip(G(norm(16, .45), .7), -1.6, 2.2); s3 = G(bevel(trace(fineS, .42, 1.0, 12), 3.0, 4.2), .35) * (.25 + .75 * busy) + rough * 1.7 + np.clip(fineS, -1.4, 2) * .7 * busy
H = ground + band1 * s1 + band2 * s2 + (r < rb - 5) * s3; H = np.maximum(H, copper); H = np.maximum(H, inner); H = np.where(r > edge - 1.5, np.maximum(rim, np.where(r < 797.6, -40, -60)), H)
layers = {"ground": H.copy()}
# ---- medallions: x, y, radius of the ring's crest, half its width, height of the ground inside, height of the ring
MED = [(530.2, 370.6, 93.0, 5.0, 7, 8.5), (322, 337.4, 32.2, 5.2, 9, 8), (1271.6, 336.6, 33.4, 5.4, 9, 8), (93.4, 808.6, 57.4, 7.0, 8, 9), (1504, 810, 58, 7.2, 8, 9), (380.4, 942.6, 117.8, 5.4, 2, 8), (346.6, 1126.6, 47.5, 7.6, 5, 7), (1250.6, 1127.2, 53.0, 9.0, 5, 8.5), (485.6, 1302.6, 118.4, 6.4, 14, 8.5), (1105, 1300.6, 119.0, 6.4, 14, 8.5), (647, 1357.4, 37.8, 4.2, 6, 7), (942.8, 1358, 37.6, 4.2, 6, 7), (1346, 806, 54, 6.5, 3, 5)]
def medallion(H, m):
    mx, my, R0, w, z, up = m; d = np.hypot(x - mx, y - my); on = 1 - step(R0 + w - .8, R0 + w + .8, d); inside = 1 - step(R0 - w - 1, R0 - w + 1, d)
    t = trace(fineS, .34, .95, 10); body = G(bevel(t & (d < R0 - w + 1), 3.4 if R0 < 100 else 4.2, 6.2), .35) + np.clip(fineS, -1.4, 2) * 1.0 + np.clip(G(mid, 1), -1.5, 1.8) * 1.1; h = z + inside * body + up * np.sqrt(np.maximum(0, 1 - ((d - R0) / w) ** 2)) + (1 - inside) * .5 * np.clip(fineS, -1, 1); return np.where(on > .5, h, H), on
for m in MED[:-1]: H, _ = medallion(H, m)
for bx, tip in (((93.4, 808.6), 164), ((1504, 810), 1431)):              # the two seals at the sides end in a point towards the field
    s = 1 if tip > bx[0] else -1; p = poly([(bx[0] + s * 50, bx[1] - 30), (tip, bx[1] - 1), (bx[0] + s * 50, bx[1] + 30)]) * (np.hypot(x - bx[0], y - bx[1]) > 57); H = np.where(p > .5, np.maximum(H, 8 + swell(p, 9, 8.5) + .6 * np.clip(fineS, -1, 1)), H)
layers["field and medallions"] = H.copy()
def plate(H, p, z, w, up, inside=1.0):
    m = poly(p); d = cv2.distanceTransform((m > .5).astype(np.uint8), cv2.DIST_L2, cv2.DIST_MASK_PRECISE) / k; e = up * np.sqrt(np.maximum(0, 1 - ((d - w) / w) ** 2)) * (d < 2 * w); body = (d > 2 * w) * (G(bevel(trace(fineS, .30, .9, 8), 2.8, 5.0), .35) + np.clip(fineS, -1.4, 2) * 1.0) * inside; return np.where(m > .5, z + e + body, H)
H = plate(H, [(1062, 236), (1167, 440), (957, 436)], 7, 3.6, 7.5); H = plate(H, [(1252, 842), (1350, 1008), (1160, 1006)], 4, 2.8, 6.5)
# ---- the figure
np_ = lambda p: [(float(a), float(b)) for a, b in p]
BODY = [(796, 440), (650, 470), (610, 474), (575, 490), (552, 518), (543, 555), (530, 600), (512, 640), (497, 680), (485, 712), (470, 742), (464, 768), (442, 845), (443, 900), (455, 960), (480, 1030), (505, 1090), (530, 1150), (545, 1180), (585, 1165), (596, 1187), (618, 1192), (632, 1165), (640, 1222), (660, 1240), (668, 1350), (660, 1474), (935, 1474), (930, 1350), (936, 1240), (955, 1225), (972, 1170), (990, 1190), (1006, 1172), (1050, 1180), (1080, 1170), (1100, 1110), (1115, 1020), (1128, 930), (1132, 850), (1136, 780), (1132, 755), (1118, 725), (1102, 690), (1085, 650), (1064, 610), (1052, 560), (1040, 520), (1015, 492), (985, 476), (945, 472)]
HOOD = [(796, 84), (815, 122), (845, 170), (872, 205), (890, 262), (905, 305), (925, 350), (945, 405), (953, 450), (944, 488), (918, 515), (893, 535), (880, 556), (874, 590), (720, 590), (714, 556), (700, 535), (676, 515), (650, 488), (640, 450), (648, 405), (668, 350), (688, 305), (704, 262), (722, 205), (748, 170), (778, 122)]
OPEN = [(796, 224), (822, 244), (850, 264), (856, 300), (877, 335), (901, 378), (916, 420), (910, 452), (886, 485), (860, 508), (848, 535), (846, 600), (748, 600), (744, 535), (730, 508), (704, 485), (680, 452), (675, 420), (692, 378), (715, 335), (737, 300), (742, 264), (770, 244)]
HOLE = [(796, 224), (822, 244), (850, 264), (856, 300), (877, 335), (901, 378), (916, 420), (905, 436), (870, 438), (835, 446), (797, 452), (757, 446), (722, 438), (688, 436), (675, 420), (692, 378), (715, 335), (737, 300), (742, 264), (770, 244)]
LSLEEVE = [(500, 770), (524, 812), (528, 870), (521, 950), (513, 1040), (520, 1110), (540, 1165), (590, 1150), (622, 1050), (640, 900), (655, 700), (650, 480), (575, 490), (543, 555), (512, 640), (485, 712), (466, 764)]
RSLEEVE = [(1090, 775), (1070, 820), (1064, 880), (1073, 960), (1082, 1050), (1078, 1120), (1062, 1172), (1005, 1150), (972, 1050), (955, 900), (940, 700), (945, 480), (1015, 490), (1052, 560), (1080, 640), (1104, 700), (1130, 760)]
body = snap(poly(BODY)); hood = snap(poly(HOOD)); opening = snap(poly(OPEN), 5); sl = np.maximum(snap(poly(LSLEEVE)), snap(poly(RSLEEVE)))
z = 14 + swell(body, 60, 14) + swell(sl, 46, 15) * (body > .3); centre = np.exp(-((x - 797) / 150) ** 2) * step(470, 640, y) * 9; z = z + centre
z = np.where(hood > .5, np.maximum(z, 26 + swell(hood, 52, 22)), z)
broad = np.clip(G(norm(70, .45), 7), -1.6, 1.6); cloth = np.clip(G(mid, .9), -1.9, 1.9); w = 7.5
silk = np.clip(G(norm(30, .40), 2.2), -2, 2); fold = np.clip(G(norm(12, .42), 1.5), -1.8, 1.8); edgeline = trace(G(norm(14, .40), 1.1), 1.05, 1.9, 60)
fig = z + broad * 6.5 + silk * 4.6 + fold * 2.6 + G(bevel(edgeline, 3.2, 3.4), .5) + np.clip(G(fine, .5), -1.4, 1.6) * .42
back = np.maximum(poly([(505, 1090), (560, 1180), (665, 1230), (670, 1474), (640, 1440), (590, 1400), (560, 1250)]), poly([(1100, 1090), (1040, 1180), (930, 1230), (928, 1474), (960, 1440), (1010, 1400), (1035, 1250)])); H = np.where((back > .5) & (H < 12), 6 + silk * 4.0 + fold * 2.2, H)
on = np.maximum(body, hood); chest = 12 + G(np.clip(mid, -1.8, 2), .7) * 3.0 + np.clip(fineS, -1.6, 2.2) * 2.4 + step(430, 620, y) * 24; w = np.clip(opening, 0, 1) * (1 - step(560, 610, y)); fig = np.where(opening > .5, chest * (1 - step(545, 605, y)) + fig * step(545, 605, y), fig)
H = np.where(on > .5, np.maximum(fig, H * 0 + 6), H); layers["figure"] = np.where(on > .5, H, np.nan)
np.savez(WORK / "replica-parts.npz", masks=np.stack([body, hood, opening, sl]).astype(np.float16)) if n <= 1600 else None
# ---- what lies over the robe: hands, trident, plate
exec((HERE / "over.py").read_text())
for m in (MED[8], MED[9], MED[10], MED[11]): H, _ = medallion(H, m)
hole = snap(poly(HOLE), 4) > .5; H = np.where(hole, -16, H); mark = np.where(hole, 0, 1).astype(np.uint8); mark[r > 797.6] = 9
H = G(H.astype(np.float32), .42); np.savez(WORK / f"replica-{n}.npz", h=H, mark=mark); print("heights", H.min(), H.max(), flush=True)
