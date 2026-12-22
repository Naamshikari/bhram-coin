"""Presses the figure into struck relief and writes the pictures the page loads.

The figure stands about a third of a radius high; a coin has room for a tenth of
that. Heights are pressed through their slopes: big jumps shrink most, small
folds stay (the way an engraver cheats), then the surface is put together again
by solving for the height that has those slopes."""
import os
import subprocess
import sys
import cv2
import numpy as np
from scipy.fft import dctn, idctn
import rings as R
from pathlib import Path
WORK = Path(os.environ.get("COIN_WORK", "/home/claude/coinwork")); OUT = Path(__file__).resolve().parent.parent / "assets"
N = R.N
G = lambda a, s: cv2.GaussianBlur(a, (0, 0), s)
SIZE, UP = .90, .022                                                                  # the figure's size on the coin, and how far it is lifted
exe = WORK / "depth"; subprocess.run(["cc", "-O2", "-o", str(exe), str(Path(__file__).parent / "depth.c"), "-lm"], check=True)
subprocess.run([str(exe), str(WORK / "figure.tri"), str(WORK / "figure.raw"), str(N), str(SIZE), str(UP)], check=True)
raw, kind = np.fromfile(WORK / "figure.raw", np.float32).reshape(2, N, N); on = raw > .004
raw = np.where(on, raw, 0)
void = on & (kind < .02)
raw[void] = np.minimum(raw[void], .10)
px = 1 / R.K
gx, gy = np.diff(raw, axis=1, append=raw[:, -1:]) / px, np.diff(raw, axis=0, append=raw[-1:]) / px
edge = on & (cv2.erode(on.astype(np.uint8), np.ones((3, 3), np.uint8)) == 0) | ~on
gx[edge] = 0; gy[edge] = 0
m = np.hypot(gx, gy); a = .55; k = a * np.log1p(m / a) / np.maximum(m, 1e-6) * np.where(m > 6, (6 / np.maximum(m, 6)) ** .6, 1)
gx *= k; gy *= k
div = (gx - np.roll(gx, 1, 1)) + (gy - np.roll(gy, 1, 0)); div[:, 0] = gx[:, 0]; div[0] = gy[0]
c = (2 * np.cos(np.pi * np.arange(N) / N)).astype(np.float32); den = c[:, None] + c[None] - 4; den[0, 0] = 1
f = dctn(div * np.float32(px), norm="ortho", overwrite_x=True); f /= den; h = idctn(f, norm="ortho", overwrite_x=True).astype(np.float32); h -= np.median(h[~on]); del f, den, div, gx, gy, m, k
print("pressed", h[on].min(), h[on].max())
# keep the broad bulge small, the folds strong
low = G(np.where(on, h, 0), 90) / (G(on.astype(np.float32), 90) + 1e-3); fig = (h - low) * 1.0 + low * .55
fig = np.clip(fig, np.percentile(fig[on], .2), np.percentile(fig[on], 99.95)); fig -= np.percentile(fig[on], 2); fig *= .066 / fig[on].max()
fig = G(fig, .8) + .010
ringH, ringR = (lambda z: (z["h"].astype(np.float32), z["raised"].astype(np.float32) / 255))(np.load(WORK / "rings.npz"))
medH, medR = R.medals()
sm = np.clip(G(on.astype(np.float32), .9), 0, 1)
inring = (R.R > R.FIELD_R + .001) & (R.R < R.RIM - .001)
field = np.where(inring, -.012, ringH); fr = np.where(inring, 0, ringR)
rim = R.step(R.RIM, R.RIM + .006, R.R) * .016 * (1 - R.step(.982, .990, R.R)); field = field + rim; fr = np.maximum(fr, R.step(R.RIM, R.RIM + .006, R.R))
fixed = np.maximum(field, medH); fr = np.where(medH > field, medR, fr)
fixed = fixed * (1 - sm) + np.maximum(fig, fixed - .004) * sm
cover = np.maximum(np.maximum((~inring).astype(np.float32), (medH > -1).astype(np.float32)), (sm > .5).astype(np.float32))
hp = fig - G(fig, 16); polish = np.where(sm > .5, np.clip(.42 + hp * 26 + .30 * (kind > .7), .06, 1), .16 + .84 * fr)
polish = np.where(void, 0, polish)
def slopes(a): return -cv2.Scharr(a, cv2.CV_32F, 1, 0) / 32 / px, cv2.Scharr(a, cv2.CV_32F, 0, 1) / 32 / px
def pack(nx, ny): l = np.sqrt(nx * nx + ny * ny + 1); return nx / l * .5 + .5, ny / l * .5 + .5
def save(name, tiles, q):
    p = np.round(np.clip(np.vstack(tiles), 0, 1) * 255).astype(np.uint8); cv2.imwrite(str(OUT / name), p, [cv2.IMWRITE_WEBP_QUALITY, q]); print(name, p.shape, os.path.getsize(OUT / name) // 1024, "KB")
fit = lambda a, s: cv2.resize(a.astype(np.float32), (s, s), interpolation=cv2.INTER_AREA)
LOW, SPAN = -.036, .120
nx, ny = slopes(fixed); steep = np.clip(np.hypot(nx, ny) / 1.1, 0, 1) * (cover > .5) * ~void
covs = np.where(void, .5, cover)                                                       # 1 metal, .5 the empty hood, 0 nothing here
for s, n in ((1920, "l"), (1120, "s")): save(f"face-{n}.webp", [fit(t, s) for t in pack(nx, ny)], 88)
save("body.webp", [fit(t, 960) for t in ((fixed - LOW) / SPAN, polish, steep, covs)], 86)
# the rings, unrolled: across is the angle, down is the radius from outside to inside
A0, A1 = R.R3[0] - .006, R.R1[1] + .006
def unroll(a, w, hh):
    t = np.pi / 2 - (np.arange(w) + .5) / w * 2 * np.pi; r = A1 - (np.arange(hh) + .5) / hh * (A1 - A0); mx = (r[:, None] * np.cos(t)[None] * R.K + N / 2 - .5).astype(np.float32); my = (-r[:, None] * np.sin(t)[None] * R.K + N / 2 - .5).astype(np.float32); return cv2.remap(a, mx, my, cv2.INTER_CUBIC)
W, HH = 8192, int(round(8192 / (2 * np.pi * .80) * (A1 - A0))); u = unroll(ringH, W, HH); ur = unroll(ringR, W, HH)
rad = A1 - (np.arange(HH) + .5) / HH * (A1 - A0); dt = 2 * np.pi * rad[:, None] / W; dr = (A1 - A0) / HH
nt = -cv2.Scharr(np.hstack([u[:, -2:], u, u[:, :2]]), cv2.CV_32F, 1, 0)[:, 2:-2] / 32 / dt; nr = cv2.Scharr(u, cv2.CV_32F, 0, 1) / 32 / dr      # along the clock, outward
for s, n in ((6144, "l"), (3584, "s")):
    q = lambda a: cv2.resize(a.astype(np.float32), (s, int(round(HH * s / W))), interpolation=cv2.INTER_AREA); save(f"rings-{n}.webp", [q(t) for t in pack(nt, nr)], 88)
q = lambda a: cv2.resize(a.astype(np.float32), (3072, int(round(HH * 3072 / W))), interpolation=cv2.INTER_AREA)
save("rings-body.webp", [q(t) for t in ((u - LOW) / SPAN, .14 + .86 * ur, np.clip(np.hypot(nt, nr) / 1.1, 0, 1))], 86)
np.savez(WORK / "pressed.npz", fixed=fixed.astype(np.float32), cover=cover.astype(np.float32), ring=ringH)
if "look" in sys.argv:
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools")); from look import shade
    full = np.where(cover > .5, fixed, ringH) * R.K; cv2.imwrite(str(WORK / "pressed.jpg"), shade(full.astype(np.float32)[::2, ::2] / 2, az=130, el=32, albedo=np.array([.42, .42, .43], np.float32)))
