"""The hooded figure, carved in relief. Every fold is a stroke written down here.

dx is the distance from the middle line, y runs down the plan of 1600. Strokes on
cloth are (dx, y, outer width, inner width, height).
  carve.py <n> [fine]     carves and saves figure-<n>.npz"""
import sys
from relief import *
from PIL import Image, ImageDraw, ImageFont
AX = 797.0
DARK, CLOTH, TRIM, SKIN, METAL, BONE, WING, DEEP = 0, 1, 2, 3, 4, 5, 6, 7; import relief; FOLD = relief.DEEP
rng = np.random.default_rng(11)

def carve(n):
    r = Relief(n)
    X = lambda s, p: [(AX + s * q[0], *q[1:]) for q in p]
    def st(s, p, wob=0):                                            # a stroke on side s; the left side is redrawn by a slightly different hand
        p = np.array(p, float)
        if wob:
            p = spline(p, 12); t = np.linspace(0, 1, len(p)); a, b, c, d = rng.uniform(0, 6.28, 4); calm = np.sin(np.pi * np.clip(t, .02, .98)); g = 1.0 if s > 0 else 1.5
            p[:, 0] += wob * .55 * g * np.sin(t * 4.2 + a) * calm; p[:, 2:4] *= (rng.uniform(.88, 1.12) + .13 * np.sin(t * 6.1 + b))[:, None]; p[:, 4] *= rng.uniform(.9, 1.1) + .16 * np.sin(t * 7.3 + c) + .07 * np.sin(t * 15 + d)
        q = p.copy(); q[:, 0] = AX + s * p[:, 0]
        if s < 0: q[:, [2, 3]] = q[:, [3, 2]]
        return q
    def both(p): return [(-a, b, h) for a, b, h in p if a] + p
    def body(p): return r.body([(AX + a, b, h) for a, b, h in p])
    def plate(outer, holes, z, rise, bevel, mark=TRIM, smooth=False):
        m = r.mask(outer, smooth)
        for q in holes: m &= ~r.mask(q, smooth)
        d = cv2.distanceTransform(m.astype(np.uint8), cv2.DIST_L2, cv2.DIST_MASK_PRECISE) / r.k; t = np.clip(d / bevel, 0, 1); h = (z + rise * np.sqrt(1 - (1 - t) ** 2)) * r.k; w = m & (h > r.h); r.h[w] = h[w]; r.mark[w] = mark
    def border(m, where, wide, high, line=0, at=0):
        """A raised border that follows the edge of a piece, and a fine line inside it; corners meet exactly."""
        d = cv2.distanceTransform(np.pad(m.astype(np.uint8), 1), cv2.DIST_L2, cv2.DIST_MASK_PRECISE)[1:-1, 1:-1] / r.k; t = np.clip(np.abs(d - wide * .62) / (wide * .62), 0, 1); add = high * np.sqrt(1 - t * t) * (d > 0)
        if line: u = np.clip(np.abs(d - at) / line, 0, 1); add = np.maximum(add, line * .9 * np.sqrt(1 - u * u))
        g = add * where; r.h += g * r.k; r.mark[(g > .3) & m] = TRIM
    def gem(x, y, w, h, z, rise):
        t = 1 - np.abs(r.x - x) / w - np.abs(r.y - y) / h; q = (z + rise * t) * r.k; m = (t > 0) & (q > r.h); r.h[m] = q[m]; r.mark[m] = TRIM

    # ---- wings, lowest of all
    dn = lambda y: 532 + (y - 462) * .92                             # the wing stands below the pyramids
    for s in (-1, 1):
        J = (300, 532); tips = [(x, dn(y)) for x, y in ((446, 512), (536, 616), (566, 742), (528, 878), (436, 986))]; fingers = []
        for i, t in enumerate(tips):
            a = (J[0] - 2 * i, J[1] + 6 * i); mid = (a[0] + (t[0] - a[0]) * .46 + (26 - 9 * i), a[1] + (t[1] - a[1]) * .46 - 26 + 3 * i); fingers.append(spline([a, mid, t], 4))
        fingers.append(spline([(250, 585), (285, 750), (318, 935)], 4)); hem = []
        for a, b in zip(fingers[:-1], fingers[1:]): m = (a[-1] + b[-1]) / 2; c = np.array([300., 696.]); hem += [tuple(a[-1]), tuple(m + (c - m) * .24)]
        out = [(200, 590), (258, 540), J] + [tuple(q) for q in fingers[0][8::10]]; edge = spline(hem + [(318, 935)], 3); poly = np.vstack([out, edge, [(250, 806), (200, 677)]]); poly[:, 0] = AX + s * poly[:, 0]
        m = r.mask(poly, False); z = body([(s * 300, 539, 16), (s * 440, 585, 13), (s * 560, 788, 11), (s * 430, 1008, 11), (s * 260, 751, 20), (s * 330, 889, 17)]); F = np.zeros_like(r.h)
        for k in range(5):                                          # between two bones the skin hangs in slack folds that start at the wrist
            a, b = fingers[k], fingers[k + 1]; u = np.linspace(0, 1, 9)
            for g, hh in ((.20, 4.2), (.40, 6.0), (.62, 5.2), (.82, 3.8)):
                A = np.stack([np.interp(u, np.linspace(0, 1, len(a)), a[:, c]) for c in (0, 1)], 1); B = np.stack([np.interp(u, np.linspace(0, 1, len(b)), b[:, c]) for c in (0, 1)], 1); pull = 1 - .16 * np.sin(np.pi * g); L = A + (B - A) * g; L = L[0] + (L - L[0]) * pull
                gap = np.linalg.norm(B - A, axis=1); r.stroke(F, st(s, [(x, y, q * .15 + 1, q * .11 + 1, hh * np.sin(np.pi * min(.97, max(.03, t)) ** .7)) for (x, y), q, t in zip(L, gap, u)]), 1.2, 1.0)
        g = np.random.default_rng(31 + s)
        for k in range(5):                                          # veins leave the bones and branch towards the edge
            a, b = fingers[k], fingers[k + 1]
            for t0 in (.26, .42, .58, .72, .86):
                for f0, f1, src in ((0, .46, a), (1, .56, b)):
                    u = np.linspace(0, 1, 7); P_ = [np.array([np.interp(t0 + .17 * v, np.linspace(0, 1, len(c)), c[:, j]) for j in (0, 1)]) for v in u for c in (a, b)]; q = np.array([P_[2 * i] * (1 - (f0 + (f1 - f0) * v)) + P_[2 * i + 1] * (f0 + (f1 - f0) * v) for i, v in enumerate(u)]); q[1:-1] += g.normal(size=(5, 2)) * 2.0
                    r.stroke(F, st(s, [(x, y, 1.9 - 1.0 * v, 1.9 - 1.0 * v, F_ + 1.9 * (1 - .6 * v)) for (x, y), v, F_ in zip(q, u, [F[int(np.clip(y, 0, 1599) * r.k), int(np.clip(AX + s * x, 0, 1599) * r.k)] / FOLD for x, y in q])]), .8, .3)
        r.lay(z + F, m, 3, 3, WING)
        B = lambda p, mk=BONE: r.tube([(AX + s * x, y, zz, q) for x, y, zz, q in p], .9, mk)
        for i, a in enumerate(fingers[:5]):
            t = np.linspace(0, 1, 40); u = np.linspace(0, 1, len(a)); B([(np.interp(q, u, a[:, 0]), np.interp(q, u, a[:, 1]), 22 - 8 * q, 7.4 * (1 - q) ** .7 + 1.4 + 2.4 * np.exp(-((q - .46) / .045) ** 2)) for q in t])
        B([(196, 610, 18, 12), (244, 554, 23, 10), (285, 534, 26, 9), (302, 532, 26, 11)]); B([(302, 532, 27, 10), (311, 512, 28, 6.6), (305, 492, 27, 3.8), (291, 478, 24, .8)])

    # ---- the robe under everything: pleats that open towards the foot
    m = r.mask([(AX - 60, 540), (AX + 60, 540), (AX + 90, 1100), (AX + 190, 1290), (AX + 216, 1448), (AX + 198, 1462), (AX + 176, 1456), (AX + 150, 1470), (AX - 150, 1470), (AX - 176, 1456), (AX - 198, 1462), (AX - 216, 1448), (AX - 190, 1290), (AX - 90, 1100)], False)
    z = body(both([(0, 540, 42), (0, 900, 50), (0, 1480, 54), (60, 540, 36), (70, 1000, 40), (180, 1300, 24), (214, 1480, 22), (120, 1480, 46)])); P = []
    for x0, x1, w, h in ((0, 0, 15, 7), (17, 33, 13, 7), (32, 62, 16, 10), (47, 97, 17, 11), (58, 131, 18, 12), (68, 164, 17, 11), (78, 196, 15, 9)):
        for s in (-1, 1) if x0 else (1,): P.append(st(s, [(x0, 545, 8, 8, 1.5), (x0, 900, 8, 8, 3), (x0 + (x1 - x0) * .4, 1220, w * .8, w * .8, h * .8), (x1, 1482, w * 1.1, w * .95, h * 1.2)], 5))
    r.lay(z + r.folds(P, 1.0, 1.0), m, 5, 6, CLOTH); border(m, np.clip((r.y - 1425) / 12, 0, 1), 3.4, 3.4, 1.3, 12)

    for s in (-1, 1):
        # ---- inside of the sleeve: shadow with a few falling folds
        m = r.mask(X(s, [(330, 752), (362, 762), (382, 820), (386, 920), (374, 1030), (342, 1130), (298, 1200), (290, 1000), (300, 820)])); z = body([(s * 330, 760, 26), (s * 380, 900, 16), (s * 300, 900, 10), (s * 300, 1190, 18), (s * 360, 1080, 16)])
        r.lay(z + r.folds([st(s, [(352, 790, 9, 9, 0), (362, 900, 10, 14, 7), (344, 1050, 9, 12, 7), (306, 1180, 5, 6, 2)]), st(s, [(334, 830, 8, 8, 0), (338, 940, 8, 10, 6), (324, 1070, 7, 9, 6), (302, 1180, 4, 5, 2)])], 1.1, 1), m, 5, 7, DEEP)
        rim = spline([(362, 762), (382, 820), (386, 920), (374, 1030), (342, 1130), (300, 1198)], 3); r.tube([(AX + s * a, b, 19, 3.6) for a, b in rim], 1, TRIM, smooth=False)

        # ---- the coat: long folds from the arm to a hem that falls in points
        hem = [(350, 1132), (322, 1140), (308, 1248), (270, 1212), (244, 1330), (206, 1290), (178, 1398), (146, 1356), (118, 1432), (92, 1396)]
        m = r.mask(X(s, [(92, 540), (150, 540), (230, 640), (296, 860), (336, 1020)] + hem), False)
        z = body([(s * 92, 560, 50), (s * 92, 1000, 48), (s * 100, 1380, 40), (s * 200, 700, 46), (s * 200, 1000, 40), (s * 230, 1260, 32), (s * 330, 1000, 24), (s * 345, 1130, 20)])
        F = [st(s, p, 8) for p in (
            [(124, 650, 16, 10, 0), (130, 860, 20, 14, 8), (122, 1130, 24, 15, 14), (118, 1428, 22, 15, 17)],
            [(150, 700, 12, 14, 0), (170, 900, 26, 13, 12), (170, 1130, 32, 13, 20), (178, 1392, 27, 11, 21)],
            [(196, 800, 12, 12, 0), (214, 960, 22, 14, 12), (230, 1120, 34, 14, 21), (244, 1322, 28, 10, 21)],
            [(240, 850, 12, 12, 2), (270, 980, 22, 14, 13), (292, 1110, 28, 13, 18), (308, 1240, 22, 9, 18)],
            [(270, 880, 10, 10, 2), (306, 1000, 16, 12, 10), (340, 1132, 16, 10, 12)],
            [(148, 980, 6, 6, 0), (146, 1130, 9, 7, 7), (147, 1352, 11, 8, 9)],
            [(200, 1060, 6, 6, 0), (204, 1160, 9, 7, 8), (209, 1286, 10, 7, 10)],
            [(262, 1070, 5, 5, 0), (268, 1130, 7, 6, 6), (273, 1206, 8, 6, 7)])]
        r.lay(z + r.folds(F, 1.25, 2.0), m, 4, 6, CLOTH)
        border(m, np.clip((r.y - 1090) / 60, 0, 1) * (np.abs(r.x - AX) > 90), 3.6, 3.6, 1.4, 13)

    # ---- front bands: straight and sharp against the soft cloth
    def band(s, a0, a1, y0, inner, outer, h):
        m = r.mask(X(s, [(a0, y0), (a1, y0), (a1, outer), (a0, inner)]), False); r.lay(np.full_like(r.h, h), m, 2.0, 5, CLOTH); border(m, np.clip((r.y - y0 - 8) / 8, 0, 1), 3.4, 3.2, 1.3, 11)
    for s in (-1, 1): band(s, 97, 141, 575, 1176, 1088, 62)
    for s in (-1, 1): band(s, 45, 91, 560, 1408, 1322, 66)
    m = r.mask([(AX - 41, 560), (AX + 41, 560), (AX + 41, 1470), (AX - 41, 1470)], False); r.lay(np.full_like(r.h, 56), m, 2, 5, CLOTH); border(m, np.clip((r.y - 640) / 20, 0, 1), 1.6, 1.6)

    # ---- sleeves: cloth hung over a raised forearm
    sleeve = np.zeros((n, n), bool)
    for s in (-1, 1):
        m = r.mask(X(s, [(96, 462), (134, 442), (184, 447), (236, 480), (280, 538), (308, 606), (328, 664), (346, 712), (351, 755), (337, 782), (322, 814), (309, 872), (307, 960), (313, 1050), (311, 1134), (298, 1206), (262, 1136), (212, 1024), (172, 900), (140, 760), (112, 610)]))
        z = body([(s * 110, 480, 58), (s * 180, 449, 42), (s * 236, 482, 42), (s * 278, 542, 44), (s * 180, 560, 76), (s * 120, 620, 62), (s * 240, 660, 92), (s * 340, 716, 66), (s * 300, 730, 92), (s * 355, 755, 74), (s * 250, 800, 88), (s * 160, 800, 66), (s * 310, 900, 66), (s * 240, 960, 74), (s * 190, 950, 62), (s * 300, 1130, 54), (s * 296, 1200, 46), (s * 250, 1090, 60)])
        F = [st(s, p, 6) for p in (
            # over the forearm, then straight down: broad ones first
            [(343, 753, 7, 9, 5), (318, 738, 10, 12, 11), (292, 772, 15, 13, 14), (284, 860, 14, 15, 14), (286, 990, 13, 15, 13), (298, 1120, 9, 12, 10), (299, 1192, 5, 6, 4)],
            [(340, 726, 8, 9, 4), (300, 708, 12, 13, 12), (258, 742, 17, 16, 17), (243, 850, 19, 17, 19), (250, 990, 16, 15, 16), (278, 1120, 9, 11, 9), (294, 1186, 4, 5, 2)],
            [(312, 676, 10, 11, 2), (262, 676, 15, 15, 12), (208, 728, 22, 18, 19), (188, 840, 23, 17, 19), (204, 970, 17, 14, 15), (246, 1096, 9, 9, 6)],
            [(272, 640, 10, 12, 0), (226, 654, 16, 15, 9), (176, 706, 20, 16, 15), (150, 800, 17, 14, 13), (166, 900, 12, 10, 8), (196, 996, 7, 8, 1)],
            # small ones, born between two broad ones and lost again
            [(322, 706, 5, 6, 0), (280, 700, 7, 8, 9), (240, 730, 8, 8, 12), (222, 790, 7, 8, 9), (218, 870, 5, 6, 0)],
            [(268, 800, 5, 5, 0), (266, 900, 7, 7, 9), (268, 1010, 7, 7, 10), (284, 1110, 5, 5, 3)],
            [(222, 920, 5, 5, 0), (228, 1000, 8, 7, 9), (250, 1080, 6, 6, 5), (268, 1130, 4, 4, 0)],
            [(240, 664, 6, 6, 0), (204, 690, 7, 8, 8), (176, 742, 7, 8, 8), (170, 790, 5, 5, 0)],
            # from the shoulder, wide and slow
            [(158, 456, 22, 18, 0), (208, 502, 32, 26, 10), (252, 576, 30, 26, 16), (280, 636, 21, 18, 10), (302, 684, 12, 12, 1)],
            [(122, 486, 16, 14, 0), (140, 560, 26, 20, 12), (176, 626, 25, 19, 14), (222, 660, 15, 14, 6), (258, 672, 9, 9, 0)],
            [(108, 540, 10, 9, 0), (118, 620, 17, 13, 9), (138, 690, 17, 14, 10), (160, 726, 10, 10, 2)],
            [(176, 566, 5, 5, 0), (202, 606, 8, 7, 9), (236, 640, 6, 6, 4), (260, 656, 4, 4, 0)])]
        r.lay(z + r.folds(F, 1.2, 3.0), m, 9, 12, CLOTH)
        sleeve |= m
        e = spline([(351, 755), (337, 782), (322, 814), (309, 872), (307, 960), (313, 1050), (311, 1134), (298, 1204)], 3); zz = np.interp(np.linspace(0, 1, len(e)), [0, .12, .3, .6, .85, 1], [72, 72, 64, 58, 52, 42])
        r.tube([(AX + s * a, b, c, 5.4) for (a, b), c in zip(e, zz)], 1, TRIM, smooth=False); e2 = e[6:-14] - [11, 0]; r.tube([(AX + s * a, b, c + 6, 2.4) for (a, b), c in zip(e2, zz[6:-14])], 1, TRIM, smooth=False)

    # ---- the hood: nothing inside
    inner = [(0, 222), (24, 240), (47, 276), (62, 326), (84, 382), (104, 432), (110, 466), (99, 502), (76, 542), (59, 584), (55, 626), (66, 672), (86, 722)]
    outer = [(0, 84), (13, 108), (40, 168), (73, 240), (107, 314), (135, 386), (154, 440), (161, 490), (152, 534), (134, 572), (116, 608), (106, 648), (98, 688), (86, 722)]
    mir = lambda p: [(AX - a, b) for a, b in p[::-1]]; half = lambda p: [(AX + a, b) for a, b in p]
    hole = np.vstack([spline(half(inner), 2), spline(mir(inner), 2)]); m0 = r.mask(hole, False)
    void = m0 & (r.y < 560); r.h[void] = -14 * r.k; r.mark[void] = DARK
    m = m0 & (r.y > 448 + 46 * np.cos(np.clip((r.x - AX) / 112, -1, 1) * np.pi / 2)) & (r.y < 590 + 34 * np.cos(np.clip((r.x - AX) / 60, -1, 1) * np.pi / 2))
    z = body(both([(0, 480, 10), (0, 540, 40), (0, 640, 54), (60, 470, 6), (100, 460, 2), (60, 560, 40), (90, 520, 26), (60, 640, 54)])); F = []
    for i, (y, d, w, h) in enumerate(((474, 40, 11, 8), (494, 52, 12, 9), (517, 62, 12, 9), (543, 70, 12, 8), (572, 74, 11, 6))): a = 98 - 8 * i; F.append(np.array([(AX - a, y - d * .9 + 26, 4, 4, 1), (AX - a * .5, y - d * .12 + 10, w * .8, w * .7, h * .85), (AX, y + 26, w, w * .8, h), (AX + a * .5, y - d * .12 + 10, w * .8, w * .7, h * .85), (AX + a, y - d * .9 + 26, 4, 4, 1)], float))
    r.lay(z + r.folds(F, 1.1, 1.5), m, 4, 5, CLOTH)
    m = r.mask(np.vstack([spline(half(outer), 2), spline(mir(outer), 2)]), False) & ~m0
    z = body(both([(0, 84, 40), (0, 130, 78), (0, 222, 110), (30, 160, 66), (73, 240, 50), (47, 276, 108), (62, 326, 110), (107, 314, 52), (84, 382, 112), (135, 386, 54), (104, 432, 112), (110, 466, 112), (158, 480, 62), (99, 502, 108), (76, 542, 100), (145, 545, 72), (58, 584, 88), (56, 630, 80), (104, 640, 74), (86, 720, 70)])); F = []
    for s in (-1, 1):
        w = 3; F += [st(s, [(0, 206, 12, 12, 11), (31, 226, 12, 12, 12), (57, 266, 12, 12, 12), (74, 318, 12, 12, 12), (96, 374, 12, 12, 12), (117, 426, 12, 12, 12), (123, 466, 12, 12, 12), (111, 508, 12, 12, 12), (88, 548, 11, 12, 11), (70, 588, 10, 11, 10), (65, 628, 9, 10, 9), (74, 674, 7, 8, 7), (86, 718, 3, 3, 1)])]
        F += [st(s, p, 6) for p in (
            [(5, 128, 10, 14, 1), (38, 200, 26, 16, 10), (76, 278, 30, 17, 15), (104, 350, 30, 17, 16), (130, 414, 24, 16, 15), (142, 470, 18, 15, 13), (134, 522, 16, 14, 13), (112, 564, 14, 13, 12), (92, 604, 12, 12, 10), (84, 646, 9, 9, 8), (85, 690, 6, 6, 5), (87, 718, 3, 3, 1)],
            [(96, 356, 5, 5, 0), (120, 400, 9, 8, 9), (134, 440, 8, 7, 7), (138, 476, 5, 5, 0)],
            [(24, 130, 6, 7, 0), (50, 190, 10, 9, 6), (76, 250, 8, 8, 4), (92, 290, 5, 5, 0)],
            [(156, 470, 6, 9, 2), (150, 526, 11, 10, 9), (128, 572, 12, 10, 11), (110, 608, 11, 10, 9), (100, 648, 8, 8, 7), (93, 692, 5, 5, 4), (88, 718, 2, 2, 0)])]
    F.append(np.array([(AX, 90, 7, 7, 3), (AX, 140, 11, 11, 7), (AX, 200, 9, 9, 6), (AX, 216, 8, 8, 4)], float))
    r.lay(z + r.folds(F, 1.15, 2.5), m, 7, 12, CLOTH)

    # ---- pendant, chain, the line of diamonds
    def wire(p, z, q, closed=True): p = list(p) + ([p[0]] if closed else []); r.tube([(x, y, z, q) for x, y in p], 1, TRIM, smooth=False)
    circle = lambda x, y, q, k=90: [(x + q * np.cos(t), y + q * np.sin(t)) for t in np.linspace(0, 2 * np.pi, k, endpoint=False)]
    for s in (-1, 1):
        p = spline([(66, 470, 44), (58, 510, 62), (36, 580, 74), (7, 642, 78)], 1); l = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(p[:, :2], axis=0), axis=1))]); k = int(l[-1] / 9.4)
        for i in range(k):
            c = np.array([np.interp((i + .5) * 9.4, l, p[:, j]) for j in range(3)]); e = np.array([np.interp((i + .5) * 9.4 + 1, l, p[:, j]) for j in range(3)]) - c; e /= np.linalg.norm(e[:2]); g = np.array([-e[1], e[0]]); flat = i % 2 == 0
            if flat: r.tube([(AX + s * (c[0] + e[0] * 6.3 * np.cos(t) + g[0] * 3.7 * np.sin(t)), c[1] + e[1] * 6.3 * np.cos(t) + g[1] * 3.7 * np.sin(t), c[2], 1.55) for t in np.linspace(0, 2 * np.pi, 25)], 1, TRIM, smooth=False)
            else: r.tube([(AX + s * (c[0] - e[0] * 5.4), c[1] - e[1] * 5.4, c[2] - .5, 1.6), (AX + s * c[0], c[1], c[2] + 1.6, 1.75), (AX + s * (c[0] + e[0] * 5.4), c[1] + e[1] * 5.4, c[2] - .5, 1.6)], 1, TRIM)
    D = lambda y, w, h: [(AX, y - h), (AX + w, y), (AX, y + h), (AX - w, y)]
    for s in (-1, 1):                                              # a string of beads outside the chain
        p = spline([(88, 486, 40), (80, 540, 60), (56, 606, 74), (30, 652, 80)], 1); l = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(p[:, :2], axis=0), axis=1))])
        for i, t in enumerate(np.arange(3, l[-1], 6.6)): x, y, zz = (np.interp(t, l, p[:, j]) for j in range(3)); q = 3.9 if i % 6 == 0 else 2.6; r.tube([(AX + s * x, y - .01, zz, q), (AX + s * x, y + .01, zz, q)], 1, TRIM, smooth=False)
        r.tube([(AX + s * a, b, c, 1.3) for a, b, c in ((70, 492, 34), (44, 520, 56), (17, 538, 66))], 1, TRIM)                       # the choker
    plate(D(552, 13, 17), [D(552, 7.5, 10)], 62, 7, 3); gem(AX, 552, 6, 8, 62, 7)
    wire(circle(AX, 648, 8), 78, 2.6); m = np.hypot(r.x - AX, r.y - 692); q = m < 34; r.h[q] = np.maximum(r.h[q], (70 + 3 * np.clip((34 - m[q]) / 3, 0, 1)) * r.k); r.mark[q] = DEEP; wire(circle(AX, 692, 33), 76, 5.2); wire(circle(AX, 692, 23), 73, 1.1)
    q = m < 11; r.h[q] = np.maximum(r.h[q], (71 + np.sqrt(np.maximum(0, 121 - m[q] ** 2)) * .9) * r.k); r.mark[q] = TRIM
    m = r.mask(D(874, 72, 128), False); r.h[m] = np.maximum(r.h[m], 58 * r.k); r.mark[m] = DEEP; plate(D(874, 78, 138), [D(874, 63, 112)], 60, 17, 7); wire(D(874, 53, 94), 59, 1.2)
    for y, w, h in ((1034, 17, 24), (1104, 27, 40), (1180, 19, 27), (1268, 29, 58)): plate(D(y, w, h), [D(y, w * .66, h * .66)], 57, 11, 3.6 if w < 20 else 4.6); gem(AX, y, w * .46, h * .46, 57, 12)
    gem(AX, 1392, 15, 62, 60, 16)
    FONT = str(WORK / "Mona-Sans-BoldWide.ttf")
    def text(body_, x, y, size, z, rise, bevel, wide=1.0, track=0.0):
        k = 2; S = int(size * r.k * k); f = ImageFont.truetype(FONT, S); a = [f.getlength(c) + track * S for c in body_]; im = Image.new("L", (int(sum(a)) + S, S * 2), 0); d = ImageDraw.Draw(im); u = S / 2
        for c, w in zip(body_, a): d.text((u, S * 1.4), c, font=f, fill=255, anchor="ls"); u += w
        im = im.crop(im.getbbox()); im = im.resize((max(1, int(im.width * wide / k)), max(1, im.height // k)), Image.LANCZOS); g = np.asarray(im) > 127; x0, y0 = int(x * r.k - g.shape[1] / 2), int(y * r.k - g.shape[0] / 2); m = np.zeros((n, n), np.uint8); m[y0:y0 + g.shape[0], x0:x0 + g.shape[1]] = g
        t = np.clip(cv2.distanceTransform(m, cv2.DIST_L2, cv2.DIST_MASK_PRECISE) / r.k / bevel, 0, 1); w = m > 0; t = np.where(t < .8, t, .8 + (t - .8) * .5) / .9; r.h[w] = np.maximum(r.h[w], (z + rise * t[w]) * r.k); r.mark[w] = TRIM
    text("B", AX + 1, 874, 88, 57, 14, 5, .84)

    # ---- trident
    top, foot = np.array([1238., 612]), np.array([1092., 1182]); up = (top - foot) / np.linalg.norm(top - foot); rt = np.array([-up[1], up[0]]); T = lambda u, v, z: (*(top + up * v + rt * u), z)
    M = lambda p, **k: r.tube([(*T(a, b, z), q) for a, b, z, q in p], 1, METAL, **k); Z = 74
    M([(0, 4, Z, 9.5), (0, -120, Z, 9.5), (0, -330, Z - 4, 10.5), (0, -592, Z - 14, 12)])
    for v, q in ((-14, 14), (-30, 17.5), (-47, 13.5), (-62, 16.5), (-77, 13)): M([(-q * .62, v, Z, 6.4), (0, v, Z + q * .42, 6.8), (q * .62, v, Z, 6.4)])
    for v in np.arange(-232, -322, -8.5): M([(-9.5, v - 3, Z - 2, 3.6), (0, v, Z + 7, 4.2), (9.5, v + 3, Z - 2, 3.6)])
    M([(-84, 196, Z + 2, 8), (-91, 128, Z + 2, 9.6), (-81, 64, Z + 2, 11.4), (-46, 18, Z + 1, 13), (0, 3, Z + 1, 14), (46, 18, Z + 1, 13), (81, 64, Z + 2, 11.4), (91, 128, Z + 2, 9.6), (84, 196, Z + 2, 8)]); M([(0, 0, Z + 3, 14), (0, 74, Z + 3, 11.6), (0, 236, Z + 3, 8.2)])
    for u, v, w, l in ((-84, 188, 28, 80), (84, 188, 28, 80), (0, 226, 30, 88)):     # barbs: four planes meeting on a ridge
        p = [T(u + a, v + b, 0)[:2] for a, b in ((0, l), (w, -10), (0, 6), (-w, -10))]; m = r.mask(p, False); X_, Y_ = r.x - top[0], r.y - top[1]; a = np.abs(X_ * rt[0] + Y_ * rt[1] - u); b = X_ * up[0] + Y_ * up[1] - v; width = np.clip((l - b) / (l + 10) * w, .1, None)
        zz = (Z - 1 + 17 * np.clip(1 - a / width, 0, 1) * np.clip((l - b) / 26, 0, 1) ** .7) * r.k; g = m & (zz > r.h); r.h[g] = zz[g]; r.mark[g] = METAL

    # ---- hands
    q = []
    def bone(a, b, ra, rb, k): q.append((*a, ra, *b, rb, k))
    def hand(box, about, g=1.12):
        for i, v in enumerate(q):
            for j in (0, 4): q[i] = (*q[i][:j], *[about[c] + (q[i][j + c] - about[c]) * g for c in range(3)], q[i][j + 3] * g, *q[i][j + 4:])
        h, k = r.h.copy(), r.mark.copy(); r.solids(q, box, SKIN); back = cv2.dilate(sleeve.astype(np.uint8), cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (int(13 * r.k) | 1,) * 2)) > 0; r.h[back] = h[back]; r.mark[back] = k[back]
    def finger(p, rad, k0=5): [bone(p[i], p[i + 1], rad[i], rad[i + 1], k0 if i == 0 else 2.2) for i in range(len(p) - 1)]
    A = lambda p, d=-34: (p[0] + d, *p[1:])
    bone((AX - 236, 826, 44), (AX - 330, 807, 54), 31, 26, 4); bone((AX - 330, 807, 54), (446, 799, 60), 26, 22.5, 5)                       # forearm, wrist
    K = [A(q) for q in ((420, 792, 78), (410, 779, 68), (412, 766, 58), (424, 756, 49))]
    for a, w0, b in zip(K, (16, 17, 17, 16), ((474, 806, 66), (476, 801, 61), (478, 795, 54), (476, 789, 47))): bone(A(b), a, 18, w0, 4)
    finger([K[0], A((388, 780, 86)), A((362, 755, 86)), A((352, 724, 81))], [14.5, 11.6, 9.8, 6.4]); finger([K[1], A((378, 760, 75)), A((358, 722, 76)), A((360, 682, 71))], [15.5, 12.4, 10.6, 6.8])
    finger([K[2], A((390, 738, 63)), A((384, 692, 64)), A((394, 648, 59))], [15.5, 12.8, 11, 7]); finger([K[3], A((416, 726, 53)), A((421, 683, 54)), A((436, 644, 50))], [15, 12.2, 10.4, 6.8]); finger([A((460, 786, 58)), A((459, 750, 58)), A((466, 716, 57)), A((481, 692, 53))], [16, 13.6, 11.6, 7.2], 5)
    hand((280, 580, 560, 900), (450, 800, 60))
    q.clear(); c = top + up * -172; G = lambda u, v, z: (*(c + up * v + rt * u), Z + z)
    bone((AX + 236, 826, 44), (AX + 318, 805, 54), 31, 26, 4); bone((AX + 318, 805, 54), G(-50, -4, -4), 26, 23, 5)
    for v in (24, 6, -12, -29): bone(G(-46, v * .35 - 2, -6), G(4, v, -14), 17, 13, 4)
    for v, w, e in ((27, 11.2, 0), (7.5, 11.6, 3), (-12.5, 11.2, 1), (-31, 9.8, -4)): finger([G(12, v, -8), G(24 + e * .5, v, 7), G(6, v - .5, 21), G(-19 - e, v - 1.5, 15)], [w * 1.0, w * 1.02, w * .98, w * .72], 2.5)
    finger([G(-42, 8, 4), G(-31, 34, 14), G(-10, 47, 23), G(14, 47, 20)], [18, 13.6, 11.8, 7.6], 7)
    hand((1060, 690, 1300, 910), (*T(-20, -172, 0)[:2], Z))

    # ---- the plate with the name
    out = [(AX - 168, 1458), (AX + 168, 1458), (AX + 168, 1572), (AX - 168, 1572)]; m = r.mask(out, False); r.h[m] = 44 * r.k; r.mark[m] = DEEP
    plate(out, [[(AX - 156, 1470), (AX + 156, 1470), (AX + 156, 1560), (AX - 156, 1560)]], 44, 30, 5); text("BHRAM", AX, 1515, 62, 44, 20, 4.5, 1.04, .07)
    r.h = cv2.GaussianBlur(r.h, (0, 0), .45 * r.k); g = np.random.default_rng(8).normal(size=(n, n)).astype(np.float32); a = cv2.GaussianBlur(g, (0, 0), .9 * r.k) - cv2.GaussianBlur(g, (0, 0), 2.2 * r.k); a /= a.std()
    r.h += np.isin(r.mark, (CLOTH, DEEP)) * np.clip(a, -2.2, 2.2) * .20 * r.k; r.h += (r.mark == WING) * np.clip(a, -2, 2) * .13 * r.k                  # the finest burr comes off, .6 of a thousandth of the coin
    return r

if __name__ == "__main__":
    import time
    n = int(sys.argv[1]); t = time.time(); fine = "fine" in sys.argv; r = carve(n * 2 if fine else n); h, mark = r.h / r.k, r.mark
    if fine: h = cv2.resize(h, (n, n), interpolation=cv2.INTER_AREA); mark = mark[1::2, 1::2]        # carved twice as large, so that steep walls have no steps
    np.savez(WORK / f"figure-{n}.npz", h=h, mark=mark.astype(np.uint8)); print("carved", round(time.time() - t, 1), "s", r.h.max() / r.k)
