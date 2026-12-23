// The drawing on the start page: a strip of paper, one panel for each past
// payment, folded into a note that carries one small square. Every panel has
// the same length, as real paper has; only the angle of the folds changes.
// A picture of the design, not a measurement.
export interface Shape { tag: "path" | "circle"; at: Record<string, string> }
type Point = [number, number];

const PANEL = 176, HEIGHT = 196, GROUND = 276, LEFT = 2;
/** Where a point of the strip lands: x along it, z away from the viewer, y up. */
const land = (x: number, z: number, y: number): Point => [LEFT + x + z * .42, GROUND - y - z * .3];
const path = (points: Point[]): string => `M${points.map(([x, y]) => `${x.toFixed(1)} ${y.toFixed(1)}`).join("L")}Z`;

export const PAST = { least: 6, most: 60, start: 16 };
/** `turned`: standing strip for narrow screens. */
export function fold(past: number, turned = false): { box: string; shapes: Shape[] } {
  const n = Math.max(PAST.least, Math.min(PAST.most, Math.round(past)));
  const strip = turned ? 560 : 830, open = PANEL * .97;
  // The oldest panels lie almost open, the newest are shut. The bend is
  // chosen so that the strip fills its room, however many panels it has.
  const width = (i: number, bend: number): number => 2.2 + (open - 2.2) * (1 - i / (n - 1)) ** bend;
  let low = .05, high = 60;
  for (let k = 0; k < 40; k++) { const bend = (low + high) / 2; let sum = 0; for (let i = 0; i < n; i++) sum += width(i, bend); if (sum > strip) low = bend; else high = bend; }
  let x = 0, z = 0;
  const panels: Shape[][] = [];
  for (let i = 0; i < n; i++) {
    const dx = width(i, high), deep = Math.sqrt(PANEL ** 2 - dx ** 2), to = i % 2 === 0 ? deep : 0, from = z;
    const at = (t: number, y: number): Point => land(x + dx * t, from + (to - from) * t, y);
    const parts: Shape[] = [{ tag: "path", at: { d: path([at(0, 0), at(1, 0), at(1, HEIGHT), at(0, HEIGHT)]), class: i % 2 === 0 ? "face" : "back" } }];
    // One mark for the payment on this panel, while there is room to see it.
    if (dx > 9) parts.push({ tag: "path", at: { d: path([at(.4, HEIGHT * .42), at(.6, HEIGHT * .42), at(.6, HEIGHT * .58), at(.4, HEIGHT * .58)]), class: "mark-one" } });
    panels.push(parts);
    x += dx; z = to;
  }
  // The note stands at the end of the strip, facing the viewer.
  const l = x + 112, r = l + PANEL, t = GROUND - HEIGHT, b = GROUND, s = 34, end = Math.ceil(r + 2);
  const note: Shape[] = [
    { tag: "path", at: { d: path([[l, t], [r, t], [r, b], [l, b]]), class: "note" } },
    { tag: "path", at: { d: path([[r - 24 - s, b - 24 - s], [r - 24, b - 24 - s], [r - 24, b - 24], [r - 24 - s, b - 24]]), class: "proof" } },
    { tag: "circle", at: { cx: String(r - 24 - s / 2), cy: String(b - 24 - s / 2), r: "4", class: "seed" } },
  ];
  // Seen from the left, so panels further left are in front.
  const shapes = [...note, ...panels.reverse().flat()];
  if (!turned) return { box: `0 24 ${end} 256`, shapes };
  // The same paper standing up: x and y change places.
  const turn = (d: string): string => d.replace(/(-?[\d.]+) (-?[\d.]+)/g, (_, a: string, c: string) => `${c} ${a}`);
  return { box: `24 0 256 ${end}`, shapes: shapes.map((o) => ({ tag: o.tag, at: { ...o.at, ...(o.at["d"] ? { d: turn(o.at["d"]) } : { cx: o.at["cy"]!, cy: o.at["cx"]! }) } })) };
}

/** For the page as it is sent, before and without any script. */
export function foldHtml(): string {
  return [false, true].map((turned) => {
    const f = fold(PAST.start, turned);
    return `<svg class="${turned ? "tall" : "wide"}" viewBox="${f.box}">${f.shapes.map((o) => `<${o.tag} ${Object.entries(o.at).map(([k, v]) => `${k}="${v}"`).join(" ")}/>`).join("")}</svg>`;
  }).join("");
}
