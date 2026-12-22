"""Both hands as solid bodies: bones with flesh around them, melted together
by a smooth union of distance fields, then meshed. Local frame: the wrist at
the origin; built in millimetres of a real hand and scaled."""
import numpy as np
from skimage import measure
from common import *

def smin(a, b, k):
    h = np.clip(.5 + .5 * (b - a) / k, 0, 1); return b + (a - b) * h - k * h * (1 - h)
class Clay:
    def __init__(s, lo, hi, step):
        s.lo, s.step = np.array(lo, float), step
        ax = [np.arange(l, h + step, step, dtype=np.float32) for l, h in zip(lo, hi)]
        s.g = np.stack(np.meshgrid(*ax, indexing="ij"), -1); s.d = np.full(s.g.shape[:3], 99., np.float32)
    def cone(s, a, b, ra, rb, k=2.5, squash=None):
        """A tapered bone between two points."""
        a, b = np.array(a, np.float32), np.array(b, np.float32); ab = b - a
        t = np.clip(((s.g - a) @ ab) / (ab @ ab), 0, 1); q = s.g - (a + t[..., None] * ab)
        if squash is not None: n, f = squash; n = np.array(n, np.float32) / np.linalg.norm(n); q = q + (q @ n)[..., None] * n * (1 / f - 1)
        s.d = smin(s.d, np.linalg.norm(q, axis=-1) - (ra + (rb - ra) * t), k)
    def finger(s, p, r, nail=None, k=1.6):
        for i in range(len(p) - 1): s.cone(p[i], p[i + 1], r[i], r[i + 1], k if i else 3.2)
        for i in range(1, len(p) - 1):  # knuckles
            s.d = smin(s.d, np.linalg.norm(s.g - np.array(p[i], np.float32), axis=-1) - r[i] * 1.05, 2.0)
    def out(s, name, to):
        v, f, _, _ = measure.marching_cubes(s.d, 0); v = v * s.step + s.lo
        return mesh(name, np.array([to @ Vector(map(float, q)) for q in v]), f[:, ::-1])

def open_hand(name, to, step=1.1):
    """Palm up and towards the reader, fingers rising like a cup. x: across to the outside, y: towards the reader (minus), z: up."""
    c = Clay((-62, -62, -34), (44, 52, 118), step)
    c.cone((22, 26, -12), (8, 8, 6), 15, 15, 4, ((0, 0, 1), .85)); c.cone((8, 8, 6), (-6, -4, 22), 17, 20, 8, ((.3, -.5, .8), .72))
    c.cone((-2, -10, 16), (-26, -14, 34), 13, 10, 8); c.cone((8, 10, 16), (-14, 14, 40), 11, 9, 8); c.cone((8, -14, 12), (20, -26, 24), 11, 8, 8)
    # little finger to first finger, from the outside to the body
    c.finger([(-30, -14, 34), (-43, -17, 52), (-45, -13, 72), (-38, -8, 88)], [8.0, 6.6, 5.6, 3.6])
    c.finger([(-20, 0, 40), (-29, -2, 64), (-28, 3, 88), (-19, 9, 107)], [8.6, 7.2, 6.2, 3.9])
    c.finger([(-8, 10, 42), (-12, 11, 68), (-8, 16, 92), (2, 22, 110)], [8.8, 7.4, 6.4, 4.0])
    c.finger([(6, 16, 38), (7, 19, 62), (12, 24, 83), (20, 29, 98)], [8.4, 7.0, 6.0, 3.8])
    c.finger([(18, -24, 22), (27, -36, 36), (29, -40, 54), (25, -41, 68)], [9.6, 7.8, 7.0, 4.4])
    return c.out(name, to)

def fist(name, to, step=1.1, grip=8.5):
    """Closed around a rod along z. The backs of the fingers face the reader (-y)."""
    c = Clay((-48, -50, -62), (58, 44, 62), step)
    c.cone((-44, 6, -26), (-24, 4, -12), 14, 15, 4); c.cone((-24, 4, -12), (-2, 14, 4), 17, 17, 9, ((0, 1, 0), .8)); c.cone((-20, 8, 8), (4, 18, 20), 12, 12, 9)
    for i, (z, r, reach) in enumerate([(27, 8.4, 1.0), (10, 8.8, 1.06), (-7, 8.5, 1.02), (-23, 7.4, .9)]):
        R = grip + r * .92
        def at(a, q=R, dz=0): return (q * np.cos(a) * reach + 1, -q * np.sin(a) * reach + 2, z + dz)
        c.finger([at(-2.5, R + 3), at(-.95, R + 2.0), at(.55, R + 1.5), at(1.75), at(2.75, R - 1.5, -1)], [r * 1.02, r * 1.05, r, r * .94, r * .78], k=1.1)
    c.finger([(-20, -2, 10), (-20, -16, 30), (-6, -24, 41), (7, -20, 45)], [10, 8.6, 7.8, 5.2])
    return c.out(name, to)
if __name__ == "__main__":
    from mathutils import Matrix
    clean(); m = clay()
    a = open_hand("open", Matrix.Translation((-.09, 0, -.04)) @ Matrix.Scale(.00155, 4)); b = fist("fist", Matrix.Translation((.11, 0, .02)) @ Matrix.Scale(.00155, 4))
    r = tube("rod", [(.112, .003, -.2), (.112, .003, .2)], [.013, .013], smooth_path=False)
    for o in (a, b, r):
        o.data.materials.append(m)
        if o != r: q = o.modifiers.new("s", "SMOOTH"); q.iterations = 4; q.factor = .5
    light("k", (-.6, -.8, .9), (0, 0, 0), .4, 7); light("f", (.8, -.7, 0), (0, 0, 0), .6, 1.2)
    w = bpy.data.worlds.new("w"); bpy.context.scene.world = w; w.color = (.02, .02, .02)
    camera((0, -2, 0), (0, 0, .015), ortho=.44); render(f"{WORK}/hands.png", 900, 520, 16)
