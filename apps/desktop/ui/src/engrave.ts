// The engraver: fine line work drawn from the app's own values.
// Nothing here invents a number. A drawing either writes an amount, belongs
// to one address, or measures something the app was told.
import { s } from "./dom.ts";

const TAU = Math.PI * 2;
const f = (n: number): string => n.toFixed(2);

/** A closed or open curve through points given by an angle or a position. */
function curve(n: number, at: (i: number) => [number, number], close: boolean): string {
  let d = "";
  for (let i = 0; i <= n; i++) { const [x, y] = at(i); d += `${i ? "L" : "M"}${f(x)} ${f(y)}`; }
  return close ? `${d}Z` : d;
}

/** Interlaced waves on a circle, as cut by a rose engine. */
export function ringBand(c: number, inner: number, outer: number, waves: number, strands: number): string {
  const mid = (inner + outer) / 2, amp = (outer - inner) / 2, n = waves * 10;
  let d = "";
  for (let k = 0; k < strands; k++) d += curve(n, (i) => {
    const a = (i / n) * TAU, r = mid + amp * Math.sin(waves * a + (k / strands) * TAU);
    return [c + r * Math.cos(a), c + r * Math.sin(a)];
  }, true);
  return d;
}

/** The same waves on a straight line. */
export function strip(x0: number, x1: number, y: number, amp: number, period: number, strands: number): string {
  const n = Math.max(2, Math.round(((x1 - x0) / period) * 12));
  let d = "";
  for (let k = 0; k < strands; k++) d += curve(n, (i) => {
    const x = x0 + ((x1 - x0) * i) / n;
    return [x, y + amp * Math.sin((x / period) * TAU + (k / strands) * TAU)];
  }, false);
  return d;
}

/* ---- numbers, as they were cut into walls ---- */

/** Width in a box 24 high, and the outline. One sign for each power of ten:
 * stroke, heel bone, coil of rope, lotus, finger, tadpole, the god Heh. */
const coil = curve(54, (i) => { const a = (i / 54) * TAU * 2.35 - 0.5, r = 1.2 + 7.6 * (i / 54); return [10 + r * Math.cos(a), 10.5 + r * Math.sin(a)]; }, false);
const TENS: [number, string][] = [
  [7, "M2 2h3v20H2z"],
  [20, "M2 22V11a8 8 0 0 1 16 0v11h-3.600V11a4.400 4.400 0 0 0-8.800 0v11z"],
  [20, `${coil}C2 18 6 21 14 22`],
  [22, "M11 22v-9M6 22h10M11 13C7 12 4 8.500 2.500 3 6.500 4 9.500 7 11 13ZM11 13c4-1 7-4.500 8.500-10C15.500 4 12.500 7 11 13ZM11 13C8.600 9 8.600 5 11 2c2.400 3 2.400 7 0 11Z"],
  [15, "M4 22V10c0-5 3-8 8-8 1 2.500-.5 4-2.200 5C8.300 8 8 9.500 8 12v10zM11.700 2.300 9.500 5"],
  [24, "M21 7.500a5 5 0 1 0-9.300 2.600C8 11 4.500 14 2 20c4-3 8-4.200 11.500-4.600 4.500-.5 7.500-3.400 7.500-7.900ZM13.500 15.400 15 21"],
  [22, "M11 8.500a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM3 3v6.500c0 2 3 2.500 8 2.500s8-.5 8-2.500V3M11 12v6M11 18c-4 0-6 1.500-6 4h12c0-2.500-2-4-6-4Z"],
];

/** A whole number in Egyptian numerals. null when it needs a sign that
 * never existed (ten million and up). `whole` may carry commas. */
export function numerals(whole: string, inRow = 4): SVGElement | null {
  const digits = whole.replaceAll(",", "");
  if (!/^\d{1,7}$/.test(digits) || /^0+$/.test(digits)) return null;
  const marks: SVGElement[] = [];
  let x = 0;
  [...digits].forEach((d, i) => {
    const n = Number(d), [w, path] = TENS[digits.length - 1 - i] as [number, string];
    if (!n) return;
    const rows = n > inRow ? 2 : 1, top = Math.ceil(n / rows), k = 1 / rows, step = (w + (rows === 1 ? 1.5 : 3)) * k;
    for (let j = 0; j < n; j++) {
      const r = j < top ? 0 : 1, c = r ? j - top : j;
      marks.push(s("path", { d: path, transform: `translate(${f(x + c * step)} ${f(r * 12.400)}) scale(${rows === 1 ? 1 : 0.48})` }));
    }
    x += top * step + 5;
  });
  const wide = Math.max(1, x - 5);
  return s("svg", { class: "numerals", viewBox: `-1 0 ${f(wide + 2)} 24`, "aria-hidden": "true",
    style: `aspect-ratio:${f(wide + 2)}/24` }, ...marks);
}

/* ---- the seal of an address ---- */

/** Sixteen signs from walls and from the sky. The one in the middle of a
 * seal is what a person remembers. */
const SIGNS: string[] = [
  "M12 12C8 9 7.500 3 12 3s4 6 0 9ZM5 12h14M12 12v9.500", // ankh
  "M9.500 21.500h5M10.500 21.500V11h3v10.500M6.500 11h11M6.500 8.500h11M6.500 6h11M6.500 3.500h11", // djed
  "M2.500 9.500l2.400-3 2.400 3 2.400-3 2.300 3 2.400-3 2.400 3 2.400-3 2.300 3M2.500 17.500l2.400-3 2.400 3 2.400-3 2.300 3 2.400-3 2.400 3 2.400-3 2.300 3", // water
  "M11 21.500C8 15 7.500 8 11.500 2.500c3.500 1 4.500 4.500 3 9-.8 2.500-2 4-3.500 5M11.500 6c-.8 5-.8 10-.5 15.500", // feather
  "M12 16.500a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9ZM12 12h.01M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2", // sun
  "M15.500 3.500a9 9 0 1 0 5 12.500 7.500 7.500 0 0 1-5-12.500Z", // moon
  "M12 2.500V12M12 12l9-2.800M12 12l5.600 8M12 12l-5.600 8M12 12 3 9.200", // star, as painted in tombs
  "M12 3.500 22 20H2zM12 3.500 15.500 20M9.300 8h3.650M6.850 12h6.950M4.420 16h10.230", // pyramid
  "M8.500 21.500C8.500 13 10 6 15 2.500c1.500 5 0 9.500-3.500 11.500M8.500 21.500h6", // reed
  "M3 17c3 0 3-4 6-4s3 4 6 4 5-2 5-5-2-4-3.500-4S14 9 14 10.500M16.500 8l-1-3M18.500 8.300l1-3", // horned viper
  "M12 21.500V13M12 13C8 12 5 8.500 3.500 3.500 7.500 4 10.500 7 12 13ZM12 13c4-1 7-4.500 8.500-9.500C16.500 4 13.500 7 12 13ZM12 13c-2.400-4-2.400-8 0-10.500 2.400 2.500 2.400 6.500 0 10.500Z", // lotus
  "M12 15.500c5.500 0 10-1.600 10-3.500s-4.500-3.500-10-3.500S2 10.100 2 12s4.500 3.500 10 3.500ZM9 13.800c2.700 4.700 6.300 7.800 8 6.900 1.700-1 .700-5.700-2-10.400C12.300 5.500 8.700 2.300 7 3.300c-1.700 1-.700 5.700 2 10.500ZM15 13.800c-2.700 4.700-6.300 7.800-8 6.900-1.700-1-.700-5.700 2-10.400 2.700-4.800 6.300-8 8-7 1.700 1 .700 5.700-2 10.500ZM12 12h.01", // atom
  "M12 17a5 5 0 1 0 0-10 5 5 0 0 0 0 10ZM7.500 14C4 16 2 17.500 2.500 18.300c.7 1.200 6-.8 11.500-4s8-6.800 7.500-7.600c-.5-.8-2.500-.2-5.500 1.200", // ringed planet
  "M14 2 6 13.500h5L9.500 22 18 10h-5.500z", // bolt
  curve(60, (i) => { const a = (i / 60) * TAU * 2.6, r = 0.6 + 9.200 * (i / 60) ** 1.300; return [12 + r * Math.cos(a), 12 + r * Math.sin(a)]; }, false), // galaxy
  "M12 21.500V3M10 5.500l2-3 2 3M5 4v5c0 3.500 3 5 7 5s7-1.500 7-5V4M3.500 6.500 5 3.500l1.500 3M17.500 6.500l1.500-3 1.500 3", // trident
];

/** Spreads an address over 32 small numbers. Drawing only: this is not a
 * cryptographic check and the app never treats it as one. */
function spread(text: string): number[] {
  let a = 0x9e3779b9, b = 0x243f6a88, c = 0xb7e15162, d = 0x3c6ef372;
  for (let i = 0; i < text.length; i++) {
    const k = text.charCodeAt(i);
    a = b ^ Math.imul(a ^ k, 597399067); b = c ^ Math.imul(b ^ k, 2869860233);
    c = d ^ Math.imul(c ^ k, 951274213); d = a ^ Math.imul(d ^ k, 2716044179);
  }
  const out: number[] = [];
  for (let i = 0; i < 8; i++) {
    a = Math.imul(a ^ (a >>> 15), 2246822507) ^ b; b = Math.imul(b ^ (b >>> 13), 3266489909) ^ c;
    c = Math.imul(c ^ (c >>> 16), 597399067) ^ d; d = Math.imul(d ^ (d >>> 14), 951274213) ^ a;
    const w = (a ^ b ^ c ^ d) >>> 0;
    out.push(w & 255, (w >>> 8) & 255, (w >>> 16) & 255, w >>> 24);
  }
  return out;
}

const lobed = (R: number, lobes: number, depth: number, phase: number, turn: number): string =>
  curve(lobes * 26, (i) => {
    const a = (i / (lobes * 26)) * TAU, r = R * (1 - depth / 2 + (depth / 2) * Math.cos(lobes * a + phase));
    return [r * Math.cos(a + turn), r * Math.sin(a + turn)];
  }, true);

/**
 * A seal that belongs to one address. One changed letter redraws all of it:
 * the petals, the code around the edge and, nearly always, the sign. Small
 * seals keep only what can still be told apart: the outline and the sign.
 */
export function seal(address: string, small = false): SVGElement {
  const b = spread(address), at = (i: number): number => b[i] ?? 0;
  const sign = SIGNS[at(0) % SIGNS.length] ?? "", petals = 5 + (at(1) % 9), turn = (at(2) / 255) * TAU;
  if (small) return s("svg", { class: "seal small", viewBox: "-20 -20 40 40", "aria-hidden": "true" },
    s("path", { class: "ink", d: lobed(19, petals, 0.14 + (at(3) % 3) * 0.05, 0, turn) }),
    s("path", { class: "sign", d: sign, transform: "translate(-10.200 -10.200) scale(.85)" }));

  let code = "";
  for (let i = 0; i < 64; i++) {
    const a = (i / 64) * TAU - Math.PI / 2, len = 2.500 + 3.200 * ((at(8 + (i >> 2)) >> ((i & 3) * 2)) & 3);
    code += `M${f(97 * Math.cos(a))} ${f(97 * Math.sin(a))}L${f((97 - len) * Math.cos(a))} ${f((97 - len) * Math.sin(a))}`;
  }
  const strands = 5 + (at(3) % 4), depth = 0.26 + (at(4) % 5) * 0.045;
  let wide = "";
  for (let k = 0; k < strands; k++) wide += lobed(83, petals, depth, (k / strands) * TAU, turn);
  const inner = 3 + (at(5) % 6), copies = 9 + (at(6) % 4), twist = ((at(7) % 2 ? 1 : -1) * TAU) / inner / copies;
  let star = "";
  for (let k = 0; k < copies; k++) star += lobed(56 - k * 2.100, inner, 0.18, 0, turn + k * twist);
  return s("svg", { class: "seal", viewBox: "-102 -102 204 204", "aria-hidden": "true" },
    s("circle", { class: "rule", r: 100 }), s("path", { class: "code", d: code }),
    s("path", { class: "ink", d: wide }), s("path", { class: "ink two", d: star }),
    s("circle", { class: "eyelet", r: 27 }), s("circle", { class: "rule", r: 27 }),
    s("path", { class: "sign", d: sign, transform: "translate(-17.400 -17.400) scale(1.450)" }));
}

/* ---- a note ---- */

/**
 * The engraving of one note: a frame of interlaced waves and a field of
 * lines that bend around where the seal sits. The shape follows `seed`, so
 * two different notes are never drawn alike. Stretches with its box.
 */
export function plate(w: number, hgt: number, seed: string, focus: number, layer: string): SVGElement {
  const b = spread(seed), n = 9, line = n * 0.5;
  const p1 = 90 + ((b[0] ?? 0) % 60), p2 = 190 + ((b[1] ?? 0) % 90), ph = ((b[2] ?? 0) / 255) * TAU;
  let field = "";
  const gap = 5, rows = Math.floor((hgt - 44) / gap), cx = w * focus, cy = hgt / 2, R = hgt * 0.42;
  for (let r = 0; r <= rows; r++) {
    const y0 = 22 + r * gap;
    field += curve(Math.round(w / 7), (i) => {
      const x = 14 + ((w - 28) * i) / Math.round(w / 7), dx = x - cx, dy = y0 - cy, q = Math.hypot(dx, dy) / R;
      // Lines swell apart around the seal, like relief under raking light.
      const push = Math.exp(-q * q * 0.900) * dy * 0.550 * Math.max(0, 1 - (Math.abs(dy) / (hgt / 2 - 15)) ** 2);
      return [x, y0 + push + 3.400 * Math.sin((x / p1) * TAU + ph + r * 0.220) + 2.600 * Math.sin((x / p2) * TAU - r * 0.130)];
    }, false);
  }
  let sides = "";
  for (const x of [line + 5, w - line - 5]) for (let k = 0; k < 3; k++) sides += curve(Math.round(hgt / 2), (i) => {
    const y = 5 + ((hgt - 10) * i) / Math.round(hgt / 2);
    return [x + line * Math.sin((y / 14) * TAU + (k / 3) * TAU), y];
  }, false);
  return s("svg", { class: `plate ${layer}`, viewBox: `0 0 ${w} ${hgt}`, preserveAspectRatio: "none", "aria-hidden": "true" },
    s("path", { class: "ink field", d: field }),
    s("path", { class: "ink two edge-ink", d: strip(5, w - 5, line + 5, line, 14, 3) + strip(5, w - 5, hgt - line - 5, line, 14, 3) + sides }),
    s("rect", { class: "rule", x: 0.500, y: 0.500, width: w - 1, height: hgt - 1 }),
    s("rect", { class: "rule faint", x: 4, y: 4, width: w - 8, height: hgt - 8 }),
    s("rect", { class: "rule faint", x: 15, y: 15, width: w - 30, height: hgt - 30 }));
}

/** What is left of a note after `part` of it burned from the right: the shape
 * to keep, the shape that is gone, and the edge that still glows. Uneven, as paper leaves it. */
export function burnt(part: number, seed: string): { keep: string; lost: string; edge: SVGElement } {
  const b = spread(seed), pts: [number, number][] = [], steps = 44, whole = part >= 1 || part <= 0;
  for (let i = 0; i <= steps; i++) {
    const v = whole ? 0 : (((b[i % 32] ?? 0) & 31) / 31 - 0.500) * 1.300 + Math.sin(i * 0.430 + (b[3] ?? 0)) * 1.100;
    pts.push([part * 100 + v, (i / steps) * 100]);
  }
  const line = pts.map(([x, y]) => `${f(x)}% ${f(y)}%`).join(",");
  return {
    keep: `polygon(0 0,${line},0 100%)`, lost: `polygon(100% 0,${line},100% 100%)`,
    edge: s("svg", { class: "plate glow", viewBox: "0 0 100 100", preserveAspectRatio: "none", "aria-hidden": "true" },
      whole ? null : s("path", { d: pts.map(([x, y], i) => `${i ? "L" : "M"}${f(x)} ${f(y)}`).join("") })),
  };
}
