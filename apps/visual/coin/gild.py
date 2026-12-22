"""Paints the coin as the owner's emblem is painted: aged gold-bronze, pale and warm where hands have worn it, brown-black in
every hollow, red enamel under the signs of the Egyptian band, a black empty hood.
  gild.py <picture size> [transparent]      reads coin.npz, writes gold.png and gold-black.png

Colours measured in the emblem (1600 px): worn edge #f3debb to #fbe9c9, body #b79a79, shade #6b5845, hollow #080504 to #1d191a,
enamel about #6a1a1e in the light and #2a0a0c in the shade, hood #02040c."""
import ctypes as C
import sys
from relief import *
import metals
B8 = C.POINTER(C.c_uint8); G = metals.G; mix = metals.mix; lin = lambda c: (np.array([int(c[i:i + 2], 16) for i in (1, 3, 5)], np.float32) / 255) ** 2.2
#        direction (y is down)   wide  high  soft   light: a broad warm window high in front, a strip on either side, a floor
BOXES = [(-.22, -.58, .78, .62, .30, .20, 3.3, 3.12, 2.84), (.92, .10, .40, .09, .95, .12, 1.25, 1.42, 1.72), (-.93, .02, .36, .16, .95, .20, 1.0, .98, .96), (.05, .86, .50, .9, .16, .24, .40, .35, .30), (.0, -.10, 1.0, .34, .22, .30, .40, .38, .35)]
KEY = (-.34, -.78, .60, .50, .150, .142, .132)          # where shadows come from, how soft, and the light of the room
def skin(h, mark, raised, K):
    q = metals.maps(h, np.where(mark == 11, 8, mark), raised, K); n = len(h); u = K / 1280; g = np.random.default_rng(3); noise = lambda s: (lambda a: a / a.std())(G(g.standard_normal((n, n), np.float32), s * u))
    m = mark; fig = (m >= 1) & (m <= 7); cloth = np.isin(m, (1, 6, 7)).astype(np.float32); bright = np.isin(m, (3, 4)).astype(np.float32); ground = G((m == 11).astype(np.float32), .6 * u); patch = noise(26) * .05 + noise(7) * .04
    trim = np.where(fig, m == 2, q["trim"]).astype(np.float32); flat = (1 - q["fig"]) * (1 - np.clip(raised * 1.4, 0, 1)); hh = np.where(m == 0, .02, h)
    # hands and years take the patina off what stands out and what faces up: on the cloth that gives every fold a pale crest and a dark valley
    lift = lambda s, k: np.clip((hh - G(hh, s * u)) * 1000 / k, -1, 1); b = G(hh, 5 * u); face = np.clip(-(np.gradient(b, axis=0) * .8 + np.gradient(b, axis=1) * .45) * K * 1.5, -1, 1) * -1
    crest = np.clip(.34 * lift(7, 3.5) + .42 * lift(24, 9) + .34 * face, -1, 1)
    worn = .40 + patch + cloth * (.62 * crest - .04) + (1 - cloth) * (.42 * q["ridge"] - .50 * q["crease"]) + .55 * trim + .50 * bright - .22 * flat - .30 * q["crease"] * cloth - .40 * q["hollow"]
    r = np.hypot(*(np.mgrid[0:n, 0:n].astype(np.float32) - n / 2)) / K; edge = (r > .957) * (1 - q["fig"]); worn += edge * (.10 - .55 * q["crease"]); worn = np.clip(worn, 0, 1)
    stops = [(0, "#1f1a17"), (.28, "#57473c"), (.55, "#9f866a"), (.80, "#dac19f"), (1, "#faecd5")]; x = [s[0] for s in stops]; c = np.stack([lin(s[1]) for s in stops]); tone = lambda t: np.stack([np.interp(t, x, c[:, i]).astype(np.float32) for i in range(3)], -1)
    gold = tone(worn); soil = tone(np.clip(worn * .72 + .04, 0, 1)) * (1 + .10 * np.clip(noise(3), -2, 2))[..., None]; dirt = np.clip(.98 - worn * 1.25, .06, .90)
    e = np.clip(ground, 0, 1)[..., None]; red = mix(lin("#64101a"), lin("#96202a"), np.clip(.5 + noise(16) * .3, 0, 1)); gold = gold * (1 - e) + e * .05; soil = soil * (1 - e) + e * red; dirt = dirt * (1 - e[..., 0]) + e[..., 0] * .86
    rough = np.clip(.50 - .20 * worn + .10 * cloth - .06 * bright + noise(1.4) * .02, .2, .9); rough = rough * (1 - e[..., 0]) + .20 * e[..., 0]
    S = np.zeros((n, n, 8), np.uint8); r8 = lambda c: np.clip(np.sqrt(np.clip(c, 0, 1)) * 255, 0, 255); S[..., :3] = r8(gold); S[..., 3] = rough * 255; S[..., 4:7] = r8(soil); S[..., 7] = dirt * 255; return S
def scratch(h, mark, raised, K):
    """Grain and the finest scratches of use, far below what a hand would feel."""
    n = len(h); u = K / 1280; g = np.random.default_rng(17); a = G(g.standard_normal((n, n), np.float32), .8 * u); a /= a.std(); out = a * .055 * u * (1 - .82 * np.maximum(np.clip(raised, 0, 1), np.isin(mark, (2, 3, 4)) * .8))                        # what stands out has been polished
    y, x = np.mgrid[0:n, 0:n].astype(np.float32) - n / 2; r = np.hypot(x, y); L = 4096; b = cv2.GaussianBlur(np.tile(g.normal(size=(L, 512)).astype(np.float32), (3, 1)), (0, 0), .55, sigmaY=34)[L:2 * L]; b /= b.std()      # the rim is brushed along its run
    b = cv2.remap(b, ((r - .957 * K) / (.05 * K) * 500).astype(np.float32), ((np.arctan2(y, x) / (2 * np.pi) + .5) * (L - 1)).astype(np.float32), cv2.INTER_LINEAR); out = np.where((r > .957 * K) & (mark == 8), b * .030 * u + out * .15, out); s = np.zeros((n, n), np.float32)
    for _ in range(2600): x, y = g.uniform(0, n, 2); t = g.uniform(0, np.pi); l = g.uniform(15, 130) * u; cv2.line(s, (int(x), int(y)), (int(x + l * np.cos(t)), int(y + l * np.sin(t))), float(g.uniform(.3, 1)), 1, cv2.LINE_AA)
    return h + (out - G(s, .5 * u) * .16 * u) * (mark > 0)
def enamel(rgb, mark, K):
    n = len(rgb)
    # the enamel is glass poured into a channel: it stands a little domed, and the window runs along it as one soft line
    y, x = np.mgrid[0:n, 0:n].astype(np.float32) - n / 2; r = np.hypot(x, y) / K; c = np.cos(np.arctan2(y, x) - np.arctan2(-.58, -.22)); t = (r - .85) / .037
    glass = G((mark == 11).astype(np.float32), .7 * K / 1280) * (np.abs(t) < 1); room = np.clip(rgb[..., 0] / (cv2.blur(rgb[..., 0] * glass, (int(K * .05),) * 2) / (cv2.blur(glass, (int(K * .05),) * 2) + 1e-4) + 1e-4), 0, 1)
    line = np.exp(-((t - .62 * c) / .15) ** 2) * (.35 + .65 * np.abs(c)); rgb += (glass * line * room * .055)[..., None] * f32([1, .95, .90])
def paint(h, mark, raised, K, S=None):
    n = len(h); S = skin(h / K, mark, raised, K) if S is None else S; b = f32(BOXES); b[:, :3] /= np.linalg.norm(b[:, :3], axis=1, keepdims=True); rgb = np.empty((n, n, 3), np.float32); x = f32(scratch(h, mark, raised, K))
    lib.satin(ptr(x), ptr(f32(mark)), S.ctypes.data_as(B8), n, ptr(b), len(b), ptr(f32(KEY)), ptr(rgb)); rgb[mark == 0] = lin("#02030a") * .6
    enamel(rgb, mark, K); return rgb
def grade(c):
    """Brings the body of the gold to the emblem's own (#e8cda0 and #c4a46e); the lightest edges stay cream like #f5eedc, red and black stay as they are."""
    l = c.mean(2); w = np.clip((l - 30) / 70, 0, 1) * np.clip((252 - l) / 50, 0, 1) * np.clip(1 - (c[..., 0] - c[..., 1] - 28) / 16, 0, 1); return c * (1 - w[..., None] * np.array([0, .018, .095], np.float32))
def finish(rgb, gain=1.30): x = np.maximum(rgb * gain, 0); y = x.max(2, keepdims=True) + 1e-6; x = x * (y / .20) ** .16; x = np.where(x < .55, x, .55 + .45 * np.tanh((x - .55) / .45)); return grade(np.clip(x, 0, 1) ** (1 / 2.2) * 255)
if __name__ == "__main__":
    h, mark, r, N, pad = metals.load(24); size = int(sys.argv[1]); rgb = paint(h, mark, r, N / 2); n = len(h); alpha = ((mark < 9.5) | (mark > 10.5)).astype(np.float32); f = size / N * n; s = int(round(f)); rgb = cv2.resize(rgb, (s, s), interpolation=cv2.INTER_AREA); alpha = cv2.resize(alpha, (s, s), interpolation=cv2.INTER_AREA)
    c = (s - size) // 2; m = max(0, c - int(.004 * size)); rgb, alpha = rgb[m:s - m, m:s - m], alpha[m:s - m, m:s - m]; out = finish(rgb); a = np.clip(alpha, 0, 1)[..., None]
    np.save(WORK / "gold.npy", np.concatenate([out, a * 255], 2).astype(np.uint8)); cv2.imwrite(str(WORK / "gold-black.png"), out[..., ::-1]); cv2.imwrite(str(WORK / "gold.png"), np.concatenate([out[..., ::-1] / np.maximum(a, .05) * (a > 0), a * 255], 2).clip(0, 255).astype(np.uint8)); print("painted", out.shape)
