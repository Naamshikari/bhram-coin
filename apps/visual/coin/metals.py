"""Three metals that are not of this earth, on the finished coin, lit in the dark.
  metals.py <spp> <size> <metal>:<name>:<camera> ...    camera as in relief.light

osmium      the densest thing there is: black in the depth, cold blue where an edge is worn
bismuth     a skin a few hundred nanometres thick; its colour is interference and moves with the angle
antimatter  darker than black; it returns no light, and gives off its own along every engraved line"""
import ctypes as C
import sys
from relief import *
B8 = C.POINTER(C.c_uint8)
G = lambda a, s: cv2.GaussianBlur(a, (0, 0), s)
sq = lambda c: np.sqrt(np.clip(np.array(c, np.float32), 0, 1)) * 255
def maps(h, mark, raised, K):
    """What the hand of an engraver knows: where metal is worn, where dirt stays, which lines are cut."""
    m = mark; void = m == 0; hh = np.where(void, .02, h); u = K / 1280
    fine = (hh - G(hh, 3.2 * u)) * 1000; wide = (hh - G(hh, 13 * u)) * 1000
    ridge = np.clip(fine / 2.2, 0, 1) * .6 + np.clip(wide / 8, 0, 1) * .6; crease = np.clip(-fine / 1.7, 0, 1); hollow = np.clip(-wide / 9, 0, 1)
    fig = (m >= 1) & (m <= 7); trim = np.isin(m, (2, 4)).astype(np.float32); trim = np.where(fig, trim, raised)
    return dict(ridge=np.clip(ridge, 0, 1), crease=crease, hollow=hollow, fig=fig.astype(np.float32), trim=trim, void=void)
def mix(a, b, t): t = t[..., None]; return np.array(a, np.float32) * (1 - t) + np.array(b, np.float32) * t
def skin(kind, h, mark, raised, K):
    q = maps(h, mark, raised, K); n = len(h); S = np.zeros((n, n, 6), np.uint8); film = np.zeros((n, n), np.float32); give = film.copy()
    up = np.clip(.28 * q["fig"] + q["ridge"] * .75 + .85 * q["trim"] - .5 * q["hollow"] - .35 * q["crease"], 0, 1)
    if kind == "osmium":
        c = mix((.018, .021, .030), (.30, .335, .40), up); edge = np.clip(q["ridge"] * 1.5 - .55, 0, 1) ** 1.5; c = c * (1 - edge[..., None]) + np.array((.34, .56, .98), np.float32) * edge[..., None]; rough = .50 - .24 * up
    elif kind == "bismuth":
        y, x = (np.mgrid[0:n, 0:n].astype(np.float32) - n / 2) / K; a = np.zeros((n, n), np.float32)
        # hopper crystal: squares in squares; each terrace has its own thickness
        def steps(size, turn, seed):
            u, v = x * np.cos(turn) - y * np.sin(turn), x * np.sin(turn) + y * np.cos(turn); i, j = np.floor(u / size), np.floor(v / size); d = np.maximum(np.abs(u / size - i - .5), np.abs(v / size - j - .5)); r = np.modf(np.abs(np.sin(i * 127.1 + j * 311.7 + seed) * 43758.5))[0]; return np.floor(d * 14) + r * 7
        fl = (1 - q["fig"]) * (1 - q["trim"]); a = steps(.17, .38, 1.) * fl
        film = 105 + (h - h.min()) * 760 + a * 6.5 + 26 * G(np.random.default_rng(4).normal(size=(n, n)).astype(np.float32), 60 * K / 1280) * 60 * K / 1280 * 3.5 * .3; film = np.clip(film, 60, 420)
        c = mix((.10, .10, .105), (.95, .93, .92), np.clip(up * .8 + .22, 0, 1)); rough = .44 - .20 * up
    elif kind == "antimatter":
        c = mix((.0018, .0019, .0022), (.012, .013, .016), up); rough = .46 - .16 * up
        line = q["crease"] * q["fig"] * .62 + np.where(q["fig"] > 0, (mark == 2) * np.clip(.35 + q["ridge"], 0, 1), 0) * .75; signs = (1 - q["fig"]) * raised
        r = np.hypot(*((np.mgrid[0:n, 0:n].astype(np.float32) - n / 2) / K)); signs = signs * np.where(r > .952, .0, 1) ; signs = np.maximum(signs * .95, (1 - q["fig"]) * (r < .952) * q["crease"] * .25); rim = np.exp(-((r - .9775) / .0016) ** 2) * .8
        give = np.clip(np.maximum(np.maximum(line, signs), rim), 0, 1) * ~q["void"]
    else: raise SystemExit("no such metal: " + kind)
    S[..., :3] = sq(c); S[..., 3] = np.clip(rough, .05, 1) * 255; S[..., 4] = np.clip(film / 5, 0, 255); S[..., 5] = give * 255; return S
#         direction (y is down)  wide  high  soft   light
BOXES = {"osmium": [(-.60, -.62, .50, .42, .30, .30, 7.0, 7.3, 8.0), (.93, .10, .30, .12, .90, .16, 3.4, 4.6, 7.4), (.10, .90, .30, .8, .08, .14, .9, 1.1, 1.6), (-.12, -.30, .95, .30, .10, .30, .42, .45, .52)],
         "bismuth": [(-.55, -.62, .55, .50, .36, .34, 6.2, 6.2, 6.2), (.90, .12, .36, .18, .90, .22, 3.6, 3.6, 3.8), (.10, .90, .36, .9, .14, .2, 1.8, 1.7, 1.7), (-.10, -.25, .96, .34, .14, .34, .62, .62, .64)],
         "antimatter": [(-.60, -.66, .44, .30, .22, .22, 5.5, 6.0, 7.0), (.95, .10, .26, .06, .90, .10, 5.0, 6.2, 9.0)]}
GLOW = {"osmium": (0, 0, 0), "bismuth": (0, 0, 0), "antimatter": (.95, 1.18, 1.75)}
def shot(h, mark, S, kind, cam, size, spp, seed=1):
    n = len(h); b = f32(BOXES[kind]); b[:, :3] /= np.linalg.norm(b[:, :3], axis=1, keepdims=True); w, H = size if isinstance(size, tuple) else (size, size); rgb = np.empty((H, w, 3), np.float32)
    lib.metal(ptr(h), ptr(f32(mark)), S.ctypes.data_as(B8), n, ptr(f32(camera(n, cam))), ptr(b), len(b), ptr(f32(GLOW[kind])), C.c_float(.10), ptr(rgb), w, H, spp, C.c_uint32(seed)); return rgb
def bloom(x, k=.07, s=1.0):
    u = x.shape[1] / 1000 * s; return x * (1 - k) + k * (G(x, 3 * u) * .5 + G(x, 11 * u) * .3 + G(x, 38 * u) * .2) * 1.4
def load(pad=80):
    z = np.load(WORK / "coin.npz"); N = len(z["h"]); q = lambda a, c: np.pad(a, pad, constant_values=c); h = G(q(z["h"], -.085), .75) * (N / 2); mark = q(z["mark"], 9).astype(np.float32); r = q(z["raised"], 0).astype(np.float32) / 255
    y, x = np.mgrid[0:len(h), 0:len(h)].astype(np.float32) - len(h) / 2; mark[np.hypot(x, y) > N / 2 * 1.0005] = 10; return h, mark, r, N, pad
if __name__ == "__main__":
    h, mark, r, N, pad = load(); n = len(h); spp, size = int(sys.argv[1]), int(sys.argv[2]); S = {}
    for a in sys.argv[3:]:
        kind, name, c = a.split(":"); c = [float(t) for t in c.split(",")]; at = lambda t: (t * N + pad) / n; cam = ("front", at(c[0]), at(c[1]), c[2] * N / n) if len(c) == 3 else ("angle", *c[:3], *([at(c[3]), at(c[4])] if len(c) > 3 else [.5, .5]))
        if kind not in S: S = {kind: skin(kind, h / (N / 2), mark, r, N / 2)}
        cv2.imwrite(str(WORK / f"{name}.png"), develop(bloom(shot(h, mark, S[kind], kind, cam, size, spp), .16 if kind == "antimatter" else .05), 1.0)); print(name, flush=True)
