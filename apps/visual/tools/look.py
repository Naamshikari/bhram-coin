"""Look at a height field as a lit object: raking light, cast shadows, metal.
Only for judging the relief by eye while sculpting."""
import sys
import cv2
import numpy as np


def normals(h):
    gx = cv2.Scharr(h, cv2.CV_32F, 1, 0) / 32
    gy = cv2.Scharr(h, cv2.CV_32F, 0, 1) / 32
    n = np.dstack([-gx, -gy, np.ones_like(h)])
    return n / np.linalg.norm(n, axis=2, keepdims=True)


def shade(h, az=135, el=28, albedo=None, rough=.38, shadow=True):
    n = normals(h)
    a, e = np.radians(az), np.radians(el)
    l = np.array([np.cos(a) * np.cos(e), -np.sin(a) * np.cos(e), np.sin(e)], np.float32)
    v = np.array([0, 0, 1], np.float32)
    hv = (l + v) / np.linalg.norm(l + v)
    nl = np.clip(n @ l, 0, 1)
    nh = np.clip(n @ hv, 0, 1)
    al = rough ** 2
    d = al ** 2 / (np.pi * ((nh ** 2) * (al ** 2 - 1) + 1) ** 2)
    out = .30 * nl + .16 * d * nl
    if shadow:
        H, W = h.shape
        occ = np.full_like(h, -1e3)
        yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
        for t in np.geomspace(1, 70, 26):
            s = cv2.remap(h, xx + np.float32(l[0] / np.cos(e) * t), yy + np.float32(l[1] / np.cos(e) * t), cv2.INTER_LINEAR)
            occ = np.maximum(occ, (s - h) / t)
        out = out * np.clip((np.tan(e) - occ) / .12 + .5, 0, 1)
    out += .05 * (n[..., 2] ** 2)
    rgb = np.array([.12, .22, .33], np.float32)[::-1][None, None] * 1.0
    base = np.array([.19, .47, .69], np.float32)  # BGR bronze, linear
    c = out[..., None] * (base if albedo is None else albedo) * 3.2
    c = c / (1 + c)
    return (255 * np.clip(c, 0, 1) ** (1 / 2.2)).astype(np.uint8)
