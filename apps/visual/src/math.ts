// The little linear algebra the scenes need. Matrices are column-major.
export type V3 = readonly [number, number, number];
export type M4 = Float32Array;

export const add = (a: V3, b: V3): V3 => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
export const sub = (a: V3, b: V3): V3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
export const mul = (a: V3, k: number): V3 => [a[0] * k, a[1] * k, a[2] * k];
export const dot = (a: V3, b: V3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
export const cross = (a: V3, b: V3): V3 => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
export const unit = (a: V3): V3 => mul(a, 1 / (Math.hypot(a[0], a[1], a[2]) || 1));

export const clamp = (x: number, a = 0, b = 1): number => Math.min(b, Math.max(a, x));
export const mix = (a: number, b: number, t: number): number => a + (b - a) * t;
export const mix3 = (a: V3, b: V3, t: number): V3 => [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)];
/** Where t lies between a and b, 0 to 1. */
export const span = (t: number, a: number, b: number): number => clamp((t - a) / (b - a));
export const smooth = (x: number): number => { const t = clamp(x); return t * t * (3 - 2 * t); };
/** Slow start, slow end, with weight. */
export const heavy = (x: number): number => { const t = clamp(x); return t * t * t * (t * (6 * t - 15) + 10); };
export const outward = (x: number): number => 1 - (1 - clamp(x)) ** 3;
export const inward = (x: number): number => clamp(x) ** 3;

export const identity = (): M4 => new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
export function times(a: M4, b: M4): M4 {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) {
    let s = 0;
    for (let k = 0; k < 4; k++) s += a[k * 4 + r]! * b[c * 4 + k]!;
    o[c * 4 + r] = s;
  }
  return o;
}
export const chain = (...m: M4[]): M4 => m.reduce(times);
export const move = (x: number, y: number, z: number): M4 => new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1]);
export const scale = (s: number): M4 => new Float32Array([s, 0, 0, 0, 0, s, 0, 0, 0, 0, s, 0, 0, 0, 0, 1]);
export function turn(axis: V3, a: number): M4 {
  const [x, y, z] = unit(axis), c = Math.cos(a), s = Math.sin(a), k = 1 - c;
  return new Float32Array([x * x * k + c, y * x * k + z * s, z * x * k - y * s, 0, x * y * k - z * s, y * y * k + c, z * y * k + x * s, 0,
    x * z * k + y * s, y * z * k - x * s, z * z * k + c, 0, 0, 0, 0, 1]);
}
export const turnX = (a: number): M4 => turn([1, 0, 0], a);
export const turnY = (a: number): M4 => turn([0, 1, 0], a);
export const turnZ = (a: number): M4 => turn([0, 0, 1], a);
export const apply = (m: M4, p: V3): V3 => [
  m[0]! * p[0] + m[4]! * p[1] + m[8]! * p[2] + m[12]!,
  m[1]! * p[0] + m[5]! * p[1] + m[9]! * p[2] + m[13]!,
  m[2]! * p[0] + m[6]! * p[1] + m[10]! * p[2] + m[14]!];
/** Inverse of a matrix made of turns, moves and one even scale. */
export function undo(m: M4): M4 {
  const s2 = m[0]! ** 2 + m[1]! ** 2 + m[2]! ** 2, k = 1 / s2;
  const o = new Float32Array([m[0]! * k, m[4]! * k, m[8]! * k, 0, m[1]! * k, m[5]! * k, m[9]! * k, 0, m[2]! * k, m[6]! * k, m[10]! * k, 0, 0, 0, 0, 1]);
  const t = apply(o, [m[12]!, m[13]!, m[14]!]);
  o[12] = -t[0]; o[13] = -t[1]; o[14] = -t[2];
  return o;
}
export function lens(fov: number, aspect: number, near: number, far: number, shift: readonly [number, number]): M4 {
  const f = 1 / Math.tan(fov / 2), o = new Float32Array(16);
  o[0] = f / aspect; o[5] = f; o[8] = -shift[0]; o[9] = -shift[1];
  o[10] = (far + near) / (near - far); o[11] = -1; o[14] = 2 * far * near / (near - far);
  return o;
}
export function look(eye: V3, aim: V3, up: V3): M4 {
  const z = unit(sub(eye, aim)), x = unit(cross(up, z)), y = cross(z, x);
  return new Float32Array([x[0], y[0], z[0], 0, x[1], y[1], z[1], 0, x[2], y[2], z[2], 0, -dot(x, eye), -dot(y, eye), -dot(z, eye), 1]);
}
