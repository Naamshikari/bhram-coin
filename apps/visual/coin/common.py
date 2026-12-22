"""Shared helpers for the coin's model. Units: 1 is the coin's radius.
x to the right, z up, the reader looks along +y (so -y is towards the reader)."""
import math
import os
import numpy as np
import bpy
import bmesh
from mathutils import Vector

WORK = os.environ.get("COIN_WORK", "/home/claude/coinwork")

def clean():
    bpy.ops.wm.read_factory_settings(use_empty=True)

def mesh(name, verts, faces, smooth=True):
    m = bpy.data.meshes.new(name)
    m.from_pydata([tuple(map(float, v)) for v in verts], [], [tuple(map(int, f)) for f in faces])
    m.validate()
    if smooth:
        m.shade_smooth()
    o = bpy.data.objects.new(name, m)
    bpy.context.scene.collection.objects.link(o)
    return o

def spline(points, n):
    """Points on a smooth curve through the given ones (centripetal enough for us)."""
    p = np.array(points, float)
    p = np.vstack([2 * p[0] - p[1], p, 2 * p[-1] - p[-2]])
    k = len(p) - 3
    out = []
    for t in np.linspace(0, k, n):
        i = min(int(t), k - 1); f = t - i
        a, b, c, d = p[i:i + 4]
        out.append(.5 * (2 * b + (c - a) * f + (2 * a - 5 * b + 4 * c - d) * f * f + (3 * b - a - 3 * c + d) * f ** 3))
    return np.array(out)

def tube(name, points, radii, n=60, sides=20, flat=1.0, caps=True, smooth_path=True):
    """A round body along a curve; radii are given at the points."""
    p = spline(points, n) if smooth_path else np.array(points, float)
    n = len(p)
    r = np.interp(np.linspace(0, 1, n), np.linspace(0, 1, len(radii)), radii)
    t = np.gradient(p, axis=0); t /= np.linalg.norm(t, axis=1, keepdims=True) + 1e-12
    ref = np.array([0, 1.0, 0]) if abs(t[0][1]) < .9 else np.array([1.0, 0, 0])
    verts, faces = [], []
    u = np.cross(t[0], ref); u /= np.linalg.norm(u)
    for i in range(n):
        u = u - t[i] * np.dot(u, t[i]); u /= np.linalg.norm(u)
        v = np.cross(t[i], u)
        for k in range(sides):
            a = 2 * math.pi * k / sides
            verts.append(p[i] + r[i] * (u * math.cos(a) + v * math.sin(a) * flat))
    for i in range(n - 1):
        for k in range(sides):
            a, b = i * sides + k, i * sides + (k + 1) % sides
            faces.append((a, b, b + sides, a + sides))
    if caps:
        faces.append(tuple(range(sides))[::-1]); faces.append(tuple((n - 1) * sides + k for k in range(sides)))
    o = mesh(name, verts, faces)
    return o

def lathe(name, profile, at, direction, sides=48):
    """Profile: (distance along the axis, radius)."""
    d = Vector(direction).normalized(); q = d.to_track_quat("Z", "Y")
    verts, faces = [], []
    for z, r in profile:
        for k in range(sides):
            a = 2 * math.pi * k / sides
            verts.append(tuple(Vector(at) + q @ Vector((r * math.cos(a), r * math.sin(a), z))))
    for i in range(len(profile) - 1):
        for k in range(sides):
            a, b = i * sides + k, i * sides + (k + 1) % sides
            faces.append((a, b, b + sides, a + sides))
    faces.append(tuple(range(sides))[::-1]); faces.append(tuple((len(profile) - 1) * sides + k for k in range(sides)))
    return mesh(name, verts, faces)

def clay(name="clay", colour=(.42, .41, .40), rough=.62):
    m = bpy.data.materials.new(name); m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*colour, 1); b.inputs["Roughness"].default_value = rough
    return m

def light(name, at, aim, size, power):
    l = bpy.data.lights.new(name, "AREA"); l.size = size; l.energy = power
    o = bpy.data.objects.new(name, l); o.location = at
    o.rotation_euler = (Vector(aim) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.collection.objects.link(o); return o

def camera(at, aim, ortho=None, lens=70):
    c = bpy.data.cameras.new("cam"); o = bpy.data.objects.new("cam", c); o.location = at
    o.rotation_euler = (Vector(aim) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
    if ortho: c.type = "ORTHO"; c.ortho_scale = ortho
    else: c.lens = lens
    bpy.context.scene.collection.objects.link(o); bpy.context.scene.camera = o; return o

def render(path, w, h, samples=32):
    s = bpy.context.scene; s.render.engine = "CYCLES"; s.cycles.device = "CPU"; s.cycles.samples = samples
    s.cycles.use_denoising = True; s.cycles.max_bounces = 3; s.render.threads_mode = "FIXED"; s.render.threads = 2
    s.render.resolution_x = w; s.render.resolution_y = h; s.render.filepath = path
    s.view_settings.view_transform = "AgX"
    bpy.ops.render.render(write_still=True)
