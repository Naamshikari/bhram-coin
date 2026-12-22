"""Sculpting in relief: the surface is a height for every point of the plan.

Plan units: 1600 across, x right, y down, heights in the same unit. A piece of
cloth is an outline, a body given by a few heights, and folds drawn one by one:
each fold is a curve with its width on either side and its height, so a fold can
be sharp on one side, soft on the other, and die away where the cloth is calm."""
import ctypes as C
import os
import subprocess
from pathlib import Path
import cv2
import numpy as np

WORK = Path(os.environ.get("COIN_WORK", "/home/claude/coinwork")); HERE = Path(__file__).resolve().parent
_so = WORK / "relief.so"
if not _so.exists() or _so.stat().st_mtime < (HERE / "relief.c").stat().st_mtime:
    subprocess.run(["cc", "-O3", "-march=native", "-ffast-math", "-fopenmp", "-shared", "-fPIC", "-o", str(_so), str(HERE / "relief.c"), "-lm"], check=True)
lib = C.CDLL(str(_so)); FP = C.POINTER(C.c_float)
def ptr(a): return a.ctypes.data_as(FP)
def f32(a): return np.ascontiguousarray(a, np.float32)

def spline(points, step=3.0):
    """Smooth curve through the points (all columns), spaced evenly by length."""
    p = np.array(points, float)
    if len(p) == 2: q = np.linspace(p[0], p[1], 40)
    else:
        e = np.vstack([2 * p[0] - p[1], p, 2 * p[-1] - p[-2]]); d = np.linalg.norm(np.diff(e[:, :2], axis=0), axis=1) ** .5 + 1e-6; k = np.concatenate([[0], np.cumsum(d)]); out = []
        for i in range(1, len(e) - 2):
            a, b, c, g = e[i - 1:i + 3]; t0, t1, t2, t3 = k[i - 1:i + 3]; t = np.linspace(t1, t2, 24, endpoint=i == len(e) - 3)[:, None]
            A1 = (t1 - t) / (t1 - t0) * a + (t - t0) / (t1 - t0) * b; A2 = (t2 - t) / (t2 - t1) * b + (t - t1) / (t2 - t1) * c; A3 = (t3 - t) / (t3 - t2) * c + (t - t2) / (t3 - t2) * g
            B1 = (t2 - t) / (t2 - t0) * A1 + (t - t0) / (t2 - t0) * A2; B2 = (t3 - t) / (t3 - t1) * A2 + (t - t1) / (t3 - t1) * A3; out.append((t2 - t) / (t2 - t1) * B1 + (t - t1) / (t2 - t1) * B2)
        q = np.concatenate(out)
    l = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(q[:, :2], axis=0), axis=1))]); n = max(3, int(l[-1] / step) + 1)
    return np.stack([np.interp(np.linspace(0, l[-1], n), l, q[:, i]) for i in range(q.shape[1])], 1)

DEEP = 1.5                                    # folds are cut half as deep again as they are written down
class Relief:
    def __init__(s, n):
        s.n = n; s.k = n / 1600; s.h = np.zeros((n, n), np.float32); s.mark = np.ones((n, n), np.float32)
        s.a, s.b = np.empty((n, n), np.float32), np.empty((n, n), np.float32); s.y, s.x = np.mgrid[0:n, 0:n].astype(np.float32); s.x = (s.x + .5) / s.k; s.y = (s.y + .5) / s.k
    def mask(s, outline, smooth=True):
        p = spline(list(outline) + [outline[0]], 2) if smooth else np.array(outline, float); m = np.zeros((s.n, s.n), np.uint8)
        cv2.fillPoly(m, [np.round((p[:, :2] * s.k - .5) * 256).astype(np.int32)], 1, cv2.LINE_8, 8); return m > 0
    def body(s, points, stiff=0.0):
        """A calm surface through a few heights (x, y, h)."""
        p = np.array(points, float); c = p[:, :2] / 400; r = np.linalg.norm(c[:, None] - c[None], axis=2); phi = lambda q: np.where(q > 1e-9, q * q * np.log(np.maximum(q, 1e-9)), 0)
        m = len(p); A = np.zeros((m + 3, m + 3)); A[:m, :m] = phi(r) + np.eye(m) * stiff; A[:m, m] = 1; A[:m, m + 1:] = c; A[m, :m] = 1; A[m + 1:, :m] = c.T; w = np.linalg.solve(A, np.concatenate([p[:, 2], [0, 0, 0]]))
        g = 200; yy, xx = (np.mgrid[0:g, 0:g] + .5) * (1600 / g) / 400; z = w[m] + w[m + 1] * xx + w[m + 2] * yy
        for i in range(m): z += w[i] * phi(np.hypot(xx - c[i, 0], yy - c[i, 1]))
        z = cv2.resize(z.astype(np.float32), (s.n, s.n), interpolation=cv2.INTER_LINEAR); return cv2.GaussianBlur(z, (0, 0), 6 * s.k)     # bicubic bends straight slopes and leaves a comb
    def folds(s, strokes, power=1.35, soft=2.5):
        """Strokes: list of points (x, y, left, right, height)."""
        F = np.zeros((s.n, s.n), np.float32)
        for q in strokes: s.stroke(F, q, power, soft)
        for i, q in enumerate(strokes):                             # beside every fold a fine crease or two, as a graver leaves them
            p = spline(q, 9); t = np.gradient(p[:, :2], axis=0); t /= np.linalg.norm(t, axis=1, keepdims=True) + 1e-9; u = np.linspace(0, 1, len(p)); high = p[:, 4].max()
            if high < 6 or len(p) < 6: continue
            for side, k, off, a, b in ((1, 2, .46, .12, .74), (-1, 3, .58, .30, .92), (1, 2, .74, .48, .97)):
                w = p[:, k] * off + 1.2 * np.sin(u * 9 + i); x = p[:, 0] + side * t[:, 1] * w; y = p[:, 1] - side * t[:, 0] * w; e = np.sin(np.pi * np.clip((u - a) / (b - a), 0, 1)) ** .7; on = (u >= a) & (u <= b)
                if on.sum() > 4: s.stroke(F, np.stack([x, y, 1.7 + 0 * u, 1.7 + 0 * u, -.085 * high * e - 1e-4], 1)[on], 1.2, 0)
        return F
    def stroke(s, F, q, power=1.35, soft=2.5):
        p = spline(q, 2.5); p[:, :4] *= s.k; p[:, 4] *= DEEP; p[:, :2] -= .5; p[:, 2:4] = np.maximum(p[:, 2:4], .6); p = f32(p); lib.ridge(ptr(F), s.n, ptr(p), len(p), C.c_float(power), C.c_float(soft * DEEP), ptr(s.a), ptr(s.b))
    def lay(s, z, m, round_=7, drop=7, mark=None, over=True):
        """Puts a piece on the work; its edge turns down over 'round_'."""
        d = cv2.distanceTransform(np.pad(m.astype(np.uint8), 1), cv2.DIST_L2, cv2.DIST_MASK_PRECISE)[1:-1, 1:-1] / s.k; e = np.clip(1 - d / round_, 0, 1); z = z * s.k if z.max() < 1e8 else z
        z = z - drop * s.k * (1 - np.sqrt(np.maximum(0, 1 - e * e))); w = m & (z > s.h) if not over else m; s.h[w] = z[w]
        if mark is not None: s.mark[w] = mark
        return w
    def tube(s, q, flat=1.0, mark=2.0, step=2.0, smooth=True):
        """Points (x, y, z, r)."""
        p = (spline(q, step) if smooth else np.array(q, float)) * s.k; p[:, :2] -= .5; p = f32(p); lib.tube(ptr(s.h), ptr(s.mark), s.n, ptr(p), len(p), C.c_float(flat), C.c_float(mark))
    def solids(s, q, box, mark=3.0):
        q = f32(np.array(q, float) * s.k); g = np.full((s.n, s.n), -1e6, np.float32); b = [int(v * s.k) for v in box]; lib.solids(ptr(g), s.n, ptr(q), len(q), *b, C.c_float(300 * s.k), C.c_float(-40 * s.k)); w = g > s.h; s.h[w] = g[w]; s.mark[w] = mark; return w

def camera(n, cam):
    """cam: ('front', cx, cy, half) in shares of the plan, or ('angle', turn, tilt, half, cx, cy)."""
    if cam[0] == "front": _, cx, cy, half = cam; return [cx * n, cy * n, n * 3, cx * n, cy * n, 0, 0, -1, 0, -half * n]
    _, turn, tilt, half = cam[:4]; cx, cy = cam[4:6] if len(cam) > 4 else (.5, .5); a, b = np.radians(turn), np.radians(tilt); d = np.array([np.sin(a) * np.cos(b), np.sin(b), np.cos(a) * np.cos(b)]) * n * 2.6
    return [cx * n + d[0], cy * n + d[1], d[2] + .03 * n, cx * n, cy * n, .03 * n, 0, -1, 0, half / 2.6]
def light(h, mark, cam, size, spp=24, lights=None, sky=(.035, .035, .038), clay=.5, seed=1):
    n = len(h); lights = lights if lights is not None else [(-.95, -1.0, .80, .16, 2.3), (1.6, .2, .55, .5, .22)]; c = camera(n, cam)
    L = f32([(x * n + n / 2, y * n + n / 2, z * n, r * n, *(np.array([1, 1, 1.]) * p * n * n)) for x, y, z, r, p in lights]); c = f32(c); w, H = size if isinstance(size, tuple) else (size, size)
    rgb = np.empty((H, w, 3), np.float32); lib.trace(ptr(h), ptr(f32(mark)), n, ptr(c), ptr(L), len(L), ptr(f32(sky)), C.c_float(clay), ptr(rgb), w, H, spp, C.c_uint32(seed)); return rgb
def develop(rgb, gain=1.0):
    x = np.maximum(rgb * gain, 0); x = x * (2.51 * x + .03) / (x * (2.43 * x + .59) + .14); return np.round(np.clip(x, 0, 1) ** (1 / 2.2) * 255).astype(np.uint8)[..., ::-1]
