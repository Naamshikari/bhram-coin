import { HALF, LIP } from "./shaders.ts";
export interface Mesh { data: Float32Array; index: Uint32Array }   // position 3, normal 3, two values

export const REEDS = 240;
/** Everything on the face that does not move; in the shader the relief lifts it. */
export function face(rings: number, spokes: number): Mesh {
  const data: number[] = [], index: number[] = [];
  for (let i = 0; i <= rings; i++) for (let k = 0; k <= spokes; k++) {
    const r = LIP * (i / rings) ** .8, a = k / spokes * 2 * Math.PI;
    data.push(r * Math.cos(a), r * Math.sin(a), HALF, 0, 0, 1, 1, 0);
  }
  grid(index, rings, spokes);
  return pack(data, index);
}
/** One turning ring. The first value is the way round, with the clock, from the top. */
export function band(inside: number, outside: number, rows: number, spokes: number): Mesh {
  const data: number[] = [], index: number[] = [];
  for (let i = 0; i <= rows; i++) for (let k = 0; k <= spokes; k++) {
    const r = inside + (outside - inside) * i / rows, u = 1 - k / spokes, a = Math.PI / 2 - u * 2 * Math.PI;
    data.push(r * Math.cos(a), r * Math.sin(a), HALF, 0, 0, 1, u, 0);
  }
  grid(index, rows, spokes);
  return pack(data, index);
}
/** The dark bed the rings turn in. */
export function bed(inside: number, outside: number, spokes: number): Mesh {
  const data: number[] = [], index: number[] = [];
  for (const r of [inside, outside]) for (let k = 0; k <= spokes; k++) { const a = k / spokes * 2 * Math.PI; data.push(r * Math.cos(a), r * Math.sin(a), HALF - .034, 0, 0, 1, 0, 0); }
  grid(index, 1, spokes);
  return pack(data, index);
}
/** The plain side. */
export function under(spokes: number): Mesh {
  const data: number[] = [0, 0, -HALF, 0, 0, -1, 0, 0], index: number[] = [];
  for (let k = 0; k <= spokes; k++) { const a = k / spokes * 2 * Math.PI; data.push(LIP * Math.cos(a), LIP * Math.sin(a), -HALF, 0, 0, -1, 0, 0); if (k) index.push(0, k + 1, k); }
  return pack(data, index);
}
/** The reeded edge. The second value says how exposed a point is. */
export function edge(perReed: number): Mesh {
  const data: number[] = [], index: number[] = [], n = REEDS * perReed, deep = .0125;
  // z, distance inward, how much of the reed is cut there, normal tilt
  const rows: [number, number, number, number][] = [[HALF + .006, 1 - LIP, 0, .96], [HALF - .003, .006, .25, .62], [HALF - .010, 0, 1, .18], [0, 0, 1, 0], [-HALF + .010, 0, 1, -.18], [-HALF + .003, .006, .25, -.62], [-HALF, 1 - LIP, 0, -.96]];
  for (const [z, inset, cut, tilt] of rows) for (let k = 0; k <= n; k++) {
    const t = k / perReed * 2 * Math.PI, a = k / n * 2 * Math.PI;
    // rounded ridges with narrow valleys
    const c = .5 + .5 * Math.cos(t), wave = c ** .55, slope = c > .001 ? .55 * c ** -.45 * -.5 * Math.sin(t) : 0;
    const r = 1 - inset - deep * cut * (1 - wave), side = clampSlope(-deep * cut * slope * REEDS / r), flat = Math.sqrt(1 - tilt * tilt), l = Math.hypot(1, side);
    const nx = (Math.cos(a) - -Math.sin(a) * -side) / l, ny = (Math.sin(a) - Math.cos(a) * -side) / l;
    data.push(r * Math.cos(a), r * Math.sin(a), z, nx * flat, ny * flat, tilt, 0, 1 - .85 * cut * (1 - wave));
  }
  const w = n + 1;
  for (let i = 0; i < rows.length - 1; i++) for (let k = 0; k < n; k++) { const a = i * w + k, b = a + w; index.push(a, b, a + 1, a + 1, b, b + 1); }
  return pack(data, index);
}
const clampSlope = (x: number): number => Math.max(-3, Math.min(3, x));
/** A plate in the plane z = 0 with a little thickness; the values are 0 to 1 across it, from the top left. */
export function plate(w: number, h: number, thick: number, both = false): Mesh {
  const data: number[] = [], index: number[] = [], x = w / 2, y = h / 2;
  const quad = (p: number[][], n: number[], uv: number[][]): void => { const b = data.length / 8; p.forEach((q, i) => data.push(...q, ...n, ...uv[i]!)); index.push(b, b + 1, b + 2, b, b + 2, b + 3); };
  const full = [[0, 1], [1, 1], [1, 0], [0, 0]], none = [[0, 0], [0, 0], [0, 0], [0, 0]];
  quad([[-x, -y, 0], [x, -y, 0], [x, y, 0], [-x, y, 0]], [0, 0, 1], full);
  quad([[x, -y, -thick], [-x, -y, -thick], [-x, y, -thick], [x, y, -thick]], [0, 0, -1], both ? [[1, 1], [0, 1], [0, 0], [1, 0]] : none);
  quad([[-x, -y, -thick], [x, -y, -thick], [x, -y, 0], [-x, -y, 0]], [0, -1, 0], none);
  quad([[x, y, -thick], [-x, y, -thick], [-x, y, 0], [x, y, 0]], [0, 1, 0], none);
  quad([[x, -y, -thick], [x, y, -thick], [x, y, 0], [x, -y, 0]], [1, 0, 0], none);
  quad([[-x, y, -thick], [-x, -y, -thick], [-x, -y, 0], [-x, y, 0]], [-1, 0, 0], none);
  return pack(data, index);
}
/** Unit disc with a rim, for the pierced copies. */
export function wheel(spokes: number, thick: number): Mesh {
  const data: number[] = [0, 0, 0, 0, 0, 1, 0, 0], index: number[] = [], n = spokes + 1;
  for (let k = 0; k <= spokes; k++) { const a = k / spokes * 2 * Math.PI; data.push(Math.cos(a), Math.sin(a), 0, 0, 0, 1, 0, 0); if (k) index.push(0, k, k + 1); }
  for (let k = 0; k <= spokes; k++) { const a = k / spokes * 2 * Math.PI, c = Math.cos(a), s = Math.sin(a); data.push(c, s, 0, c, s, 0, 0, 0, c, s, -thick, c, s, 0, 0, 0); const b = 1 + n + k * 2; if (k < spokes) index.push(b, b + 1, b + 2, b + 2, b + 1, b + 3); }
  return pack(data, index);
}
/** A flat body with round corners: the phone. The first value is 1 on the frame. */
export function slab(w: number, h: number, thick: number, radius: number): Mesh {
  const line: [number, number, number, number][] = [], steps = 10;
  for (const [cx, cy, from] of [[w / 2 - radius, h / 2 - radius, 0], [-w / 2 + radius, h / 2 - radius, 1], [-w / 2 + radius, -h / 2 + radius, 2], [w / 2 - radius, -h / 2 + radius, 3]] as const)
    for (let i = 0; i <= steps; i++) { const a = (from + i / steps) * Math.PI / 2; line.push([cx + radius * Math.cos(a), cy + radius * Math.sin(a), Math.cos(a), Math.sin(a)]); }
  const data: number[] = [], index: number[] = [], n = line.length, b = .018;
  // glass, bevel, side, bevel, back: distance inward, height, normal, frame or not
  const rows: [number, number, number, number, number][] = [[b * 1.4, 0, 0, 1, 0], [b * 1.4, 0, 0, 1, 1], [b, .001, .5, .86, 1], [0, -b, 1, .1, 1], [0, -thick + b, 1, -.1, 1], [b, -thick, .5, -.86, 1], [b, -thick, 0, -1, 1]];
  for (const [inset, z, side, up, frame] of rows) for (const [x, y, nx, ny] of line) data.push(x - nx * inset, y - ny * inset, z, nx * side, ny * side, up, frame, 0);
  for (let r = 0; r < rows.length - 1; r++) for (let k = 0; k < n; k++) { const a0 = r * n + k, a1 = r * n + (k + 1) % n; index.push(a0, a0 + n, a1, a1, a0 + n, a1 + n); }
  for (const [r, flip] of [[0, false], [rows.length - 1, true]] as const) for (let k = 1; k < n - 1; k++) { const o = r * n; index.push(o, o + (flip ? k + 1 : k), o + (flip ? k : k + 1)); }
  return pack(data, index);
}
function grid(index: number[], rows: number, cols: number): void {
  const w = cols + 1;
  for (let i = 0; i < rows; i++) for (let k = 0; k < cols; k++) { const a = i * w + k, b = a + w; index.push(a, b, a + 1, a + 1, b, b + 1); }
}
const pack = (d: number[], i: number[]): Mesh => ({ data: new Float32Array(d), index: new Uint32Array(i) });
