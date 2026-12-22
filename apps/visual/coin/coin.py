"""Puts the coin together: the turning rings, the fixed field, the figure, two discs, the rim.
Everything in coin radii; N pixels across.  coin.py <n of the carved figure>"""
import sys
import numpy as np
import cv2
import rings as R
from relief import WORK
N, K = R.N, R.K
SIZE, UP, DEPTH = .93, .004, .72             # the figure on the coin; its relief is struck a little flatter than carved
def figure(n):
    """height above the field and what it is made of (0 is the empty hood)"""
    z = np.load(WORK / f"figure-{n}.npz"); s = 1600 / (2 * K * SIZE); k = n / 1600
    u = ((np.arange(N, dtype=np.float32) + .5 - N / 2) / K / SIZE * 800 + 797) * k - .5; v = ((np.arange(N, dtype=np.float32) + .5 - N / 2) / K + UP) / SIZE * 800 * k + 800 * k - .5
    mx, my = np.broadcast_to(u[None], (N, N)).astype(np.float32), np.broadcast_to(v[:, None], (N, N)).astype(np.float32)
    h = cv2.remap(z["h"], mx, my, cv2.INTER_LINEAR, borderValue=0); kind = cv2.remap(z["mark"], mx, my, cv2.INTER_NEAREST, borderValue=1)
    return h * (SIZE / 800) * DEPTH, kind
def micro():
    """Letters a two-hundredth of the coin high, for whoever takes a glass to it."""
    m = R.canvas(); r, size = .9725, .0092; body = "NOTHING COMES FROM NOTHING · ONE THING IS NOT IN TWO PLACES · TIME GOES ONE WAY · 369 000 000 · "; k = 6; run = lambda t: R.width(body * k, size, R.WORDS, t); t = .12
    while run(.12) > np.pi * 2 * r: k -= 1
    for _ in range(4): t += (np.pi * 2 * r - run(t)) / size / len(body * k)
    R.text(m, body * k, r, size, np.pi / 2, R.WORDS, t, 0, True); return R.bevel(m, .0008, 1.0)
def build(n, turns=(0, 0, 0)):
    """height; what it is made of (0 hood, 1 to 7 the figure, 8 the coin, 9 its edge, 11 the coloured ground); how raised; what stands still above the rings"""
    z = np.load(WORK / "rings.npz"); H, raised, ground = z["h"].astype(np.float32), z["raised"].astype(np.float32) / 255, z["ground"].astype(np.float32) / 255; r = R.R
    if any(turns):
        for (a, b), t in zip((R.R1, R.R2, R.R3), turns):
            M = cv2.getRotationMatrix2D((N / 2 - .5, N / 2 - .5), -np.degrees(t), 1); w = (r > a - .003) & (r < b + .003)
            for q in (H, raised, ground): q[w] = cv2.warpAffine(q, M, (N, N), flags=cv2.INTER_LINEAR)[w]
    mark = np.where((ground > .5) & (raised < .22), 11, 8).astype(np.float32); c = (R.RIM + 1) / 2 + .0005
    a = np.arctan2(R.Y, R.X); rim = np.maximum(0, 1 - np.abs((r - c) / (1.0025 - c)) ** 2.5) ** .45 * .017 + .003          # a full rim: reeds on its shoulder, two fine lines, and between them the laws once more, cut very small
    rim -= .0040 * np.abs(np.sin(a * 120)) ** 1.6 * np.clip((r - .9875) / .0030, 0, 1) + .0016 * sum(np.clip(1 - np.abs(r - q) / .0008, 0, 1) for q in (.9668, .9782)) + .0016 * micro(); H = np.where(r > R.RIM, rim, H); raised = np.where(r > R.RIM, 1, raised)
    med, mr = z["mh"].astype(np.float32), z["mr"].astype(np.float32) / 255; w = med > -1; H = np.where(w, med, H); raised = np.where(w, mr, raised); mark = np.where(w, 8, mark)
    fig, kind = figure(n); f = np.where(kind == 0, -.030, fig - .006); front = w & (med > .020)                    # the two great discs lie on the hem and hold it
    w2 = ((fig > .0012) & (f > H - 1e-4) | (kind == 0)) & ~front; H = np.where(w2, f, H); raised = np.where(w2, 0, raised); mark = np.where(w2, kind, mark)
    reed = r > .9990 + .0018 * np.cos(a * 240); H = np.where(reed, -.085, H); mark = np.where(reed, 9, mark)
    return H.astype(np.float32), mark.astype(np.float32), raised.astype(np.float32), w2 | w
if __name__ == "__main__":
    H, mark, raised, fixed = build(int(sys.argv[1])); np.savez(WORK / "coin.npz", h=H, mark=mark.astype(np.uint8), raised=(raised * 255).astype(np.uint8), fixed=fixed); print("coin", H.min(), H.max())
