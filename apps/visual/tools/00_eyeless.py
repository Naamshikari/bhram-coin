"""The owner's emblem at its largest size, with the hood empty.

Input: the 1600 px master. Only the two bright slits inside the hood are
replaced by the darkness around them, exactly as on the coin image already in
use. Nothing else in the emblem changes."""
import sys
import cv2
import numpy as np

src, out = sys.argv[1], sys.argv[2]
im = cv2.imread(src, cv2.IMREAD_COLOR)
assert im.shape == (1600, 1600, 3)
y0, y1, x0, x1 = 268, 345, 725, 870
box = im[y0:y1, x0:x1].copy()
lum = box.max(axis=2)
mask = (lum > 26).astype(np.uint8)
# only the slits: components that do not touch the border of the box
n, lab, stats, _ = cv2.connectedComponentsWithStats(mask)
keep = np.zeros_like(mask)
for i in range(1, n):
    x, y, w, h, a = stats[i]
    if x > 2 and y > 2 and x + w < box.shape[1] - 2 and y + h < box.shape[0] - 2 and a > 12:
        keep[lab == i] = 1
        print("slit", x + x0, y + y0, w, h, a)
keep = cv2.dilate(keep, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (17, 17)))
fill = cv2.inpaint(box, keep, 9, cv2.INPAINT_TELEA).astype(np.float32)
soft = cv2.GaussianBlur(fill, (0, 0), 6)
rng = np.random.default_rng(1)
soft += rng.normal(0, .8, soft.shape)
k = cv2.GaussianBlur(keep.astype(np.float32), (0, 0), 2)[..., None]
im[y0:y1, x0:x1] = np.clip(box * (1 - k) + np.minimum(fill, soft) * k, 0, 255).astype(np.uint8)
cv2.imwrite(out, im, [cv2.IMWRITE_WEBP_QUALITY, 94])
