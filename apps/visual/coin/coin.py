"""Puts the coin together: the turning rings, the fixed field, the figure, two discs, the rim.
Everything in coin radii; N pixels across.  coin.py <n of the carved figure>"""
import sys
import numpy as np
import cv2
import rings as R
from relief import WORK
N, K = R.N, R.K
SIZE, UP, DEPTH = .86, .004, .72             # the figure on the coin; its relief is struck a little flatter than carved
def figure(n):
    """height above the field and what it is made of (0 is the empty hood)"""
    z = np.load(WORK / f"figure-{n}.npz"); s = 1600 / (2 * K * SIZE); k = n / 1600
    u = ((np.arange(N, dtype=np.float32) + .5 - N / 2) / K / SIZE * 800 + 797) * k - .5; v = ((np.arange(N, dtype=np.float32) + .5 - N / 2) / K + UP) / SIZE * 800 * k + 800 * k - .5
    mx, my = np.broadcast_to(u[None], (N, N)).astype(np.float32), np.broadcast_to(v[:, None], (N, N)).astype(np.float32)
    h = cv2.remap(z["h"], mx, my, cv2.INTER_LINEAR, borderValue=0); kind = cv2.remap(z["mark"], mx, my, cv2.INTER_NEAREST, borderValue=1)
    return h * (SIZE / 800) * DEPTH, kind
def build(n, turns=(0, 0, 0)):
    H, raised = (lambda z: (z["h"].astype(np.float32), z["raised"].astype(np.float32) / 255))(np.load(WORK / "rings.npz")); r = R.R
    if any(turns):
        for (a, b), t in zip((R.R1, R.R2, R.R3), turns):
            M = cv2.getRotationMatrix2D((N / 2 - .5, N / 2 - .5), -np.degrees(t), 1); w = (r > a - .003) & (r < b + .003); H[w] = cv2.warpAffine(H, M, (N, N), flags=cv2.INTER_LINEAR)[w]; raised[w] = cv2.warpAffine(raised, M, (N, N), flags=cv2.INTER_LINEAR)[w]
    fig, kind = figure(n); on = (fig > .0012) | (kind == 0); mark = np.ones((N, N), np.float32); H[(r > R.FIELD_R) & (r > R.RIM)] = 0
    rim = np.where(r > R.RIM, np.sqrt(np.maximum(0, 1 - ((r - .9775) / .0232) ** 2)) * .017 + .003, -9); H = np.where(r > R.RIM, rim, H); raised = np.where(r > R.RIM, 1, raised)
    f = fig - .006; f = np.where(kind == 0, -.030, f); w2 = on & (f > H - 1e-4) | (kind == 0); H = np.where(w2, f, H); raised = np.where(w2, 0, raised)
    med, mr = R.medals(); w = med > -1; H = np.where(w, med + .042, H); raised = np.where(w, mr, raised); w2 &= ~w        # the discs lie on the hem and hold it
    a = np.arctan2(R.Y, R.X); reed = r > .9985 + .0022 * np.sign(np.sin(a * 240)); H = np.where(reed, -.085, H)
    mark = np.where(w2, kind, np.where(reed, 9, 8)).astype(np.float32)
    return H.astype(np.float32), mark, raised.astype(np.float32), w2 | w
if __name__ == "__main__":
    H, mark, raised, fixed = build(int(sys.argv[1])); np.savez(WORK / "coin.npz", h=H, mark=mark.astype(np.uint8), raised=(raised * 255).astype(np.uint8), fixed=fixed); print("coin", H.min(), H.max())
