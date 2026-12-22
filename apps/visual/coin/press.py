"""Strikes the coin into the pictures the page loads:  press.py <n of the carved figure>

face-*   slopes of everything that stands still (two tiles: across, up)
body     height; polish; the lines that shine in antimatter; what is metal (1), hood (.5) or nothing (0)
rings-*  the three turning rings unrolled: across is the angle, down is from outside to inside
rings-body  height, polish, lines"""
import os
import sys
from pathlib import Path
import cv2
import numpy as np
import coin
import metals
import rings as R
N, K = R.N, R.K; OUT = Path(__file__).resolve().parent.parent / "assets"; px = 1 / K
LOW, SPAN = -.036, .132
G = lambda a, s: cv2.GaussianBlur(a, (0, 0), s)
H, mark, raised, over = coin.build(int(sys.argv[1])); H = G(H, .7)
r = R.R; inring = (r > R.FIELD_R + .001) & (r < R.RIM - .001); void = mark == 0
still = (~inring) | over | void; flat = np.where(r > .985, np.maximum(H, -.002), H); fixed = np.where(still, flat, -.012).astype(np.float32)
def tiles(h, kind, up):
    q = metals.maps(h, kind, up, K); a = metals.skin("antimatter", h, kind, up, K)[..., 5].astype(np.float32) / 255
    polish = np.clip(.20 + .24 * q["fig"] + q["ridge"] * .65 + .75 * q["trim"] - .4 * q["hollow"] - .35 * q["crease"], .04, 1); return np.where(kind == 0, 0, polish), a
def slopes(a): return -cv2.Scharr(a, cv2.CV_32F, 1, 0) / 32 / px, cv2.Scharr(a, cv2.CV_32F, 0, 1) / 32 / px
def pack(nx, ny): l = np.sqrt(nx * nx + ny * ny + 1); return nx / l * .5 + .5, ny / l * .5 + .5
def save(name, t, q):
    p = np.round(np.clip(np.vstack(t), 0, 1) * 255).astype(np.uint8); cv2.imwrite(str(OUT / name), p, [cv2.IMWRITE_WEBP_QUALITY, q]); print(name, p.shape, os.path.getsize(OUT / name) // 1024, "KB")
fit = lambda a, s: cv2.resize(a.astype(np.float32), (s, s), interpolation=cv2.INTER_AREA)
nx, ny = slopes(fixed); polish, line = tiles(np.where(still, H, -.012).astype(np.float32), np.where(still, mark, 8), np.where(still, raised, 0)); cover = np.where(void, .5, still.astype(np.float32))
for s, n in ((1920, "l"), (1120, "s")): save(f"face-{n}.webp", [fit(t, s) for t in pack(nx, ny)], 88)
save("body.webp", [fit(t, 960) for t in ((fixed - LOW) / SPAN, polish, line * still, cover)], 86)
# the rings alone, unrolled
z = np.load(coin.WORK / "rings.npz"); h = z["h"].astype(np.float32); up = z["raised"].astype(np.float32) / 255; polish, line = tiles(h, np.full((N, N), 8, np.float32), up)
A0, A1 = R.R3[0] - .006, R.R1[1] + .006; W = 8192; HH = int(round(W / (2 * np.pi * .80) * (A1 - A0)))
t = np.pi / 2 - (np.arange(W) + .5) / W * 2 * np.pi; rad = A1 - (np.arange(HH) + .5) / HH * (A1 - A0); mx = (rad[:, None] * np.cos(t)[None] * K + N / 2 - .5).astype(np.float32); my = (-rad[:, None] * np.sin(t)[None] * K + N / 2 - .5).astype(np.float32)
u, up, ul = (cv2.remap(a, mx, my, cv2.INTER_LINEAR) for a in (h, polish.astype(np.float32), line.astype(np.float32))); dt = 2 * np.pi * rad[:, None] / W; dr = (A1 - A0) / HH
nt = -cv2.Scharr(np.hstack([u[:, -2:], u, u[:, :2]]), cv2.CV_32F, 1, 0)[:, 2:-2] / 32 / dt; nr = cv2.Scharr(u, cv2.CV_32F, 0, 1) / 32 / dr
for s, n in ((6144, "l"), (3584, "s")): q = lambda a: cv2.resize(a.astype(np.float32), (s, int(round(HH * s / W))), interpolation=cv2.INTER_AREA); save(f"rings-{n}.webp", [q(a) for a in pack(nt, nr)], 88)
q = lambda a: cv2.resize(a.astype(np.float32), (3072, int(round(HH * 3072 / W))), interpolation=cv2.INTER_AREA); save("rings-body.webp", [q(a) for a in ((u - LOW) / SPAN, up, ul)], 86)
print("low", LOW, "span", SPAN, "rings", R.R1, R.R2, R.R3, "unrolled", A0, A1)
