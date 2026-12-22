"""The hooded figure, modelled part by part as real surfaces.

Cloth is laid along guide lines: every fold is a ridge between two creases, and
each guide is written down below, so every line is intended. Coordinates are
read from the emblem used as a plan (1600 px square, x right, y down) and h is
the height towards the reader in coin radii, before the relief is pressed flat.

  figure.py clay   renders grey clay from the front and at an angle
  figure.py bake   writes height and material of the figure for the coin"""
import sys
import numpy as np
from common import *
from mathutils import Matrix
import hands

clean()
AX = 797.0
def at(px, py, h): return np.array([(px - AX) / 800, -h, (800 - py) / 800])
parts = []
def keep(o, kind, sub=0, thick=0, bevel=0):
    if thick: s = o.modifiers.new("t", "SOLIDIFY"); s.thickness = thick; s.offset = 0
    if bevel: b = o.modifiers.new("b", "BEVEL"); b.width = bevel; b.segments = 3; b.limit_method = "ANGLE"; b.angle_limit = .6
    if sub: s = o.modifiers.new("s", "SUBSURF"); s.levels = s.render_levels = sub
    o["kind"] = kind; parts.append(o); return o

def flip(pts): return [(2 * AX - p[0], *p[1:]) for p in pts]
def sheet(name, guides, kinds, along=150, across=9, mirror=False, hem=0.0):
    """Cloth over guides. 'r' is the top of a fold, 'v' a crease, 'e' an edge."""
    g = [spline([at(*p) for p in (flip(q) if mirror else q)], along) for q in guides]
    rows = []
    for a in range(len(g) - 1):
        ka, kb = kinds[a], kinds[a + 1]
        for i in range(across + (a == len(g) - 2)):
            s = i / across
            if ka != "r" and kb == "r": f = np.sin(s * np.pi / 2) ** .85
            elif ka == "r" and kb != "r": f = 1 - np.cos(s * np.pi / 2) ** .85 if s < 1 else 1.0
            elif ka == "r" and kb == "r": f = s * s * (3 - 2 * s)
            else: f = s
            p = g[a] + (g[a + 1] - g[a]) * s; p[:, 1] = g[a][:, 1] + (g[a + 1][:, 1] - g[a][:, 1]) * f; rows.append(p)
    v = np.concatenate(rows); n = len(rows); w = along
    f = [(i * w + k, i * w + k + 1, (i + 1) * w + k + 1, (i + 1) * w + k) for i in range(n - 1) for k in range(w - 1)]
    if mirror: f = [q[::-1] for q in f]
    return mesh(name, v, f)

def folds(keys, n, deep, seed, env=lambda t: np.ones_like(t), uneven=.35, pts=26, first="v", last="v"):
    """Turns a few flow lines into n folds between them: guides and kinds for sheet()."""
    rng = np.random.default_rng(seed); K = np.array([spline(np.array(k, float), pts) for k in keys])       # keys, t, 3
    w = 1 + rng.uniform(-uneven, uneven, n); c = np.concatenate([[0], np.cumsum(w)]) / w.sum(); S = np.linspace(0, 1, len(keys)); t = np.linspace(0, 1, pts)
    def line(s, dh):
        k = spline(K.reshape(len(keys), -1), 81)[int(round(s * 80))].reshape(pts, 3) if False else np.stack([[np.interp(s, S, K[:, j, m]) for m in range(3)] for j in range(pts)])
        k = k.copy(); k[:, 2] += dh; return k
    guides, kinds = [], []
    for i in range(n + 1):
        edge = i in (0, n); ph = rng.uniform(0, 6.28); size = rng.uniform(.75, 1.15)
        guides.append(line(c[i], -(0 if edge else 1) * deep * size * env(t) * (.86 + .14 * np.sin(2.2 * t * np.pi + ph)))); kinds.append((first if i == 0 else last) if edge else "v")
        if i < n: m = c[i] + (c[i + 1] - c[i]) * rng.uniform(.38, .56); guides.append(line(m, deep * .42 * rng.uniform(.8, 1.2) * env(t))); kinds.append("r")
    return guides, kinds
ramp = lambda a, b, lo=0., hi=1.: (lambda t: lo + (hi - lo) * np.clip((t - a) / (b - a), 0, 1) ** 1.3)

def trim_end(o, along, r=.0062):
    """A border along the lower edge of a cloth: it rides over every fold."""
    v = np.array([q.co[:] for q in o.data.vertices]).reshape(-1, along, 3)[:, -1]
    keep(tube("border", v - [0, .003, 0], [r, r], n=len(v), sides=12, smooth_path=False), "trim")
    w = np.array([q.co[:] for q in o.data.vertices]).reshape(-1, along, 3)[:, -8]; keep(tube("border line", w - [0, .003, 0], [.0028, .0028], n=len(w), sides=8, smooth_path=False), "trim")

def cloth_side(mirror):
    s = 100 if mirror else 0; m = mirror
    # under-robe is one piece, see below; here coat, sleeve, stole, hood for one side
    coat = [[(868, 545, .195), (870, 700, .212), (878, 900, .200), (886, 1080, .190), (896, 1290, .172)],
            [(905, 545, .190), (912, 700, .202), (926, 900, .190), (940, 1080, .176), (958, 1262, .158)],
            [(945, 560, .150), (958, 720, .156), (980, 900, .146), (1002, 1060, .132), (1024, 1232, .110)],
            [(985, 600, .060), (1000, 750, .070), (1026, 900, .060), (1052, 1040, .050), (1076, 1196, .035)]]
    g, k = folds(coat, 5, .034, 12 + s, ramp(.05, .8, .10, 1), uneven=.55, first="e", last="e"); o = keep(sheet("coat", g, k, mirror=m), "cloth", 0, .010); trim_end(o, 150)
    # the sleeve hangs from the forearm: every fold falls from the arm and gathers at the low tip
    bell = [[(1000, 716, .175), (1012, 800, .170), (1022, 900, .140), (1034, 1000, .110), (1052, 1082, .085)],
            [(1050, 700, .225), (1064, 800, .225), (1062, 910, .185), (1058, 1020, .140), (1062, 1106, .100)],
            [(1106, 708, .250), (1118, 810, .245), (1106, 920, .200), (1084, 1035, .150), (1072, 1126, .108)],
            [(1160, 742, .245), (1172, 812, .236), (1156, 930, .190), (1118, 1050, .140), (1082, 1142, .098)]]
    g, k = folds(bell, 6, .040, 23 + s, lambda t: np.interp(t, [0, .10, .30, .70, 1], [.25, .8, 1, .85, .6]), uneven=.5, first="e", last="e", pts=30); keep(sheet("bell", g, k, 170, 10, m), "cloth", 0, .010)
    # over it the upper sleeve: shoulder, a few slow folds that run to the wrist, and a rolled lower edge
    upper = [[(1016, 494, .120), (1072, 566, .150), (1122, 650, .200), (1160, 716, .236), (1176, 752, .238)],
             [(985, 476, .168), (1046, 566, .214), (1100, 650, .252), (1142, 716, .272), (1166, 756, .258)],
             [(950, 470, .182), (1012, 575, .240), (1066, 662, .272), (1116, 728, .280), (1156, 768, .262)],
             [(918, 482, .176), (966, 596, .226), (1016, 690, .262), (1076, 748, .272), (1140, 784, .254)],
             [(896, 520, .150), (926, 640, .182), (972, 726, .220), (1040, 778, .240), (1118, 800, .236)]]
    g, k = folds(upper, 5, .026, 45 + s, lambda t: np.interp(t, [0, .25, .55, .85, 1], [.05, .35, 1, 1, .5]), uneven=.55, first="e", last="r", pts=30); keep(sheet("upper", g, k, 170, 12, m), "cloth", 0, .012)
    hem = spline([at(*p) for p in (flip(bell[-1]) if m else bell[-1])], 80); i = 1 if m else -1
    keep(tube("hem", hem - [0, .004, 0], [.0070, .0090, .0085, .0075], n=70, sides=14), "trim"); keep(tube("hem2", hem + np.array([i * .021, -.006, .002]), [.003, .0040, .0040, .003], n=70, sides=10), "trim")
    mouth = [[(1082, 1142, .070), (1118, 1050, .100), (1156, 930, .145), (1172, 812, .180), (1168, 752, .180)], [(1084, 1138, .045), (1126, 1046, .062), (1166, 930, .085), (1183, 818, .112), (1178, 758, .138)]]
    keep(sheet("mouth", mouth, "ee", 40, 4, m), "dark")
    lip = spline([at(*p) for p in (flip(mouth[1]) if m else mouth[1])], 60); keep(tube("lip", lip, [.0045, .0060, .0060, .0050], n=60, sides=12), "trim")
    edge = spline([at(*p) for p in (flip(coat[0]) if m else coat[0])], 60); keep(tube("coat edge", edge - [0, .004, 0], [.006, .0075, .0075, .006], n=60, sides=12), "trim")
    # stole: a flat band with raised borders and a pointed end
    L = [(836, 560), (836, 760), (836, 1000), (836, 1235), (836, 1330)]; R = [(886, 560), (887, 760), (889, 1000), (891, 1235), (891, 1300)]; h = [.232, .240, .235, .222, .215]
    l = [(*p, q) for p, q in zip(L, h)]; r = [(*p, q - .006) for p, q in zip(R, h)]; tip = (849, 1412, .205)
    band = [(l[i], r[i]) for i in range(5)]; v, f = [], []
    for a, b in band: v += [at(*x) for x in ((flip([a])[0], flip([b])[0]) if m else (a, b))]
    v.append(at(*(flip([tip])[0] if m else tip))); f = [(2 * i, 2 * i + 1, 2 * i + 3, 2 * i + 2) for i in range(4)] + [(8, 9, 10)]
    if not m: f = f
    o = mesh("stole", v, f, False); keep(o, "cloth", 0, .012)
    rim = l + [tip] + r[::-1]; rim = [at(*p) for p in (flip(rim) if m else rim)]
    path = np.concatenate([np.linspace(rim[i], rim[i + 1], 14, endpoint=False) for i in range(len(rim) - 1)] + [[rim[-1]]])
    keep(tube("stole border", path - [0, .006, 0], [.0052, .0052], sides=12, smooth_path=False), "trim")
    inner = [(p[0] + (13 if i < 5 else -13 if i > 5 else 0), p[1] - (26 if i == 5 else 0), p[2]) for i, p in enumerate(l + [tip] + r[::-1])]; inner = [at(*p) for p in (flip(inner) if m else inner)]
    path = np.concatenate([np.linspace(inner[i], inner[i + 1], 14, endpoint=False) for i in range(len(inner) - 1)] + [[inner[-1]]]); keep(tube("stole line", path - [0, .005, 0], [.0024, .0024], sides=8, smooth_path=False), "trim")
    # hood
    H = [([(797, 252, .285), (828, 272, .287), (852, 303, .290), (860, 340, .287), (886, 390, .277), (914, 436, .262), (926, 466, .252), (912, 495, .246), (886, 520, .243), (868, 550, .238), (864, 600, .222)], "e"),
         ([(797, 236, .312), (833, 258, .313), (861, 294, .314), (871, 336, .310), (896, 384, .300), (924, 430, .284), (936, 464, .272), (922, 500, .266), (896, 527, .262), (879, 556, .254), (873, 602, .235)], "r"),
         ([(797, 222, .292), (838, 246, .292), (869, 287, .292), (881, 332, .288), (905, 379, .278), (931, 424, .264), (943, 462, .254), (930, 504, .250), (904, 533, .248), (888, 560, .243), (882, 602, .226)], "v"),
         ([(797, 186, .300), (838, 218, .296), (873, 268, .292), (892, 322, .286), (915, 373, .272), (938, 420, .254), (950, 462, .240), (940, 510, .238), (914, 543, .240), (898, 570, .236), (892, 606, .220)], "r"),
         ([(797, 150, .270), (828, 186, .246), (864, 246, .238), (891, 310, .232), (916, 367, .222), (939, 416, .208), (952, 460, .198), (946, 508, .204), (922, 545, .214), (906, 574, .214), (900, 608, .204)], "v"),
         ([(797, 118, .230), (822, 158, .222), (856, 218, .216), (886, 284, .206), (914, 352, .194), (938, 410, .180), (953, 456, .172), (950, 508, .184), (930, 548, .198), (914, 578, .202), (908, 612, .196)], "r"),
         ([(797, 84, .150), (814, 118, .110), (842, 176, .100), (873, 246, .095), (906, 320, .090), (934, 394, .090), (956, 450, .100), (958, 506, .130), (940, 550, .165), (924, 582, .178), (916, 614, .180)], "e")]
    keep(sheet("hood", [x[0] for x in H], [x[1] for x in H], 170, 10, m), "cloth", 0, .008)
    e = spline([at(*p) for p in (flip(H[0][0]) if m else H[0][0])], 120); keep(tube("hood hem", e - [0, .002, 0], [.0085, .0085, .0085, .0075], n=120, sides=16), "trim")
for m in (False, True): cloth_side(m)

# --- under-robe: one piece, fine pleats, wider to the foot ----------------------
U = [[(700 + 0, 540, .13), (705, 800, .14), (690, 1100, .135), (668, 1475, .10)], [(745, 540, .165), (745, 800, .185), (735, 1100, .185), (722, 1475, .16)], [(797, 540, .175), (797, 800, .200), (797, 1100, .205), (797, 1475, .185)],
     [(849, 540, .165), (849, 800, .185), (859, 1100, .185), (872, 1475, .16)], [(894, 540, .13), (889, 800, .14), (904, 1100, .135), (926, 1475, .10)]]
g, k = folds(U, 12, .020, 5, ramp(0, .8, .45, 1), uneven=.18, first="e", last="e"); keep(sheet("under-robe", g, k, 170, 8), "cloth")
# chest and collar inside the hood; above it nothing at all
V = [[(700, 440, .02), (712, 500, .10), (735, 560, .16)], [(750, 430, .03), (755, 500, .13), (765, 580, .185)], [(797, 425, .03), (797, 505, .14), (797, 600, .195)], [(844, 430, .03), (839, 500, .13), (829, 580, .185)], [(894, 440, .02), (882, 500, .10), (859, 560, .16)]]
keep(sheet("chest", V, "eeeee", 60, 14), "cloth")
for i, dy in enumerate((0, 26, 52)):
    c = [(748 + i * 7, 468 + dy, .13), (770 + i * 4, 505 + dy, .158 + .01 * i), (797, 530 + dy, .172 + .008 * i), (824 - i * 4, 505 + dy, .158 + .01 * i), (846 - i * 7, 468 + dy, .13)]
    keep(tube("collar", [at(*p) for p in c], [.003, .0052, .0062, .0052, .003], n=50, sides=12), "cloth")
back = [[(735, 262, .10), (690, 380, .07), (655, 465, .06), (700, 540, .06)], [(797, 250, .08), (797, 370, .03), (797, 450, .03), (797, 545, .03)], [(859, 262, .10), (904, 380, .07), (939, 465, .06), (894, 540, .06)]]
keep(sheet("empty", back, "eee", 40, 10), "void")

# --- the line of diamonds, pendant and chain --------------------------------------
def gem(px, py, w, h, z, d=.016):
    c = at(px, py, z); w /= 800; h /= 800; v = [c + [0, 0, h], c + [w, 0, 0], c + [0, 0, -h], c + [-w, 0, 0], c + [0, -d, 0]]
    o = mesh("gem", v, [(0, 4, 1), (1, 4, 2), (2, 4, 3), (3, 4, 0), (0, 1, 2, 3)], False); keep(o, "trim"); return o
def frame(pts, r, z, kind="trim", closed=True):
    q = [at(x, y, z) for x, y in pts]; n = len(q); v, f = [], []
    P2 = [np.array([p[0], p[2]]) for p in q]
    for i in range(n):
        a, b, c = P2[i - 1], P2[i], P2[(i + 1) % n]; d1 = (b - a) / np.linalg.norm(b - a); d2 = (c - b) / np.linalg.norm(c - b); n1 = np.array([d1[1], -d1[0]]); n2 = np.array([d2[1], -d2[0]]); m = n1 + n2; m = m / (m @ n1)
        for off, dep in ((r, 0), (r * .55, .75), (0, 1), (-r * .55, .75), (-r, 0)): e = b + m * off; v.append([e[0], q[i][1] - dep * r, e[1]])
    for i in range(n):
        for k in range(4): a, b = i * 5 + k, ((i + 1) % n) * 5 + k; f.append((a, b, b + 1, a + 1))
    return keep(mesh("frame", v, f, False), kind)
big = [(797, 742), (870, 872), (797, 1002), (724, 872)]
frame(big, .0095, .238); frame([(797, 775), (852, 872), (797, 969), (742, 872)], .003, .236)
v = [at(x, y, .222) for x, y in big]; keep(mesh("shield", v, [(0, 1, 2, 3)], False), "dark")
def text(body, px, py, size, h, kind="trim", thick=.009, stretch=1.0, track=1.0):
    c = bpy.data.curves.new(body, "FONT"); c.body = body; c.font = bpy.data.fonts.load(f"{WORK}/Mona-Sans-BoldWide.ttf"); c.size = size; c.align_x = "CENTER"; c.align_y = "CENTER"; c.extrude = thick; c.bevel_depth = thick * .55; c.bevel_resolution = 2; c.resolution_u = 16; c.space_character = track
    o = bpy.data.objects.new(body, c); bpy.context.scene.collection.objects.link(o); o.rotation_euler = (np.pi / 2, 0, 0); o.location = at(px, py, h); o.scale = (stretch, 1, 1)
    bpy.context.view_layer.update(); me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get())); n = bpy.data.objects.new(body + " m", me); n.matrix_world = o.matrix_world; bpy.context.scene.collection.objects.link(n); bpy.data.objects.remove(o); return keep(n, kind)
text("B", 797, 875, .128, .226, thick=.007, stretch=.80)
for py, w, h in ((1030, 15, 22), (1098, 25, 38), (1172, 17, 25), (1262, 27, 58)): frame([(797, py - h), (797 + w, py), (797, py + h), (797 - w, py)], .0052, .232); gem(797, py, w * .45, h * .45, .232, .012)
gem(797, 1392, 14, 66, .225, .014)
# chain
def chain(points, link=.0105, r=.0021):
    p = spline([at(*q) for q in points], 400); d = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]); n = int(d[-1] / (link * 1.28))
    for i in range(n):
        s = (i + .5) / n * d[-1]; c = np.array([np.interp(s, d, p[:, k]) for k in range(3)]); e = np.array([np.interp(s + .002, d, p[:, k]) for k in range(3)]) - c; e /= np.linalg.norm(e)
        side = np.cross(e, [0, -1, 0]); side /= np.linalg.norm(side); up = np.cross(side, e); a = side if i % 2 else (side * .35 + up * .94)
        ringp = [c + e * link * .92 * np.cos(t) + a * link * .52 * np.sin(t) for t in np.linspace(0, 2 * np.pi, 15)]; keep(tube("link", ringp, [r, r], n=15, sides=7, caps=False, smooth_path=False), "trim")
chain([(738, 440, .145), (747, 500, .165), (766, 570, .198), (793, 640, .218)]); chain([(856, 440, .145), (847, 500, .165), (828, 570, .198), (801, 640, .218)])
def torus(px, py, h, R, r, kind="trim"):
    c = at(px, py, h); return keep(tube("ring", [c + [R * np.cos(t), 0, R * np.sin(t)] for t in np.linspace(0, 2 * np.pi, 65)], [r, r], n=65, sides=14, caps=False, smooth_path=False), kind)
torus(797, 648, .222, .009, .0032); torus(797, 690, .226, .043, .0062); keep(lathe("pendant", [(0, .041), (.004, .040), (.005, 0.0001)], at(797, 690, .214), (0, -1, 0)), "dark")
s = .024; sq = lambda x0, y0, x1, y1: tube("cut", [at(797 + x0 * 800, 690 - y0 * 800, .224), at(797 + x1 * 800, 690 - y1 * 800, .224)], [.0024, .0024], n=2, sides=8, smooth_path=False)
for q in ((-s, -s, s, -s), (s, -s, s, s), (s, s, -s, s), (-s, s, -s, -s), (0, -s, 0, s), (0, 0, s, 0), (s / 2, 0, s / 2, s), (s / 2, s / 2, s, s / 2)): keep(sq(*q), "trim")

# --- trident -----------------------------------------------------------------------
top, foot = np.array([1238, 610.]), np.array([1092, 1180.]); ax = (top - foot) / np.linalg.norm(top - foot); nx = np.array([-ax[1], ax[0]]) * -1
T3 = lambda u, v, h=.285: at(*(top + ax * v + nx * u), h - .00012 * max(0, -v))
keep(tube("shaft", [T3(0, 0), T3(0, -120), T3(0, -330), T3(0, -590)], [.0125, .0125, .0135, .0150], n=60, sides=24), "metal")
for v, r in ((-26, .020), (-44, .024), (-62, .019), (-84, .022), (-104, .018)): keep(lathe("knob", [(-.010, .012), (-.0075, r * .86), (-.003, r), (.003, r), (.0075, r * .86), (.010, .012)], T3(0, v), T3(0, 1) - T3(0, 0)), "metal")
for v in np.arange(-232, -330, -9): keep(lathe("wrap", [(-.0056, .0135), (-.003, .0172), (.003, .0172), (.0056, .0135)], T3(0, v), T3(.12, 1) - T3(0, 0)), "metal")
keep(tube("bow", [T3(-72, 150), T3(-76, 96), T3(-66, 44), T3(-36, 10), T3(0, 0), T3(36, 10), T3(66, 44), T3(76, 96), T3(72, 150)], [.0095, .0110, .0125, .0140, .0150, .0140, .0125, .0110, .0095], n=90, sides=22), "metal")
keep(tube("middle", [T3(0, -4), T3(0, 90), T3(0, 176)], [.0145, .0115, .0095], n=30, sides=22), "metal")
def barb(u, v, w=25, l=62):
    pts = [(u, v + l), (u + w, v - 9), (u + 9, v + 3), (u - 9, v + 3), (u - w, v - 9)]; c = [T3(a, b, .287) for a, b in pts]; mid = [T3(u, v + l * .30, .306), T3(u, v + l * .30, .270)]
    keep(mesh("barb", c + mid, [(i, (i + 1) % 5, 5) for i in range(5)] + [((i + 1) % 5, i, 6) for i in range(5)], False), "metal", bevel=.0012)
barb(-72, 148); barb(72, 148); barb(0, 176, 27, 70)

# --- hands ----------------------------------------------------------------------
K = 1 / 800 / .575
lh = Matrix.Translation(at(440, 776, .250)) @ Matrix.Rotation(.10, 4, "Y") @ Matrix.Scale(K, 4)
o = hands.open_hand("open hand", lh); q = o.modifiers.new("s", "SMOOTH"); q.iterations = 5; q.factor = .5; keep(o, "skin")
grip = T3(0, -170); tilt = np.arctan2(ax[0], -ax[1])
rh = Matrix.Translation(Vector(grip)) @ Matrix.Rotation(tilt, 4, "Y") @ Matrix.Scale(K, 4) @ Matrix.Translation((-1, -2, 0))
o = hands.fist("fist", rh, grip=11.5); q = o.modifiers.new("s", "SMOOTH"); q.iterations = 4; q.factor = .5; keep(o, "skin")
keep(tube("right wrist", [at(1120, 800, .21), at(1165, 796, .25), at(1192, 788, .272)], [.050, .036, .029], n=30, sides=28), "skin"); keep(tube("left wrist", [at(500, 812, .20), at(466, 792, .225), at(440, 770, .238)], [.044, .034, .027], n=30, sides=28), "skin")

# --- wings: arm, five fingers, skin between them ----------------------------------
def wing(m):
    J = (1112, 452); root = (1000, 540); tips = [(1262, 470), (1318, 588), (1318, 716), (1262, 838), (1168, 930)]; h = .075
    f = lambda p, z: at(*(flip([(*p, 0)])[0][:2] if m else p), z)
    fingers = []
    for i, t in enumerate(tips):
        mid = ((J[0] + t[0]) / 2 + (18 - i * 9), (J[1] + t[1]) / 2 - 26 + i * 4); pts = [(J[0] - i * 7, J[1] + i * 7), mid, t]; fingers.append(pts)
        keep(tube("finger", [f(pts[0], h + .012), f(pts[1], h + .016), f(pts[2], h - .02)], [.0105, .0070, .0022], n=40, sides=14), "bone")
        keep(lathe("joint", [(-.008, .001), (-.006, .008), (0, .0105), (.006, .008), (.008, .001)], f(mid, h + .013), (0, -1, 0), 20), "bone")
    keep(tube("arm", [f(root, h - .01), f((1050, 480), h + .006), f(J, h + .014)], [.018, .0135, .0125], n=40, sides=16), "bone"); keep(tube("claw", [f(J, h + .014), f((1112, 418), h + .02), f((1094, 396), h + .012)], [.010, .007, .0012], n=24, sides=12), "bone")
    fingers.append([(1010, 560), (1070, 760), (1120, 900)])
    for a, b in zip(fingers[:-1], fingers[1:]):
        A, B = spline(np.array(a, float), 40), spline(np.array(b, float), 40); g, k = [], []; n = 6
        for i in range(n + 1):
            s = i / n; line = A * (1 - s) + B * s; t = np.linspace(0, 1, 40); pull = .20 * np.sin(np.pi * s)
            end = np.clip(t * (1 - pull), 0, 1); line = np.stack([np.interp(end, t, line[:, c]) for c in range(2)], 1)
            z = h - .030 * np.sin(np.pi * s) * np.clip(t * 1.6, 0, 1) ** .7 - .02 * t; z += (.0045 if i % 2 else 0) * np.sin(np.pi * t); g.append([(x, y, q) for (x, y), q in zip(line[::3], z[::3])]); k.append("e" if i in (0, n) else "r" if i % 2 else "v")
        keep(sheet("skin", g, k, 60, 5, m), "wing", 0, .004)
for m in (False, True): wing(m)

# --- the plate with the name ---------------------------------------------------------
def slab(x0, y0, x1, y1, h, d, kind, bevel):
    v = [at(x, y, z) for z in (h - d, h) for x, y in ((x0, y0), (x1, y0), (x1, y1), (x0, y1))]; return keep(mesh("slab", v, [(3, 2, 1, 0), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)], False), kind, bevel=bevel)
slab(640, 1466, 954, 1566, .165, .15, "trim", .009); slab(653, 1479, 941, 1553, .1652, .002, "dark", 0); text("BHRAM", 797, 1517, .083, .166, thick=.010, stretch=1.05, track=1.06)

COLOURS = {"cloth": .25, "trim": 1.0, "metal": 1.0, "skin": .75, "bone": .6, "wing": .15, "dark": .05, "void": 0.0}
print("parts", len(parts))
if __name__ == "__main__":
    mode = sys.argv[1]; name = sys.argv[2] if len(sys.argv) > 2 else "figure"
    if mode == "clay":
        c, void = clay(), clay("void", (.004, .004, .004), 1)
        for o in parts: o.data.materials.clear(); o.data.materials.append(void if o["kind"] == "void" else c)
        wall = mesh("wall", [(-3, 0, -3), (3, 0, -3), (3, 0, 3), (-3, 0, 3)], [(0, 1, 2, 3)]); wall.data.materials.append(c)
        light("key", (-2.2, -2.2, 2.6), (0, 0, 0), .9, 105); light("fill", (2.6, -2.2, .1), (0, 0, 0), 2.4, 13); w = bpy.data.worlds.new("w"); bpy.context.scene.world = w; w.color = (.015, .015, .016)
        view = sys.argv[3] if len(sys.argv) > 3 else "front"; size = int(sys.argv[4]) if len(sys.argv) > 4 else 800; box = [float(x) for x in sys.argv[5].split(",")] if len(sys.argv) > 5 else [0, -.04, 1.98]
        if view == "front": camera((box[0], -5, box[1]), (box[0], 0, box[1]), ortho=box[2])
        else: camera((-2.3, -3.6, .75), (0, -.08, -.03), lens=62)
        render(f"{WORK}/{name}.png", size, size, int(__import__("os").environ.get("SPP", "10")))
    if mode == "bake":
        # every triangle with its kind; depth.c looks at them straight from the front
        dg = bpy.context.evaluated_depsgraph_get(); out = open(f"{WORK}/figure.tri", "wb"); total = 0
        for o in parts:
            if o["kind"] in ("cloth", "wing", "dark", "void") and len(o.data.vertices) > 200: q = o.modifiers.new("fine", "SUBSURF"); q.levels = q.render_levels = 1
        dg.update()
        for o in parts:
            e = o.evaluated_get(dg); me = e.to_mesh(); me.calc_loop_triangles(); v = np.empty(len(me.vertices) * 3, np.float32); me.vertices.foreach_get("co", v); v = v.reshape(-1, 3)
            M = np.array(o.matrix_world); v = v @ M[:3, :3].T + M[:3, 3]; t = np.empty(len(me.loop_triangles) * 3, np.int32); me.loop_triangles.foreach_get("vertices", t)
            q = v[t].reshape(-1, 3, 3)[:, :, [0, 2, 1]]; q[:, :, 2] *= -1; r = np.concatenate([q.reshape(-1, 9), np.full((len(q), 1), COLOURS[o["kind"]])], 1).astype(np.float32); out.write(r.tobytes()); total += len(r); e.to_mesh_clear()
        out.close(); print("triangles", total)
