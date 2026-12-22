"""The coin for every app, from one picture:  make.py <gold-final-transparent.png>      (marks are drawn from mark.svg by marks.mjs)"""
import sys
from pathlib import Path
import cv2
import numpy as np
D = Path(__file__).resolve().parent; a = cv2.imread(sys.argv[1], -1).astype(np.float32); n = len(a); al = a[..., 3]; ys = np.where(al.max(1) > 128)[0]; e = ys[0]; a = a[e:n - e, e:n - e]
def size(s):
    p = a[..., :3] * a[..., 3:] / 255; p, k = (cv2.resize(q, (s, s), interpolation=cv2.INTER_AREA) for q in (p, a[..., 3]))
    if s < 700: m = {96: .55, 192: .45, 320: .35}.get(s, .25); p = np.clip(p + (p - cv2.GaussianBlur(p, (0, 0), .8)) * m, 0, 255) * (k[..., None] > 0)
    return p, k
for s, q in ((1440, 90), (1024, 90), (640, 90), (320, 90), (192, 90), (96, 90)):
    p, k = size(s); im = np.concatenate([np.minimum(p / np.maximum(k, 1)[..., None] * 255, 255), k[..., None]], 2).round().astype(np.uint8); f = D / f"coin-{s}.webp"; cv2.imwrite(str(f), im, [cv2.IMWRITE_WEBP_QUALITY, q]); print(f.name, f.stat().st_size // 1024, "KB")
def on(size_, share, name, ground=None):
    s = int(round(size_ * share)); p, k = size(s); c = (size_ - s) // 2; g = np.zeros((size_, size_, 4), np.float32)
    if ground is not None: g[:] = (*ground, 255)
    v = g[c:c + s, c:c + s]; A = k[..., None] / 255; v[..., :3] = p + v[..., :3] * (1 - A) if ground is not None else p / np.maximum(A, .004); v[..., 3] = np.maximum(v[..., 3], k); cv2.imwrite(str(D / name), g.clip(0, 255).round().astype(np.uint8), [cv2.IMWRITE_PNG_COMPRESSION, 9]); print(name)
on(1024, .90, "icon-1024.png", (0, 0, 0)); on(512, .94, "icon-512.png", (0, 0, 0)); on(192, .96, "icon-192.png", (0, 0, 0)); on(180, .92, "apple-touch-icon.png", (0, 0, 0)); on(512, .76, "icon-maskable-512.png", (0, 0, 0)); on(1024, .62, "adaptive-foreground-1024.png"); on(1024, .80, "splash-1024.png")
