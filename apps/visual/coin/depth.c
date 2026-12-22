/* Looks at triangles straight from the front: height and kind of the nearest surface.
   depth <triangles> <out> <size> <scale> <lift>; ten floats a triangle: three corners (x, y, height) and the kind. */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
int main(int argc, char **argv) {
  if (argc != 6) return 2;
  int n = atoi(argv[3]); float s = atof(argv[4]), up = atof(argv[5]), k = n / 2.0f, t[10];
  float *z = calloc((size_t)n * n, 4), *id = calloc((size_t)n * n, 4); FILE *f = fopen(argv[1], "rb");
  if (!z || !id || !f) return 1;
  while (fread(t, 4, 10, f) == 10) {
    float x[3], y[3];
    for (int i = 0; i < 3; i++) { x[i] = k + t[i * 3] * s * k - .5f; y[i] = k - (t[i * 3 + 1] * s + up) * k - .5f; }
    float a = (x[1] - x[0]) * (y[2] - y[0]) - (x[2] - x[0]) * (y[1] - y[0]);
    if (fabsf(a) < 1e-9f) continue;
    int x0 = fmaxf(0, ceilf(fminf(x[0], fminf(x[1], x[2])))), x1 = fminf(n - 1, floorf(fmaxf(x[0], fmaxf(x[1], x[2]))));
    int y0 = fmaxf(0, ceilf(fminf(y[0], fminf(y[1], y[2])))), y1 = fminf(n - 1, floorf(fmaxf(y[0], fmaxf(y[1], y[2]))));
    for (int j = y0; j <= y1; j++) for (int i = x0; i <= x1; i++) {
      float u = ((x[1] - i) * (y[2] - j) - (x[2] - i) * (y[1] - j)) / a, v = ((x[2] - i) * (y[0] - j) - (x[0] - i) * (y[2] - j)) / a, w = 1 - u - v;
      if (u < -1e-5f || v < -1e-5f || w < -1e-5f) continue;
      float h = (u * t[2] + v * t[5] + w * t[8]) * s; size_t q = (size_t)j * n + i;
      if (h > z[q]) { z[q] = h; id[q] = t[9]; }
    }
  }
  fclose(f); f = fopen(argv[2], "wb"); fwrite(z, 4, (size_t)n * n, f); fwrite(id, 4, (size_t)n * n, f); fclose(f); return 0;
}
