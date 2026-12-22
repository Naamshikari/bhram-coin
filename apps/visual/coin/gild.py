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
BOXES = [(-.16, -.62, .77, .80, .42, .34, 1.62, 1.50, 1.32), (.90, -.10, .42, .22, .95, .22, .78, .72, .66), (-.93, .05, .36, .16, .95, .22, .70, .68, .66), (.05, .86, .50, .9, .16, .24, .50, .43, .34), (.0, -.10, 1.0, .34, .22, .30, .42, .39, .34)]
KEY = (-.30, -.80, .62, .55, .105, .098, .090)          # where shadows come from, how soft, and the light of the room
def skin(h, mark, raised, K):
    q = metals.maps(h, np.where(mark == 11, 8, mark), raised, K); n = len(h); u = K / 1280; g = np.random.default_rng(3); noise = lambda s: (lambda a: a / a.std())(G(g.normal(size=(n, n)).astype(np.float32), s * u))
    m = mark; fig = (m >= 1) & (m <= 7); cloth = np.isin(m, (1, 6, 7)).astype(np.float32); bright = np.isin(m, (3, 4)).astype(np.float32); ground = G((m == 11).astype(np.float32), .7 * u); patch = noise(26) * .06 + noise(7) * .05
    trim = np.where(fig, np.isin(m, (2, 5)), q["trim"]).astype(np.float32); flat = (1 - q["fig"]) * (1 - np.clip(raised * 1.4, 0, 1))
    worn = np.clip(.30 + .46 * q["ridge"] * (1 + .2 * cloth) + .62 * trim + .62 * bright + patch - .34 * cloth - .34 * flat - .75 * q["crease"] - .62 * q["hollow"], 0, 1)
    gold = mix(lin("#5b4630"), lin("#c39b66"), np.clip(worn * 1.9, 0, 1)); gold = gold * (1 - np.clip(worn * 2 - 1, 0, 1)[..., None]) + np.clip(worn * 2 - 1, 0, 1)[..., None] * lin("#f0d29c") * 1.04
    dirt = np.clip(1.02 - worn * 2.3, 0, .93); soil = mix(lin("#2b211b"), lin("#5a4736"), np.clip(worn * 2 + .3, 0, 1)) * (1 + .25 * noise(3)[..., None] * .4)
    red = mix(lin("#74141a"), lin("#a3232a"), np.clip(.5 + noise(18) * .3, 0, 1)); e = np.clip(ground, 0, 1)[..., None]; gold = gold * (1 - e) + e * .045; soil = soil * (1 - e) + e * red; dirt = dirt * (1 - e[..., 0]) + e[..., 0] * .82
    rough = np.clip(.60 - .20 * worn + .10 * cloth - .06 * bright + noise(1.4) * .02, .2, .9); rough = rough * (1 - e[..., 0]) + .30 * e[..., 0]
    S = np.zeros((n, n, 8), np.uint8); r8 = lambda c: np.clip(np.sqrt(np.clip(c, 0, 1)) * 255, 0, 255); S[..., :3] = r8(gold); S[..., 3] = rough * 255; S[..., 4:7] = r8(soil); S[..., 7] = dirt * 255; return S
def scratch(h, mark, K):
    """Grain and the finest scratches of use, far below what a hand would feel."""
    n = len(h); u = K / 1280; g = np.random.default_rng(17); a = G(g.normal(size=(n, n)).astype(np.float32), .8 * u); a /= a.std(); out = a * .055 * u; s = np.zeros((n, n), np.float32)
    for _ in range(2600): x, y = g.uniform(0, n, 2); t = g.uniform(0, np.pi); l = g.uniform(15, 130) * u; cv2.line(s, (int(x), int(y)), (int(x + l * np.cos(t)), int(y + l * np.sin(t))), float(g.uniform(.3, 1)), 1, cv2.LINE_AA)
    return h + (out - G(s, .5 * u) * .16 * u) * (mark > 0)
def paint(h, mark, raised, K):
    n = len(h); S = skin(h / K, mark, raised, K); b = f32(BOXES); b[:, :3] /= np.linalg.norm(b[:, :3], axis=1, keepdims=True); rgb = np.empty((n, n, 3), np.float32); x = f32(scratch(h, mark, K))
    lib.satin(ptr(x), ptr(f32(mark)), S.ctypes.data_as(B8), n, ptr(b), len(b), ptr(f32(KEY)), ptr(rgb)); rgb[mark == 0] = lin("#02030a") * .6; return rgb
def finish(rgb, gain=1.0): x = np.maximum(rgb * gain, 0); x = np.where(x < .55, x, .55 + .45 * np.tanh((x - .55) / .45)); return np.clip(x, 0, 1) ** (1 / 2.2) * 255
if __name__ == "__main__":
    h, mark, r, N, pad = metals.load(24); size = int(sys.argv[1]); rgb = paint(h, mark, r, N / 2); n = len(h); alpha = (mark < 9.5).astype(np.float32); f = size / N * n; s = int(round(f)); rgb = cv2.resize(rgb, (s, s), interpolation=cv2.INTER_AREA); alpha = cv2.resize(alpha, (s, s), interpolation=cv2.INTER_AREA)
    c = (s - size) // 2; m = max(0, c - int(.004 * size)); rgb, alpha = rgb[m:s - m, m:s - m], alpha[m:s - m, m:s - m]; out = finish(metals.bloom(rgb, .03)); a = np.clip(alpha, 0, 1)[..., None]
    np.save(WORK / "gold.npy", np.concatenate([out, a * 255], 2).astype(np.uint8)); cv2.imwrite(str(WORK / "gold-black.png"), out[..., ::-1]); cv2.imwrite(str(WORK / "gold.png"), np.concatenate([out[..., ::-1] / np.maximum(a, .05) * (a > 0), a * 255], 2).clip(0, 255).astype(np.uint8)); print("painted", out.shape)
