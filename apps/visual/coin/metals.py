"""Three metals that are not of this earth, on the finished coin, lit in the dark.
  metals.py <spp> <size> <metal>:<name>:<camera> ...    camera as in relief.light

osmium      the densest thing there is: black in the depth, cold blue where an edge is worn
bismuth     a skin a few hundred nanometres thick; its colour is interference and moves with the angle
antimatter  darker than black; it returns no light, and gives off its own along every engraved line"""
import ctypes as C
import os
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
    deep = G((mark == 11).astype(np.float32), .8)[..., None]           # the ground of the Egyptian band has a colour of its own
    if kind == "osmium":
        c = mix((.020, .024, .034), (.42, .46, .54), up); edge = np.clip(q["ridge"] * 1.5 - .55, 0, 1) ** 1.5; c = c * (1 - edge[..., None]) + np.array((.34, .56, .98), np.float32) * edge[..., None]; rough = .50 - .24 * up; c = c * (1 - deep) + deep * np.array((.115, .030, .270), np.float32); rough = rough * (1 - deep[..., 0]) + .42 * deep[..., 0]
    elif kind == "bismuth":
        # the skin grows thicker where metal stands higher: blue in the depth, violet on the slopes, rose and pale gold on what is worn
        slow = G(np.random.default_rng(4).normal(size=(n // 8, n // 8)).astype(np.float32), n / 60); slow = cv2.resize(slow / slow.std(), (n, n), interpolation=cv2.INTER_CUBIC)
        film = 143 - 50 * np.clip(up, 0, 1) - 60 * np.clip(h, -.02, .09) + 4 * slow; film = np.clip(film, 84, 156)
        c = mix((.13, .13, .135), (.95, .94, .93), np.clip(up * .85 + .12, 0, 1)); rough = .44 - .20 * up; film = film * (1 - deep[..., 0]) + 110 * deep[..., 0]; c = c * (1 - deep) + .62 * deep
    elif kind == "antimatter":
        c = mix((.0018, .0019, .0022), (.012, .013, .016), up); rough = .46 - .16 * up; c = c * (1 - deep) + deep * np.array((.030, .006, .075), np.float32)
        line = q["crease"] * q["fig"] * .62 + np.where(q["fig"] > 0, (mark == 2) * np.clip(.35 + q["ridge"], 0, 1), 0) * .75; signs = (1 - q["fig"]) * raised
        r = np.hypot(*((np.mgrid[0:n, 0:n].astype(np.float32) - n / 2) / K)); signs = signs * np.where(r > .952, .0, 1) ; signs = np.maximum(signs * .95, (1 - q["fig"]) * (r < .952) * q["crease"] * .25); rim = np.exp(-((r - .9775) / .0016) ** 2) * .8
        give = np.clip(np.maximum(np.maximum(line, signs), rim), 0, 1) * ~q["void"]
    else: raise SystemExit("no such metal: " + kind)
    S[..., :3] = sq(c); S[..., 3] = np.clip(rough, .05, 1) * 255; S[..., 4] = np.clip(film / 5, 0, 255); S[..., 5] = give * 255; return S
#         direction (y is down)  wide  high  soft   light
LIGHT = [(-.60, -.62, .50, .46, .34, .30, 8.6, 8.9, 9.6), (.93, .10, .30, .12, .90, .16, 3.4, 4.3, 6.4), (.10, .90, .30, .8, .08, .14, .9, 1.1, 1.5), (-.16, -.32, .93, .36, .16, .32, .95, 1.0, 1.12)]
BOXES = {k: LIGHT for k in ("osmium", "bismuth", "antimatter")}          # the same light for all three
GLOW = {"osmium": (0, 0, 0), "bismuth": (0, 0, 0), "antimatter": (.62, .80, 1.25)}
def shot(h, mark, S, kind, cam, size, spp, seed=1):
    n = len(h); b = f32(BOXES[kind]); b[:, :3] /= np.linalg.norm(b[:, :3], axis=1, keepdims=True); w, H = size if isinstance(size, tuple) else (size, size); rgb = np.empty((H, w, 3), np.float32)
    lib.metal(ptr(h), ptr(f32(mark)), S.ctypes.data_as(B8), n, ptr(f32(camera(n, cam))), ptr(b), len(b), ptr(f32(GLOW[kind])), C.c_float(.10), ptr(rgb), w, H, spp, C.c_uint32(seed)); return rgb
def bloom(x, k=.07, s=1.0):
    u = x.shape[1] / 1000 * s; return x * (1 - k) + k * (G(x, 3 * u) * .5 + G(x, 11 * u) * .3 + G(x, 38 * u) * .2) * 1.4
def load(pad=80):
    z = np.load(WORK / "coin.npz")
    if os.environ.get("TURN"):                          # the rings on their way: 3, -2, 1 as three wheels that share one motion
        import coin; t = float(os.environ["TURN"]) * .42; H, m, r, _ = coin.build(int(os.environ.get("FIGURE", os.environ.get("COIN_N", 2560))), (t, -t * 2 / 3, t / 3)); z = dict(h=H, mark=m.astype(np.uint8), raised=(r * 255).astype(np.uint8))
    N = len(z["h"]); q = lambda a, c: np.pad(a, pad, constant_values=c); h = G(q(z["h"], -.085), .75) * (N / 2); mark = q(z["mark"], 9).astype(np.float32); r = q(z["raised"], 0).astype(np.float32) / 255
    y, x = np.mgrid[0:len(h), 0:len(h)].astype(np.float32) - len(h) / 2; mark[np.hypot(x, y) > N / 2 * 1.0005] = 10; return h, mark, r, N, pad
if __name__ == "__main__":
    h, mark, r, N, pad = load(); n = len(h); spp, size = int(sys.argv[1]), int(sys.argv[2]); S = {}
    for a in sys.argv[3:]:
        kind, name, c = a.split(":"); c = [float(t) for t in c.split(",")]; at = lambda t: (t * N + pad) / n; cam = ("front", at(c[0]), at(c[1]), c[2] * N / n) if len(c) == 3 else ("angle", *c[:3], *([at(c[3]), at(c[4])] if len(c) > 3 else [.5, .5]))
        if kind not in S: S = {kind: skin(kind, h / (N / 2), mark, r, N / 2)}
        im = develop(bloom(shot(h, mark, S[kind], kind, cam, size, spp), .12 if kind == "antimatter" else .05), 1.0)
        if spp < 100: im = cv2.fastNlMeansDenoisingColored(im, None, 5, 5, 3, 9)
        cv2.imwrite(str(WORK / f"{name}.png"), im); print(name, flush=True)
