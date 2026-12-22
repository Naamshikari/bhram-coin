"""The rings on their way, and the coin in separate layers.   Needs a finished coin (coin.npz, rings.npz).
  turn.py clip <file.mp4> [seconds] [size]      the figure stands, the three rings run against each other and fall into place
  turn.py layers <folder> <size>                still.webp, words.webp, walls.webp, sky.webp: the rings are lit from all sides, so they may be turned flat
  turn.py frame <file.png> <0..1>"""
import subprocess
import sys
from relief import *
import gild
import metals
B8 = gild.B8; M, PAD = 1920, 40; K = M / 2; n = M + 2 * PAD; RINGS = ((.900, .951), (.806, .894), (.676, .800))
def small(a, nearest=False): return cv2.resize(a, (M, M), interpolation=cv2.INTER_NEAREST if nearest else cv2.INTER_AREA)
q = lambda a, c: np.pad(a, PAD, constant_values=c)
Y, X = np.mgrid[0:n, 0:n].astype(np.float32) - (n / 2 - .5); r = np.hypot(X, Y) / K
def plates():
    z = np.load(WORK / "coin.npz"); h = metals.G(q(small(z["h"].astype(np.float32)), -.085), .5) * K; mark = q(small(z["mark"], True), 9).astype(np.float32); raised = q(small(z["raised"].astype(np.float32)), 0) / 255; fixed = q(small(z["fixed"].astype(np.uint8), True), 0) > 0
    mark[r > 1.0005] = 10; z = np.load(WORK / "rings.npz"); rh = metals.G(q(small(z["h"].astype(np.float32)), -.085), .5) * K; up = q(small(z["raised"].astype(np.float32)), 0) / 255; ground = q(small(z["ground"].astype(np.float32)), 0) / 255
    rm = np.where((ground > .5) & (up < .22), 11, 8).astype(np.float32); return h, mark, raised, fixed, rh, rm, up
def satin(h, mark, S, boxes, key):
    b = f32(boxes); b[:, :3] /= np.linalg.norm(b[:, :3], axis=1, keepdims=True); rgb = np.empty((n, n, 3), np.float32); lib.satin(ptr(f32(h)), ptr(f32(mark)), S.ctypes.data_as(B8), n, ptr(b), len(b), ptr(f32(key)), ptr(rgb)); return rgb
def turned(a, deg, how=cv2.INTER_LINEAR): return cv2.warpAffine(a, cv2.getRotationMatrix2D((n / 2 - .5, n / 2 - .5), -deg, 1), (n, n), flags=how, borderMode=cv2.BORDER_REPLICATE)
class Wheels:
    def __init__(s):
        h, mark, raised, s.fixed, rh, rm, up = plates(); s.still = gild.paint(h, mark, raised, K); s.h, s.mark = h, mark; s.S = gild.skin(rh / K, rm, up, K); s.rh = gild.scratch(rh, rm, up, K); s.rm = rm; s.on = [(r > a - .004) & (r < b + .004) for a, b in RINGS]
    def at(s, turns):
        H, S, kind = s.h.copy(), np.zeros((n, n, 8), np.uint8), s.rm.copy(); run = np.zeros((n, n), bool)
        for w, t in zip(s.on, turns):
            f = w & ~s.fixed; run |= f; H[f] = turned(s.rh, t, cv2.INTER_CUBIC)[f]; kind[f] = turned(s.rm, t, cv2.INTER_NEAREST)[f]
            for c in (0, 4): S[..., c:c + 4][f] = turned(s.S[..., c:c + 4].copy(), t)[f]
        rgb = satin(H, np.where(run, kind, 10), S, gild.BOXES, gild.KEY); gild.enamel(rgb, np.where(run, kind, 10), K); return np.where(run[..., None], rgb, s.still)
def picture(rgb, size, margin=.022):
    out = gild.finish(rgb).astype(np.float32); k = int(round(size * (1 - 2 * margin) / M * n)); out = cv2.resize(out, (k, k), interpolation=cv2.INTER_AREA); c = (k - size) // 2; page = np.zeros((size, size, 3), np.float32); a = max(0, -c); b = max(0, c); w = min(k, size); page[a:a + w, a:a + w] = out[b:b + w, b:b + w]; return page
def clip(name, seconds=7.0, size=1440, fps=30):
    w = Wheels(); p = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{size}x{size}", "-r", str(fps), "-i", "-", "-c:v", "libx264", "-preset", "slow", "-crf", "15", "-pix_fmt", "yuv420p", "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-vf", "scale=out_color_matrix=bt709:out_range=tv", "-movflags", "+faststart", name], stdin=subprocess.PIPE); g = np.random.default_rng(1); end = None
    for i in range(int(seconds * fps)):
        t = i / fps; k = max(0., 1 - t / (seconds - 1.1)) ** 2
        if k == 0 and end is not None: page = end
        else: page = picture(w.at((78 * k, -104 * k, 62 * k)), size); end = page
        fade = min(1, .02 + t / .6); fade = fade * fade * (3 - 2 * fade); p.stdin.write(np.clip(page * fade + g.random(page.shape, np.float32) * .8 * (page > 1) + .1, 0, 255).astype(np.uint8).tobytes())
        if i % 10 == 0: print(i, flush=True)
    p.stdin.close(); p.wait(); print("DONE", name)
def layers(folder, sizes):
    w = Wheels(); folder = Path(folder); folder.mkdir(parents=True, exist_ok=True)
    around = [(np.cos(a) * .85, np.sin(a) * .85, .55, .34, .34, .22, .62, .59, .54) for a in np.arange(6) / 6 * 2 * np.pi]
    flat = satin(w.rh, w.rm, w.S, [(.01, .01, 1, .5, .5, .3, 1.15, 1.09, .99)] + around, (.01, .01, 1, .9, .16, .152, .142)); soft = lambda m, s=.6: metals.G(m.astype(np.float32), s)
    ring_all = (r > RINGS[2][0] - .003) & (r < RINGS[0][1] + .003); alone = ~(ring_all & ~w.fixed) & (r < 1.0005); a = soft(alone)
    L = np.array([-.34, -.78]) / np.hypot(.34, .78); shade = turned(w.fixed.astype(np.float32), 0); sh = metals.G(shade, 9); sh = cv2.warpAffine(sh, np.float32([[1, 0, -L[0] * 9], [0, 1, -L[1] * 9]]), (n, n)); under = np.clip(sh * 1.0, 0, 1) * .62 * soft(ring_all)
    out = {"still": (gild.finish(w.still), np.clip(a + (1 - a) * under, 0, 1), a)}
    for (lo, hi), name in zip(RINGS, ("words", "walls", "sky")): m = soft((r > lo - .003) & (r < hi + .003)); out[name] = (gild.finish(flat), m, m)
    for size in sizes:
        for name, (c, al, cover) in out.items():
            pre = c * cover[..., None]; k = int(round(size / M * n)); P, A = cv2.resize(pre, (k, k), interpolation=cv2.INTER_AREA), cv2.resize(al, (k, k), interpolation=cv2.INTER_AREA); b = (k - size) // 2; P, A = P[b:b + size, b:b + size], A[b:b + size, b:b + size]
            im = np.concatenate([(P / np.maximum(A, 1e-3)[..., None])[..., ::-1], A[..., None] * 255], 2).clip(0, 255).round().astype(np.uint8); f = folder / f"coin-{name}-{size}.webp"; cv2.imwrite(str(f), im, [cv2.IMWRITE_WEBP_QUALITY, 88]); print(f.name, f.stat().st_size // 1024, "KB")
if __name__ == "__main__":
    a = sys.argv[1:]
    if a[0] == "clip": clip(a[1], *(float(a[2]) if len(a) > 2 else 7.0,), *(int(a[3]) if len(a) > 3 else 1440,))
    elif a[0] == "layers": layers(a[1], [int(x) for x in a[2:]])
    else: k = float(a[2]); cv2.imwrite(a[1], picture(Wheels().at((78 * k, -104 * k, 62 * k)), 1440)[..., ::-1])
