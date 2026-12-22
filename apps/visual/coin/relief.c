/* The engraver's tools, on a height field of n by n pixels. Loaded by relief.py.
   ridges  raised strokes with their own width left and right; where two meet a crease stays
   tubes   round bodies lying in or across the plane
   solids  round cones melted together (hands), seen from the front
   trace   light: a path tracer for one height field, any camera, clay or metal */
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#define MAX(a, b) ((a) > (b) ? (a) : (b))
typedef float f;

/* p: count points of (x, y, left, right, height); out: smooth maximum; power shapes the top; soft rounds the crease */
void ridge(f *out, int n, const f *p, int count, f power, f soft, f *dist, f *val) {
  int X0 = n, X1 = 0, Y0 = n, Y1 = 0;
  for (int i = 0; i < count; i++) {
    f w = MAX(p[i * 5 + 2], p[i * 5 + 3]) + 2;
    X0 = MIN(X0, (int)(p[i * 5] - w)); X1 = MAX(X1, (int)(p[i * 5] + w) + 1); Y0 = MIN(Y0, (int)(p[i * 5 + 1] - w)); Y1 = MAX(Y1, (int)(p[i * 5 + 1] + w) + 1);
  }
  X0 = MAX(0, X0); Y0 = MAX(0, Y0); X1 = MIN(n - 1, X1); Y1 = MIN(n - 1, Y1);
  if (X1 < X0 || Y1 < Y0) return;
  for (int y = Y0; y <= Y1; y++) for (int x = X0; x <= X1; x++) { dist[y * n + x] = 1e18f; val[y * n + x] = 0; }
  for (int i = 0; i + 1 < count; i++) {
    const f *a = p + i * 5, *b = a + 5; f ex = b[0] - a[0], ey = b[1] - a[1], l = ex * ex + ey * ey; if (l < 1e-9f) continue;
    f w = MAX(MAX(a[2], a[3]), MAX(b[2], b[3])) + 1;
    int x0 = MAX(X0, (int)(MIN(a[0], b[0]) - w)), x1 = MIN(X1, (int)(MAX(a[0], b[0]) + w) + 1), y0 = MAX(Y0, (int)(MIN(a[1], b[1]) - w)), y1 = MIN(Y1, (int)(MAX(a[1], b[1]) + w) + 1);
    for (int y = y0; y <= y1; y++) for (int x = x0; x <= x1; x++) {
      f px = x - a[0], py = y - a[1], t = (px * ex + py * ey) / l; t = t < 0 ? 0 : t > 1 ? 1 : t;
      f qx = px - ex * t, qy = py - ey * t, d = qx * qx + qy * qy; size_t k = (size_t)y * n + x;
      if (d >= dist[k]) continue;
      dist[k] = d; f side = ex * py - ey * px > 0 ? a[3] + (b[3] - a[3]) * t : a[2] + (b[2] - a[2]) * t, u = d / (side * side);
      val[k] = u < 1 ? (a[4] + (b[4] - a[4]) * t) * powf(1 - u, power) : 0;
    }
  }
  for (int y = Y0; y <= Y1; y++) for (int x = X0; x <= X1; x++) {
    size_t k = (size_t)y * n + x; f v = val[k]; if (v == 0) continue; f o = out[k];
    if (v < 0) { out[k] = o + v; continue; }
    f s = soft > 0 ? MAX(0, soft - fabsf(o - v)) / soft : 0; out[k] = MAX(o, v) + s * s * soft * .25f * MIN(1, MIN(o, v) / (soft + 1e-6f));
  }
}
/* p: (x, y, z, r); z is the axis height. Writes the front of the body and its mark where it is in front. */
void tube(f *h, f *mark, int n, const f *p, int count, f flat, f m) {
  for (int i = 0; i + 1 < count; i++) {
    const f *a = p + i * 4, *b = a + 4; f ex = b[0] - a[0], ey = b[1] - a[1], l = ex * ex + ey * ey + 1e-9f, w = MAX(a[3], b[3]) + 1;
    int x0 = MAX(0, (int)(MIN(a[0], b[0]) - w)), x1 = MIN(n - 1, (int)(MAX(a[0], b[0]) + w) + 1), y0 = MAX(0, (int)(MIN(a[1], b[1]) - w)), y1 = MIN(n - 1, (int)(MAX(a[1], b[1]) + w) + 1);
    for (int y = y0; y <= y1; y++) for (int x = x0; x <= x1; x++) {
      f t = ((x - a[0]) * ex + (y - a[1]) * ey) / l; t = t < 0 ? 0 : t > 1 ? 1 : t;
      f qx = x - a[0] - ex * t, qy = y - a[1] - ey * t, r = a[3] + (b[3] - a[3]) * t, u = r * r - qx * qx - qy * qy; if (u <= 0) continue;
      f z = a[2] + (b[2] - a[2]) * t + flat * sqrtf(u); size_t k = (size_t)y * n + x; if (z > h[k]) { h[k] = z; if (mark) mark[k] = m; }
    }
  }
}
/* q: count cones of (ax ay az ra  bx by bz rb  k), melted one into the next by k; looks down -z */
static f cones(const f *q, int c, f x, f y, f z) {
  f D = 1e9f;
  for (int i = 0; i < c; i++, q += 9) {
    f ax = x - q[0], ay = y - q[1], az = z - q[2], bx = q[4] - q[0], by = q[5] - q[1], bz = q[6] - q[2];
    f t = (ax * bx + ay * by + az * bz) / (bx * bx + by * by + bz * bz + 1e-9f); t = t < 0 ? 0 : t > 1 ? 1 : t;
    f dx = ax - bx * t, dy = ay - by * t, dz = az - bz * t, d = sqrtf(dx * dx + dy * dy + dz * dz) - (q[3] + (q[7] - q[3]) * t), k = q[8];
    f h = .5f + .5f * (D - d) / k; h = h < 0 ? 0 : h > 1 ? 1 : h; D = D + (d - D) * h - k * h * (1 - h);
  }
  return D;
}
void solids(f *h, int n, const f *q, int c, int x0, int y0, int x1, int y1, f top, f bottom) {
  x0 = MAX(0, x0); y0 = MAX(0, y0); x1 = MIN(n - 1, x1); y1 = MIN(n - 1, y1);
#pragma omp parallel for schedule(dynamic, 8)
  for (int y = y0; y <= y1; y++) for (int x = x0; x <= x1; x++) {
    f z = top; int hit = 0;
    for (int i = 0; i < 160 && z > bottom; i++) { f d = cones(q, c, x, y, z); if (d < .02f) { hit = 1; break; } z -= MAX(d * .8f, .02f); }
    if (hit && z > h[(size_t)y * n + x]) h[(size_t)y * n + x] = z;
  }
}

/* ---- light ------------------------------------------------------------- */
typedef struct { f x, y, z; } V;
static V v(f x, f y, f z) { V a = {x, y, z}; return a; }
static V add(V a, V b) { return v(a.x + b.x, a.y + b.y, a.z + b.z); }
static V mul(V a, f s) { return v(a.x * s, a.y * s, a.z * s); }
static f dot(V a, V b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
static V unit(V a) { return mul(a, 1 / sqrtf(dot(a, a) + 1e-20f)); }
static V cross(V a, V b) { return v(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x); }
static f rnd(uint32_t *s) { *s ^= *s << 13; *s ^= *s >> 17; *s ^= *s << 5; return (*s >> 8) * (1.f / 16777216.f); }
typedef struct { int n, m[3]; const f *h; f *up[3]; f top; } Field;
static const int CELL[3] = {4, 16, 64};
static f sample(const Field *F, f x, f y) {
  int i = (int)x, j = (int)y; if (x < 0 || y < 0 || i >= F->n - 1 || j >= F->n - 1) return -1e9f;
  f a = x - i, b = y - j; const f *p = F->h + (size_t)j * F->n + i, *q = p + F->n; return (p[0] * (1 - a) + p[1] * a) * (1 - b) + (q[0] * (1 - a) + q[1] * a) * b;
}
static int march(const Field *F, V o, V d, f far, V *hit) {
  f t = 0, n = F->n;
  if (o.z > F->top) { if (d.z >= 0) return 0; t = (F->top - o.z) / d.z; }
  f lat = sqrtf(d.x * d.x + d.y * d.y), fine = 1.f / MAX(lat, .25f), last = t;
  for (int i = 0; i < 4000; i++) {
    if (t > far) return 0;
    f x = o.x + d.x * t, y = o.y + d.y * t, z = o.z + d.z * t;
    if (z > F->top + .01f && d.z >= 0) return 0;
    if (x < 0 || y < 0 || x >= n - 1 || y >= n - 1) {
      if ((x < 0 && d.x <= 0) || (y < 0 && d.y <= 0) || (x >= n - 1 && d.x >= 0) || (y >= n - 1 && d.y >= 0)) return 0;
      last = t; t += fine; continue;
    }
    int jumped = 0;
    for (int l = 2; l >= 0; l--) {
      int c = CELL[l], i = (int)x / c, j = (int)y / c; f mx = F->up[l][(size_t)j * F->m[l] + i];
      f tx = d.x > 1e-9f ? ((i + 1) * c - x) / d.x : d.x < -1e-9f ? (i * c - x) / d.x : 1e9f, ty = d.y > 1e-9f ? ((j + 1) * c - y) / d.y : d.y < -1e-9f ? (j * c - y) / d.y : 1e9f, e = MIN(tx, ty) + 1e-3f;
      f low = d.z < 0 ? z + d.z * e : z;
      if (low > mx) { last = t; t += e; jumped = 1; break; }
      if (d.z < 0 && z > mx + .001f) { f e2 = (mx - z) / d.z; if (e2 > .01f) { last = t; t += e2; jumped = 1; break; } }
    }
    if (jumped) continue;
    if (z < sample(F, x, y)) {
      f a = last, b = t; for (int k = 0; k < 10; k++) { f m = (a + b) / 2; if (o.z + d.z * m < sample(F, o.x + d.x * m, o.y + d.y * m)) b = m; else a = m; }
      if (hit) *hit = v(o.x + d.x * a, o.y + d.y * a, o.z + d.z * a); return 1;
    }
    last = t; t += fine * .7f;
  }
  return 0;
}
static V normal(const Field *F, f x, f y) {
  int i = MIN(MAX((int)(x), 2), F->n - 4), j = MIN(MAX((int)(y), 2), F->n - 4); f a = x - i, b = y - j, gx[4], gy[4];
  for (int k = 0; k < 4; k++) {
    const f *p = F->h + (size_t)(j + (k >> 1)) * F->n + i + (k & 1); int n = F->n;
#define D(q, s) ((-q[2 * s] + 8 * q[s] - 8 * q[-s] + q[-2 * s]) / 12)
    gx[k] = D(p, 1) ; gy[k] = D(p, n);
  }
  f u = (gx[0] * (1 - a) + gx[1] * a) * (1 - b) + (gx[2] * (1 - a) + gx[3] * a) * b, w = (gy[0] * (1 - a) + gy[1] * a) * (1 - b) + (gy[2] * (1 - a) + gy[3] * a) * b;
  return unit(v(-u, -w, 1));
}
static void basis(V n, V *a, V *b) { *a = unit(fabsf(n.x) > .5f ? cross(n, v(0, 1, 0)) : cross(n, v(1, 0, 0))); *b = cross(n, *a); }
/* lights: count of (x y z  radius  r g b); a light is a disc facing the middle; sky: r g b.
   mark: 0 is the empty hood (black), 1 clay. cam: position, aim, up, tan of half the view (negative: parallel, half width). */
void trace(const f *h, const f *mark, int n, const f *cam, const f *lights, int nl, const f *sky, f clay, f *rgb, int w, int H, int spp, uint32_t seed) {
  Field F = {n}; F.h = h; F.top = -1e9f;
  for (size_t i = 0; i < (size_t)n * n; i++) F.top = MAX(F.top, h[i]);
  for (int l = 0; l < 3; l++) {
    int c = CELL[l], m = F.m[l] = n / c + 1; F.up[l] = malloc((size_t)m * m * sizeof(f)); for (int i = 0; i < m * m; i++) F.up[l][i] = -1e9f;
    for (int y = 0; y < n; y++) for (int x = 0; x < n; x++) { f z = h[(size_t)y * n + x]; for (int a = 0; a < 2; a++) for (int b = 0; b < 2; b++) { int i = MAX(0, x - a) / c, j = MAX(0, y - b) / c; f *q = F.up[l] + (size_t)j * m + i; if (z > *q) *q = z; } }
  }
  V eye = v(cam[0], cam[1], cam[2]), aim = v(cam[3], cam[4], cam[5]), fw = unit(add(aim, mul(eye, -1))), rt = unit(cross(v(cam[6], cam[7], cam[8]), fw)), up = cross(fw, rt); f half = cam[9]; f mid = n * .5f;
  /* y points down on the picture, so 'up' given as (0,-1,0) */
#pragma omp parallel for schedule(dynamic, 4)
  for (int j = 0; j < H; j++) for (int i = 0; i < w; i++) {
    uint32_t s = (uint32_t)(i * 73856093u ^ j * 19349663u ^ seed * 83492791u) | 1; for (int k = 0; k < 4; k++) rnd(&s); f R = 0, G = 0, B = 0;
    for (int q = 0; q < spp; q++) {
      f u = ((i + rnd(&s)) / w - .5f) * 2, t = (.5f - (j + rnd(&s)) / H) * 2 * H / w; V o, d;
      if (half < 0) { o = add(eye, add(mul(rt, -u * half), mul(up, -t * half))); d = fw; } else { o = eye; d = unit(add(fw, add(mul(rt, u * half), mul(up, t * half)))); }
      f tr = 1;
      for (int b = 0; b < 3; b++) {
        V p; if (!march(&F, o, d, 1e6f, &p)) { if (b) { R += tr * sky[0]; G += tr * sky[1]; B += tr * sky[2]; } else { R += .012f; G += .012f; B += .013f; } break; }
        int mx = MIN(n - 1, MAX(0, (int)(p.x + .5f))), my = MIN(n - 1, MAX(0, (int)(p.y + .5f))); if (mark && mark[(size_t)my * n + mx] < .5f) break;
        V N = normal(&F, p.x, p.y); if (dot(N, d) > 0) N = unit(add(N, mul(d, -1.02f * dot(N, d)))); tr *= clay; o = add(p, mul(N, .6f)); o.z += .1f;
        for (int l = 0; l < nl; l++) {
          const f *L = lights + l * 7; V c = v(L[0], L[1], L[2]), ax = unit(add(v(mid, mid, 0), mul(c, -1))), e1, e2; basis(ax, &e1, &e2); f r = L[3] * sqrtf(rnd(&s)), a = 6.2831853f * rnd(&s);
          V q2 = add(c, add(mul(e1, r * cosf(a)), mul(e2, r * sinf(a)))), D2 = add(q2, mul(o, -1)); f d2 = dot(D2, D2), len = sqrtf(d2); D2 = mul(D2, 1 / len); f nd = dot(N, D2); if (nd <= 0) continue;
          if (march(&F, o, D2, len, 0)) continue; f e = tr * nd * dot(D2, mul(ax, -1)) / d2; R += e * L[4]; G += e * L[5]; B += e * L[6];
        }
        V e1, e2; basis(N, &e1, &e2); f r = sqrtf(rnd(&s)), a = 6.2831853f * rnd(&s); d = unit(add(add(mul(e1, r * cosf(a)), mul(e2, r * sinf(a))), mul(N, sqrtf(MAX(0, 1 - r * r)))));
      }
    }
    f *c = rgb + ((size_t)j * w + i) * 3; c[0] = R / spp; c[1] = G / spp; c[2] = B / spp;
  }
  for (int l = 0; l < 3; l++) free(F.up[l]);
}

/* ---- metal -------------------------------------------------------------- */
/* boxes: count of (direction xyz, half width, half height, softness, r g b): soft boxes of light far away, on black */
static V sky_of(const f *B, int nb, V d) {
  V c = {0, 0, 0};
  for (int i = 0; i < nb; i++, B += 9) {
    V a = v(B[0], B[1], B[2]), e1, e2; f w = dot(d, a); if (w <= .02f) continue; e1 = unit(cross(v(0, 0, 1), a)); e2 = cross(a, e1);
    f x = fabsf(dot(d, e1) / w), y = fabsf(dot(d, e2) / w), s = B[5]; f k = (.5f - .5f * tanhf((x - B[3]) / s * 1.6f)) * (.5f - .5f * tanhf((y - B[4]) / s * 1.6f)); c = add(c, mul(v(B[6], B[7], B[8]), k));
  }
  return c;
}
/* light reflected by a clear skin of 'nm' nanometres on metal, for three colours; c is the cosine of the angle */
static V film_of(f nm, f c) {
  f n = 2.35f, ct = sqrtf(1 - (1 - c * c) / (n * n)), r1 = (c - n * ct) / (c + n * ct), r2 = .62f, L[3] = {618, 540, 452}, o[3];
  for (int i = 0; i < 3; i++) { f k = cosf(12.566371f * n * nm * ct / L[i]) * 2 * r1 * r2; o[i] = (r1 * r1 + r2 * r2 + k) / (1 + r1 * r1 * r2 * r2 + k); } return v(o[0], o[1], o[2]);
}
/* skin: 6 bytes a pixel: f0 r g b, roughness, film (unit 5 nm, 0 none), light given off. body: diffuse share of f0. */
void metal(const f *h, const f *mark, const uint8_t *skin, int n, const f *cam, const f *boxes, int nb, const f *glow, f body, f *rgb, int w, int H, int spp, uint32_t seed) {
  Field F = {n}; F.h = h; F.top = -1e9f;
  for (size_t i = 0; i < (size_t)n * n; i++) F.top = MAX(F.top, h[i]);
  for (int l = 0; l < 3; l++) {
    int c = CELL[l], m = F.m[l] = n / c + 1; F.up[l] = malloc((size_t)m * m * sizeof(f)); for (int i = 0; i < m * m; i++) F.up[l][i] = -1e9f;
    for (int y = 0; y < n; y++) for (int x = 0; x < n; x++) { f z = h[(size_t)y * n + x]; for (int a = 0; a < 2; a++) for (int b = 0; b < 2; b++) { int i = MAX(0, x - a) / c, j = MAX(0, y - b) / c; f *q = F.up[l] + (size_t)j * m + i; if (z > *q) *q = z; } }
  }
  V eye = v(cam[0], cam[1], cam[2]), aim = v(cam[3], cam[4], cam[5]), fw = unit(add(aim, mul(eye, -1))), rt = unit(cross(v(cam[6], cam[7], cam[8]), fw)), up = cross(fw, rt); f half = cam[9];
#pragma omp parallel for schedule(dynamic, 4)
  for (int j = 0; j < H; j++) for (int i = 0; i < w; i++) {
    uint32_t s = (uint32_t)(i * 73856093u ^ j * 19349663u ^ seed * 83492791u) | 1; for (int k = 0; k < 4; k++) rnd(&s); V sum = {0, 0, 0};
    for (int q = 0; q < spp; q++) {
      f u = ((i + rnd(&s)) / w - .5f) * 2, t = (.5f - (j + rnd(&s)) / H) * 2 * H / w; V o, d, tr = {1, 1, 1}, c = {0, 0, 0};
      if (half < 0) { o = add(eye, add(mul(rt, -u * half), mul(up, -t * half))); d = fw; } else { o = eye; d = unit(add(fw, add(mul(rt, u * half), mul(up, t * half)))); }
      for (int b = 0; b < 4; b++) {
        V p; if (!march(&F, o, d, 1e6f, &p)) { if (b) { V e = sky_of(boxes, nb, d); c = add(c, v(e.x * tr.x, e.y * tr.y, e.z * tr.z)); } break; }
        int mx = MIN(n - 1, MAX(0, (int)(p.x + .5f))), my = MIN(n - 1, MAX(0, (int)(p.y + .5f))); size_t at = (size_t)my * n + mx; if (mark[at] < .5f || (mark[at] > 9.5f && mark[at] < 10.5f)) break;
        const uint8_t *S = skin + at * 6; f e = S[5] / 255.f; e = e * e * (b ? 2.2f : 1); c = add(c, v(glow[0] * e * tr.x, glow[1] * e * tr.y, glow[2] * e * tr.z));
        V N = normal(&F, p.x, p.y), Vv = mul(d, -1); if (dot(N, Vv) < .02f) N = unit(add(N, mul(Vv, .04f - dot(N, Vv)))); f nv = MAX(.02f, dot(N, Vv)), g1 = 1 - nv; g1 = g1 * g1 * g1 * g1 * g1;
        V f0 = v(S[0] / 255.f, S[1] / 255.f, S[2] / 255.f); f0 = v(f0.x * f0.x, f0.y * f0.y, f0.z * f0.z); if (S[4]) { V k = film_of(S[4] * 5.f, nv); f0 = v(f0.x * k.x, f0.y * k.y, f0.z * k.z); }
        f sh = 1 - S[3] / 255.f; V fr = v(f0.x + MAX(sh, f0.x) * g1 - f0.x * g1, f0.y + MAX(sh, f0.y) * g1 - f0.y * g1, f0.z + MAX(sh, f0.z) * g1 - f0.z * g1); o = add(p, mul(N, .6f)); o.z += .1f;
        V e1, e2; basis(N, &e1, &e2); f pick = rnd(&s);
        if (pick < body) { f r = sqrtf(rnd(&s)), a = 6.2831853f * rnd(&s); d = unit(add(add(mul(e1, r * cosf(a)), mul(e2, r * sinf(a))), mul(N, sqrtf(MAX(0, 1 - r * r))))); tr = v(tr.x * f0.x, tr.y * f0.y, tr.z * f0.z); continue; }
        f a = S[3] / 255.f; a = MAX(.03f, a * a); f x = dot(Vv, e1) * a, y = dot(Vv, e2) * a, z = nv; V vh = unit(v(x, y, z)); f l2 = vh.x * vh.x + vh.y * vh.y; V T1 = l2 > 1e-9f ? mul(v(-vh.y, vh.x, 0), 1 / sqrtf(l2)) : v(1, 0, 0), T2 = cross(vh, T1);
        f r = sqrtf(rnd(&s)), ph = 6.2831853f * rnd(&s), t1 = r * cosf(ph), t2 = r * sinf(ph), k = .5f * (1 + vh.z); t2 = (1 - k) * sqrtf(MAX(0, 1 - t1 * t1)) + k * t2; V nh = add(add(mul(T1, t1), mul(T2, t2)), mul(vh, sqrtf(MAX(0, 1 - t1 * t1 - t2 * t2)))); nh = unit(v(a * nh.x, a * nh.y, MAX(1e-5f, nh.z)));
        V M = add(add(mul(e1, nh.x), mul(e2, nh.y)), mul(N, nh.z)); f vm = dot(Vv, M); V L = add(mul(M, 2 * vm), mul(Vv, -1)); f nl = dot(N, L); if (nl <= 0) break; f G = 2 * nl / (nl + sqrtf(a * a + (1 - a * a) * nl * nl)); tr = v(tr.x * fr.x * G, tr.y * fr.y * G, tr.z * fr.z * G); d = L;
      }
      f m = MAX(c.x, MAX(c.y, c.z)); if (m > 12) c = mul(c, 12 / m); sum = add(sum, c);
    }
    f *c = rgb + ((size_t)j * w + i) * 3; c[0] = sum.x / spp; c[1] = sum.y / spp; c[2] = sum.z / spp;
  }
  for (int l = 0; l < 3; l++) free(F.up[l]);
}

/* ---- satin: metal without noise, seen straight from the front ------------------------------------------------------------
   For every point the horizon is followed in 16 directions: that gives how much light reaches it, what shades it and what its
   mirror direction can see. skin: metal r g b, roughness, dirt r g b, share of dirt (all 0..255; colours are square roots). */
void satin(const f *h, const f *mark, const uint8_t *skin, int n, const f *boxes, int nb, const f *key, f *rgb) {
  enum { A = 16, S = 13 }; f cs[A], sn[A], st[S]; for (int i = 0; i < A; i++) { cs[i] = cosf(i * 6.2831853f / A); sn[i] = sinf(i * 6.2831853f / A); }
  f u = n / 2560.f; for (int i = 0; i < S; i++) st[i] = 1.2f * u * powf(1.43f, i) ;
  V kd = unit(v(key[0], key[1], key[2])); f kl = sqrtf(kd.x * kd.x + kd.y * kd.y), ke = kd.z / kl, soft = key[3];
#pragma omp parallel for schedule(dynamic, 8)
  for (int j = 0; j < n; j++) for (int i = 0; i < n; i++) {
    size_t at = (size_t)j * n + i; f *c = rgb + at * 3; c[0] = c[1] = c[2] = 0; if (mark[at] < .5f || (mark[at] > 9.5f && mark[at] < 10.5f)) continue;
    Field F = {n}; F.h = h; V N = normal(&F, i, j); const uint8_t *K = skin + at * 8; f z = h[at], hor[A], open = 0;
    for (int a = 0; a < A; a++) {
      f m = -.2f; for (int k = 0; k < S; k++) { int x = (int)(i + cs[a] * st[k] + .5f), y = (int)(j + sn[a] * st[k] + .5f); if (x < 0 || y < 0 || x >= n || y >= n) break; f t = (h[(size_t)y * n + x] - z - .3f * u) / st[k]; if (t > m) m = t; }
      hor[a] = m; f e = MAX(m, 0); open += 1 - e / sqrtf(1 + e * e);
    }
    open /= A;
#define HOR(dx, dy) ({ f t_ = atan2f(dy, dx) * (A / 6.2831853f); if (t_ < 0) t_ += A; int i_ = (int)t_; f g_ = t_ - i_; hor[i_ % A] * (1 - g_) + hor[(i_ + 1) % A] * g_; })
    f d = K[7] / 255.f, a = K[3] / 255.f; V m0 = v(K[0] / 255.f, K[1] / 255.f, K[2] / 255.f), dirt = v(K[4] / 255.f, K[5] / 255.f, K[6] / 255.f); m0 = v(m0.x * m0.x, m0.y * m0.y, m0.z * m0.z); dirt = v(dirt.x * dirt.x, dirt.y * dirt.y, dirt.z * dirt.z);
    V R = v(2 * N.z * N.x, 2 * N.z * N.y, 2 * N.z * N.z - 1); f rl = sqrtf(R.x * R.x + R.y * R.y) + 1e-4f, see = 1; if (rl > .02f) { f q = R.z / rl - HOR(R.x, R.y); q = (q + .30f) / .60f; see = q < 0 ? 0 : q > 1 ? 1 : q; see = see * see * (3 - 2 * see); }
    f lit = (ke - HOR(kd.x, kd.y)) / soft + .5f; lit = lit < 0 ? 0 : lit > 1 ? 1 : lit; lit = lit * lit * (3 - 2 * lit);
    V spec = {0, 0, 0}, wash = {0, 0, 0};
    for (int l = 0; l < nb; l++) {
      f b[9]; memcpy(b, boxes + l * 9, sizeof b); f grow = b[5] + a * a * 2.4f, k = b[3] * b[4] / ((b[3] + grow * .5f) * (b[4] + grow * .5f)); b[5] = grow; V s = sky_of(b, 1, R); f w = l == 0 ? lit * .75f + see * .25f : see; spec = add(spec, mul(s, w * (.35f + .65f * k)));
      f nl = MAX(0, N.x * b[0] + N.y * b[1] + N.z * b[2]) * b[3] * b[4] * 1.1f * (l == 0 ? lit : open); wash = add(wash, v(b[6] * nl, b[7] * nl, b[8] * nl));
    }
    f g = 1 - N.z, g5 = g * g * g * g * g * (1 - a) * .6f, oo = open * open; V amb = v(key[4] * oo, key[5] * oo, key[6] * oo);
    c[0] = (spec.x + amb.x) * (m0.x + (1 - m0.x) * g5) * (1 - d) + (wash.x + amb.x) * dirt.x * (.25f + .75f * d) + (1 - open) * .05f * m0.x * m0.x * (1 - d) * (.4f + see);
    c[1] = (spec.y + amb.y) * (m0.y + (1 - m0.y) * g5) * (1 - d) + (wash.y + amb.y) * dirt.y * (.25f + .75f * d) + (1 - open) * .05f * m0.y * m0.y * (1 - d) * (.4f + see);
    c[2] = (spec.z + amb.z) * (m0.z + (1 - m0.z) * g5) * (1 - d) + (wash.z + amb.z) * dirt.z * (.25f + .75f * d) + (1 - open) * .05f * m0.z * m0.z * (1 - d) * (.4f + see);
  }
}
