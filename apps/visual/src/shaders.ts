// All shading. One idea: metal shows its surroundings, and here these are
// one key light (a rectangle that can move) and almost nothing else.
const HEAD = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
`;

/** Height of the relief in coin radii, from the 8-bit tile. */
export const RELIEF = { low: -36 / 800, span: 96 / 800 };
export const HALF = .062;      // half the coin's thickness
export const LIP = .983;       // where the struck face ends and the reeded edge begins

const LIGHT = `
uniform vec3 uEye;
uniform vec3 uCardAt[3], uCardU[3], uCardW[3], uCardI[3];
uniform vec2 uCardH[3];
uniform vec3 uAround;
uniform mat4 uDiscInv; uniform float uDiscOn;
uniform vec4 uRingAt; uniform vec3 uRingI;   // the measuring ring: centre and radius, light
const float PI = 3.14159265;
float E(float x) { return tanh(1.25 * x); }
float slit(float u, float h, float b) { return .5 * (E((h - u) / b) + E((h + u) / b)); }
/* What a mirror of roughness a at P sees of card i along R. */
float card(int i, vec3 P, vec3 R, float a) {
  vec3 n = cross(uCardU[i], uCardW[i]), d = uCardAt[i] - P;
  float rn = dot(R, n);
  if (abs(rn) < 1e-3) return 0.;
  float t = dot(d, n) / rn;
  if (t <= 0.) return 0.;
  vec3 q = R * t - d;
  float b = (a * 1.25 + .02) * t;
  return slit(dot(q, uCardU[i]), uCardH[i].x, b) * slit(dot(q, uCardW[i]), uCardH[i].y, b) * smoothstep(0., .2, abs(rn));
}
float lambert(int i, vec3 P, vec3 N) {
  vec3 d = uCardAt[i] - P; float l2 = dot(d, d); vec3 L = d / sqrt(l2);
  float area = 4. * uCardH[i].x * uCardH[i].y;
  return max(dot(N, L), 0.) * abs(dot(L, cross(uCardU[i], uCardW[i]))) * area / (PI * l2 + area);
}
/* Shadow of the coin on other things: is the way to the light blocked by its disc? */
float discShade(vec3 P, vec3 L) {
  if (uDiscOn < .5) return 1.;
  vec3 p = (uDiscInv * vec4(P, 1.)).xyz, l = mat3(uDiscInv) * L;
  float t = -p.z / (abs(l.z) < 1e-4 ? 1e-4 : l.z);
  if (t <= .0) return 1.;
  float r = length(p.xy + l.xy * t), b = .02 + .16 * t * length(l) * .5;
  return smoothstep(1. - b, 1. + b, r);
}
float hash(vec2 p) { p = fract(p * vec2(.1031, .1030)); p += dot(p, p.yx + 33.33); return fract((p.x + p.y) * p.x); }
float grain(vec2 p) {
  vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
vec2 grainSlope(vec2 p) { float a = grain(p); return vec2(grain(p + vec2(.6, 0)) - a, grain(p + vec2(0, .6)) - a); }
const vec3 BRONZE = vec3(.80, .535, .315), DEEP = vec3(.048, .031, .021), OXBLOOD = vec3(.150, .0085, .011);

struct Skin { vec3 f0; vec3 body; float rough; float open; float lit; float haze; };
/* open: how much of the sky a point sees; lit: how much of the key light. */
vec3 shine(vec3 P, vec3 N, vec3 V, Skin s, vec3 T, float comb) {
  float nv = clamp(dot(N, V), .02, 1.);
  vec3 F = s.f0 + (max(vec3(1. - s.rough), s.f0) - s.f0) * pow(1. - nv, 5.);
  vec3 nx = dFdx(N), ny = dFdy(N);
  float a = sqrt(min(pow(s.rough, 4.) + min(.55 * (dot(nx, nx) + dot(ny, ny)), .22), 1.));
  vec3 R = reflect(-V, N), c = vec3(0);
  for (int i = 0; i < 3; i++) {
    if (uCardI[i].r + uCardI[i].g + uCardI[i].b <= 0.) continue;
    /* worn bronze: a clear reflection inside a wide soft one */
    float m = i == 0 ? mix(card(i, P, R, a), card(i, P, R, a * 2.6 + .10), s.haze) : card(i, P, R, a + .06);
    if (comb > 0.) {
      /* struck metal: fine lines run outward and spread the light sideways */
      float w = card(i, P, reflect(-V, normalize(N + T * .16)), a) + card(i, P, reflect(-V, normalize(N - T * .16)), a)
              + card(i, P, reflect(-V, normalize(N + T * .34)), a) + card(i, P, reflect(-V, normalize(N - T * .34)), a);
      m = mix(m, (m + w) * .2, comb);
    }
    float k = i == 0 ? s.lit * discShade(P, normalize(uCardAt[i] - P)) : s.open;
    c += uCardI[i] * k * (F * m + s.body * lambert(i, P, N));
  }
  if (uRingI.r > 0.) {
    vec3 d = P - uRingAt.xyz; float l = length(d), w = (l - uRingAt.w);
    vec3 L = -d / max(l, 1e-3);
    float near = exp(-w * w * 90.) + .12 * exp(-w * w * 6.);
    c += uRingI * near * (F * (.25 + .75 * pow(clamp(dot(R, L) * .5 + .5, 0., 1.), 6.)) + s.body * (.3 + .7 * max(dot(N, L), 0.))) * s.open;
  }
  return c + uAround * (F * (.55 + .45 * R.y) + s.body) * s.open;
}
`;

const VERT = `
layout(location = 0) in vec3 aPos; layout(location = 1) in vec3 aNor; layout(location = 2) in vec2 aUv;
uniform mat4 uView; uniform mat4 uModel;
out vec3 vP; out vec3 vL; out vec3 vN; out vec2 vUv;
`;

// --- the coin ---------------------------------------------------------------
export const COIN_VERT = `${HEAD}${VERT}
uniform sampler2D uHigh; uniform float uStrike;
void main() {
  vec3 p = aPos;
  if (aNor.z > .5) p.z += (textureLod(uHigh, vec2(p.x * .5 + .5, .5 - p.y * .5), 0.).r * ${RELIEF.span} + ${RELIEF.low}) * uStrike * aUv.x;
  vL = p; vN = aNor; vUv = aUv;
  vec4 w = uModel * vec4(p, 1.); vP = w.xyz; gl_Position = uView * w;
}`;

export const COIN_FRAG = `${HEAD}${LIGHT}
in vec3 vP; in vec3 vL; in vec3 vN; in vec2 vUv; out vec4 o;
uniform mat4 uModel; uniform sampler2D uSkin, uHorA, uHorB; uniform float uStrike, uPart, uFine, uWarm, uSeat;
float away(vec4 a, vec4 b, vec2 d) {
  float h[8] = float[8](a.x, a.y, a.z, a.w, b.x, b.y, b.z, b.w);
  float t = mod(atan(d.y, d.x) / 6.2831853 * 8. + 8., 8.); int i = int(t); float f = t - float(i);
  float v = mix(h[i & 7], h[(i + 1) & 7], f);
  return v / max(1. - v, .02) * uStrike;
}
/* The plain side: 369 marks, seven seats, and a square halved again and again. */
float box(vec2 p, vec2 b) { vec2 d = abs(p) - b; return length(max(d, 0.)) + min(max(d.x, d.y), 0.); }
float line(float d, float w, float b) { return 1. - smoothstep(w - b, w + b, abs(d)); }
float back(vec2 p, float b) {
  float r = length(p), a = atan(p.x, p.y), h = 0.;
  h += .016 * smoothstep(.945 - b, .945 + b, r);
  float n = a / 6.2831853 * 369., f = (fract(n) - .5) / 369. * 6.2831853 * r;
  h += .008 * line(f, .0032, max(b, .0012)) * smoothstep(.862 - b, .862 + b, r) * (1. - smoothstep(.918 - b, .918 + b, r));
  h += .006 * line(r - .825, .0035, b);
  for (int i = 0; i < 7; i++) { float t = float(i) / 7. * 6.2831853; h += .013 * (1. - smoothstep(.026 - b, .026 + b, length(p - .69 * vec2(sin(t), cos(t))))); }
  vec2 q = p; float s = .34;
  h -= .010 * (1. - smoothstep(-b, b, box(q, vec2(s))));
  h += .010 * line(box(q, vec2(s)), .006, b);
  float in0 = 1. - smoothstep(-b, b, box(q, vec2(s)));
  vec2 lo = vec2(-s), hi = vec2(s);
  for (int i = 0; i < 7; i++) {
    vec2 m = (lo + hi) * .5;
    float inside = step(lo.x, q.x) * step(q.x, hi.x) * step(lo.y, q.y) * step(q.y, hi.y);
    if ((i & 1) == 0) { h += .0075 * line(q.x - m.x, .004, b) * inside; lo.x = m.x; } else { h += .0075 * line(q.y - m.y, .004, b) * inside; lo.y = m.y; }
  }
  float core = step(lo.x, q.x) * step(lo.y, q.y) * in0;
  return h + .011 * core;
}
void main() {
  vec3 V = normalize(uEye - vP); mat3 M = mat3(uModel); float sc = length(M[0]); M /= sc;
  vec2 p = vL.xy; float r = length(p);
  vec3 n; Skin s; s.haze = .55; float comb = 0.; vec2 out2 = p / max(r, 1e-3); vec3 T = M * vec3(-out2.y, out2.x, 0.);
  float px = max(length(dFdx(p)), length(dFdy(p)));
  if (uPart < .5) {
    vec2 uv = vec2(p.x * .5 + .5, .5 - p.y * .5);
    vec4 k = texture(uSkin, uv);
    vec2 sl = (k.xy * 2. - 1.) * uStrike;
    float pat = mix(.60, k.z, uStrike), en = k.w * smoothstep(.1, .6, uStrike);
    float flatness = smoothstep(.30, .02, length(sl)) * (1. - en);
    float rim = smoothstep(.945, .955, r);
    /* tool marks: sand from the mould, a turned rim */
    float g1 = uFine * (1. - smoothstep(.0012, .004, px)), g2 = uFine * (1. - smoothstep(.0004, .0014, px));
    vec2 g = grainSlope(p * 210.) * .16 * g1 + grainSlope(p * 640. + 7.) * .20 * g2;
    g *= mix(1., .35, rim) * (1. - .8 * en);
    float lathe = (hash(vec2(floor(r * 1500.), 3.)) - .5) * .10 * g2 * max(rim, 1. - smoothstep(.0, .35, uStrike));
    n = normalize(vec3(sl + g + out2 * lathe, sqrt(max(1. - dot(sl, sl), .04))));
    float pol = smoothstep(.12, .86, pat);
    s.f0 = mix(DEEP, BRONZE, pol * (.42 + .58 * pol)); s.body = DEEP * (1. - .7 * pol);
    s.rough = mix(.64, .37, pol) + .06 * (grain(p * 34.) - .5);
    float cup = en * (1. - smoothstep(.35, .75, pat));
    s.f0 = mix(s.f0, vec3(.045), cup); s.body = mix(s.body, OXBLOOD * 3.2, cup); s.rough = mix(s.rough, .22, cup); s.haze = mix(.55, .2, cup);
    vec4 ha = texture(uHorA, uv), hb = texture(uHorB, uv);
    vec3 L = transpose(M) * normalize(uCardAt[0] - vP), R = transpose(M) * reflect(-V, M * n);
    float lh = max(length(L.xy), 1e-3), rh = max(length(R.xy), 1e-3);
    s.lit = smoothstep(-.10, .16, L.z / lh - away(ha, hb, L.xy)) * smoothstep(-.35, .12, R.z / rh - away(ha, hb, R.xy));
    s.open = mix(1., 1. - .8 * dot(ha + hb, vec4(.125)) * 1.6, uStrike); s.open *= s.open;
    float empty = mix(1., smoothstep(.015, .10, k.z), uStrike); s.f0 *= empty; s.body *= empty;
    comb = .85 * flatness * (1. - .5 * en);
  } else if (uPart < 1.5) {
    float b = max(px * .9, .0010), e = max(px * .7, .0010);
    float h0 = back(p, b); vec2 sl = -vec2(back(p + vec2(e, 0.), b) - h0, back(p + vec2(0., e), b) - h0) / e;
    float g1 = uFine * (1. - smoothstep(.0012, .004, px)), g2 = uFine * (1. - smoothstep(.0004, .0014, px));
    float lathe = (hash(vec2(floor(r * 1300.), 5.)) - .5) * .10 * g2;
    sl = clamp(sl, -1.2, 1.2) + grainSlope(p * 300.) * .10 * g1 + out2 * lathe;
    n = normalize(vec3(sl, 1.)); n.z = -n.z;
    float pol = clamp(.62 + h0 * 26., .12, 1.);
    s.f0 = mix(DEEP, BRONZE, pol * pol); s.body = DEEP * .3 * (1. - pol); s.rough = mix(.5, .28, pol);
    s.open = .9; s.lit = smoothstep(-.05, .2, dot(transpose(M) * normalize(uCardAt[0] - vP), vec3(0, 0, -1)));
    comb = .9 * smoothstep(.3, .02, length(sl));
  } else {
    n = normalize(vN);
    float g1 = uFine * (1. - smoothstep(.0012, .004, max(px, length(fwidth(vL.z)))));
    n = normalize(n + vec3(grainSlope(vec2(atan(p.x, p.y) * 160., vL.z * 260.)), 0.).xzy * .10 * g1);
    float pol = vUv.y * (.82 + .18 * grain(vec2(atan(p.x, p.y) * 9., vL.z * 40.)));
    s.f0 = mix(DEEP, BRONZE, pol); s.body = DEEP * .3; s.rough = mix(.5, .27, pol); s.open = .25 + .75 * vUv.y; s.lit = .2 + .8 * vUv.y;
  }
  vec3 N = normalize(M * n);
  vec3 c = shine(vP, N, V, s, T, comb);
  o = vec4(c + uWarm * vec3(1., .42, .12) * (.2 + .8 * s.open), 1.);
}`;

// --- a plate with engraved or raised writing --------------------------------
export const PLATE_VERT = `${HEAD}${VERT}
void main() { vL = aPos; vN = aNor; vUv = aUv; vec4 w = uModel * vec4(aPos, 1.); vP = w.xyz; gl_Position = uView * w; }`;
export const PLATE_FRAG = `${HEAD}${LIGHT}
in vec3 vP; in vec3 vL; in vec3 vN; in vec2 vUv; out vec4 o;
uniform mat4 uModel; uniform sampler2D uText; uniform vec2 uSize; uniform float uDepth, uFine, uPolish, uFade;
void main() {
  vec3 V = normalize(uEye - vP); mat3 M = mat3(uModel); M /= length(M[0]);
  vec2 p = vUv * uSize; float px = max(length(dFdx(p)), length(dFdy(p)));
  vec2 tex = vec2(textureSize(uText, 0)), e = 1.2 / tex;
  float lod = max(log2(px / uSize.x * tex.x), .6);
  float h = textureLod(uText, vUv, lod).r;
  vec2 sl = vec2(textureLod(uText, vUv - vec2(e.x, 0), lod).r - textureLod(uText, vUv + vec2(e.x, 0), lod).r,
                 textureLod(uText, vUv + vec2(0, e.y), lod).r - textureLod(uText, vUv - vec2(0, e.y), lod).r) * uDepth;
  float g1 = uFine * (1. - smoothstep(.0014, .005, px));
  float brush = (grain(vec2(p.x * 9., p.y * 420.)) - .5) * .05 * uFine * (1. - smoothstep(.0012, .004, px));
  sl += grainSlope(p * 190.) * .13 * g1 + vec2(0., brush);
  vec3 n = normalize(vec3(sl, 1.));
  if (vN.z < .5) n = vN;
  float up = uDepth > 0. ? h : 1. - h;
  float pol = mix(mix(.18, .55, uPolish), 1., up);
  Skin s; s.haze = .55; s.f0 = mix(DEEP, BRONZE, pol * pol); s.body = DEEP * .4 * (1. - pol); s.rough = mix(.55, .3, pol); s.open = mix(.6, 1., up); s.lit = 1.;
  vec3 N = normalize(M * n);
  o = vec4(shine(vP, N, V, s, M * vec3(0, 1, 0), 0.) * uFade, 1.);
}`;

// --- a leaf: one payment in the note's past ----------------------------------
export const LEAF_FRAG = `${HEAD}${LIGHT}
in vec3 vP; in vec3 vL; in vec3 vN; in vec2 vUv; out vec4 o;
uniform mat4 uModel; uniform float uNo, uFine, uWarm;
float rule(float d, float w, float b) { return 1. - smoothstep(w - b, w + b, abs(d)); }
/* engine-turned lines as on a banknote, different for every payment */
float leaf(vec2 p, float b) {
  vec2 q = abs(p); float e = max(q.x, q.y), h = .012 * rule(e - .455, .004, b) + .008 * rule(e - .435, .0018, b);
  float a = atan(p.y, p.x), r = length(p), n = 5. + mod(uNo * 3., 7.), k = .5 + .5 * hash(vec2(uNo, 4.));
  float f = r * 26. + (1.4 + k) * cos(n * a + uNo) + .8 * cos((n + 4.) * a - uNo * 2.);
  float g = r * 26. - (1.4 + k) * cos(n * a - uNo) - .8 * cos((n + 3.) * a + uNo);
  float in0 = 1. - smoothstep(.375 - b, .375 + b, r), w = b * 26., thin = 1. - smoothstep(.12, .5, w);
  h += .0045 * in0 * thin * max(rule(abs(fract(f * .5) - .5) - .25, .055, w * .6), rule(abs(fract(g * .5) - .5) - .25, .055, w * .6));
  h += .010 * rule(r - .392, .004, b);
  /* seven seats, the five that signed stand high */
  for (int i = 0; i < 7; i++) { vec2 c = vec2((float(i) - 3.) * .034, -.418); float on = mod(float(i) * 3. + uNo, 7.) < 5. ? 1. : .25; h += .010 * on * (1. - smoothstep(.0085 - b, .0085 + b, length(p - c))); }
  return h;
}
void main() {
  vec3 V = normalize(uEye - vP); mat3 M = mat3(uModel); float sc = length(M[0]); M /= sc;
  vec2 p = vUv - .5; float px = max(length(dFdx(p)), length(dFdy(p)));
  vec3 n = vN; Skin s; s.haze = .5; float pol = .55, front = step(.5, abs(vN.z));
  if (front > .5) {
    float b = max(px * .9, .0012), e = b, h = leaf(p, b);
    vec2 sl = -vec2(leaf(p + vec2(e, 0), b) - h, leaf(p + vec2(0, e), b) - h) / e * .8;
    sl += grainSlope(p * 150. + uNo) * .10 * uFine * (1. - smoothstep(.0014, .005, px));
    sl += vec2(cos(p.x * 5. + uNo), cos(p.y * 4. - uNo)) * .025;
    sl = clamp(sl, -1., 1.);
    n = normalize(vec3(sl.x * sign(vN.z), -sl.y, sign(vN.z)));
    pol = clamp(.50 + h * 34., 0., 1.);
  }
  s.f0 = mix(DEEP, BRONZE, pol * pol); s.body = DEEP * .4 * (1. - pol); s.rough = mix(.52, .32, pol); s.open = 1.; s.lit = 1.;
  vec3 N = normalize(M * n);
  o = vec4(shine(vP, N, V, s, M * vec3(0, 1, 0), 0.) + uWarm * vec3(1., .42, .12), 1.);
}`;

// --- phone, floor, sieve, lamp ------------------------------------------------
export const THING_FRAG = `${HEAD}${LIGHT}
in vec3 vP; in vec3 vL; in vec3 vN; in vec2 vUv; out vec4 o;
uniform mat4 uModel; uniform float uWhat, uFine, uFade; uniform sampler2D uText; uniform vec3 uGlow;
void main() {
  vec3 V = normalize(uEye - vP); mat3 M = mat3(uModel); M /= length(M[0]); vec3 n = normalize(vN), N; Skin s;
  s.haze = .3; s.open = 1.; s.lit = 1.; s.body = vec3(0);
  if (uWhat < .5) {                                 /* phone: black glass in a dark metal frame */
    float glass = step(.9, vN.z) * (1. - vUv.x);
    s.f0 = mix(vec3(.30, .27, .24), vec3(.05), glass); s.rough = mix(.34, .10, glass);
    N = normalize(M * n);
    vec3 c = shine(vP, N, V, s, M[0], 0.);
    o = vec4(c + uGlow * glass * exp(-dot(vL.xy, vL.xy) * 26.), 1.);
  } else if (uWhat < 1.5) {                         /* floor */
    vec2 p = vL.xy * length(uModel[0]);
    float d = length(vL.xy), px = max(length(dFdx(p)), length(dFdy(p))), g = 1. - smoothstep(.002, .02, px);
    vec2 sl = grainSlope(p * 46.) * .10 * g + grainSlope(p * 9.) * .05;
    N = normalize(M * normalize(vec3(sl, 1.)));
    s.f0 = vec3(.10, .085, .07) * (.75 + .5 * grain(p * 5.)); s.body = vec3(.030, .026, .022); s.rough = .50; s.haze = .6;
    o = vec4(shine(vP, N, V, s, M[0], 0.) * uFade * (1. - smoothstep(.35, 1., d * 2.)), 1.);
  } else {                                          /* sieve: a coin pierced by one share of a secret */
    vec2 p = vL.xy, u = p * .5 + .5; float n0 = float(textureSize(uText, 0).x);
    vec2 g = u * n0, i = floor(g), f = (g - i - .5) / n0 * 2.;
    float on = texelFetch(uText, ivec2(i.x, n0 - 1. - i.y), 0).r, R = .80 / n0, d = length(f), px = max(fwidth(p.x), fwidth(p.y)), r = length(p);
    float in0 = 1. - smoothstep(.862, .864, r);
    float hole = on * in0 * (1. - smoothstep(R - px * .6, R + px * .6, d));
    float bevel = on * in0 * smoothstep(R * 1.35, R, d);
    n.xy += -normalize(f + 1e-5) * bevel * .7 + normalize(p + 1e-5) * (smoothstep(.885, .872, r) * smoothstep(.858, .87, r) - smoothstep(.96, .975, r)) * .8 + grainSlope(p * 180.) * .12 * uFine;
    N = normalize(M * normalize(n));
    s.f0 = BRONZE * .8; s.rough = .36; s.haze = .5;
    o = vec4(shine(vP, N, V, s, M * vec3(-p.y, p.x, 0.) / max(r, .01), .6 * (1. - bevel)), 1. - hole);
  }
}`;
export const LAMP_VERT = `${HEAD}uniform mat4 uView; uniform vec3 uAt, uRight, uUp; uniform float uSize; out vec2 vQ;
void main() { vec2 q = vec2((gl_VertexID & 1) * 2 - 1, (gl_VertexID & 2) - 1); vQ = q; gl_Position = uView * vec4(uAt + (uRight * q.x + uUp * q.y) * uSize, 1.); }`;
export const LAMP_FRAG = `${HEAD}in vec2 vQ; out vec4 o; uniform vec3 uI; uniform float uWide;
void main() { float r = length(vQ); float c = uWide > .5 ? exp(-r * r * 3.2) * (1. - smoothstep(.8, 1., r)) : smoothstep(.12, .07, r) + (.05 * exp(-r * r * 16.) + .012 * exp(-abs(vQ.y) * 90.) * exp(-vQ.x * vQ.x * 7.)) * (1. - smoothstep(.8, 1., r)); o = vec4(uI * c, 1.); }`;

// --- preparing the relief on the graphics card, once -------------------------
export const FLAT_VERT = `${HEAD}out vec2 vUv; void main() { vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); vUv = p; gl_Position = vec4(p * 2. - 1., 0., 1.); }`;
/** Grey tiles become one texture: slope x, slope y, patina, enamel. */
export const PACK_FRAG = `${HEAD}in vec2 vUv; out vec4 o; uniform sampler2D uRelief, uMatter;
float tile(sampler2D t, float i, float n, vec2 u) { float h = .5 * n / float(textureSize(t, 0).y); return textureLod(t, vec2(u.x, (i + clamp(u.y, h, 1. - h)) / n), 0.).r; }
void main() { vec2 u = vUv; o = vec4(tile(uRelief, 0., 2., u), tile(uRelief, 1., 2., u), tile(uMatter, 1., 3., u), tile(uMatter, 2., 3., u)); }`;
/** Height, softened so that 256 steps become a surface. */
export const HIGH_FRAG = `${HEAD}in vec2 vUv; out vec4 o; uniform sampler2D uMatter;
void main() { float s = 0., w = 0.; vec2 t = vec2(1. / float(textureSize(uMatter, 0).x));
  for (int y = -2; y <= 2; y++) for (int x = -2; x <= 2; x++) { float k = exp(-float(x * x + y * y) * .32); vec2 u = clamp(vUv + vec2(x, y) * t, t, 1. - t); s += k * textureLod(uMatter, vec2(u.x, u.y / 3.), 0.).r; w += k; }
  o = vec4(s / w, 0., 0., 1.); }`;
/** For eight directions, how high the neighbours stand: real shadows later for two look-ups. */
export const HORIZON_FRAG = `${HEAD}in vec2 vUv; layout(location = 0) out vec4 a; layout(location = 1) out vec4 b; uniform sampler2D uHigh;
void main() { float h0 = textureLod(uHigh, vUv, 0.).r, v[8];
  for (int i = 0; i < 8; i++) { float t = float(i) / 8. * 6.2831853; vec2 d = vec2(cos(t), -sin(t)); float m = 0.;
    for (int k = 0; k < 20; k++) { float s = .0022 * pow(1.23, float(k)); float h = textureLod(uHigh, vUv + d * s * .5, 0.).r; m = max(m, (h - h0) * ${RELIEF.span} / s); }
    v[i] = m / (1. + m); }
  a = vec4(v[0], v[1], v[2], v[3]); b = vec4(v[4], v[5], v[6], v[7]); }`;

// --- the picture as a whole --------------------------------------------------
export const DOWN_FRAG = `${HEAD}in vec2 vUv; out vec4 o; uniform sampler2D uTex; uniform float uFirst;
void main() { vec2 t = .5 / vec2(textureSize(uTex, 0)); vec3 c = vec3(0);
  for (int i = 0; i < 4; i++) { vec2 d = vec2((i & 1) * 2 - 1, (i & 2) - 1) * t * 1.6; vec3 s = min(textureLod(uTex, vUv + d, 0.).rgb, vec3(24.)); if (uFirst > .5) { float l = max(s.r, max(s.g, s.b)); s *= smoothstep(.55, 1.8, l); } c += s; }
  o = vec4(c * .25, 1.); }`;
export const UP_FRAG = `${HEAD}in vec2 vUv; out vec4 o; uniform sampler2D uTex;
void main() { vec2 t = 1. / vec2(textureSize(uTex, 0)); vec3 c = 4. * textureLod(uTex, vUv, 0.).rgb;
  c += 2. * (textureLod(uTex, vUv + vec2(t.x, 0), 0.).rgb + textureLod(uTex, vUv - vec2(t.x, 0), 0.).rgb + textureLod(uTex, vUv + vec2(0, t.y), 0.).rgb + textureLod(uTex, vUv - vec2(0, t.y), 0.).rgb);
  c += textureLod(uTex, vUv + t, 0.).rgb + textureLod(uTex, vUv - t, 0.).rgb + textureLod(uTex, vUv + vec2(t.x, -t.y), 0.).rgb + textureLod(uTex, vUv - vec2(t.x, -t.y), 0.).rgb;
  o = vec4(c / 16., 1.); }`;
export const FINAL_FRAG = `${HEAD}in vec2 vUv; out vec4 o; uniform sampler2D uTex, uGlow; uniform float uExpose, uGlowK, uSeed;
float hash(vec2 p) { p = fract(p * vec2(.1031, .1030) + uSeed); p += dot(p, p.yx + 33.33); return fract((p.x + p.y) * p.x); }
void main() { vec3 c = textureLod(uTex, vUv, 0.).rgb + textureLod(uGlow, vUv, 0.).rgb * uGlowK; c *= uExpose;
  c = c * (2.51 * c + .03) / (c * (2.43 * c + .59) + .14);
  c = pow(clamp(c, 0., 1.), vec3(1. / 2.2));
  float l = max(c.r, max(c.g, c.b));
  float g = hash(gl_FragCoord.xy) + hash(gl_FragCoord.xy + 17.) - 1.;
  c += g * (1.1 / 255. + .010 * smoothstep(.02, .3, l));
  o = vec4(l < .0022 ? vec3(0) : c, 1.); }`;
