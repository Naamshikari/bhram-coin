// One family of emblems, one for each part of the app. Small ones
// stand in the menu, large ones are struck as a medal at the top of a page.
// Each is drawn on a square of 24. `line` is what is left at 20 pixels,
// `body` is the raised metal behind it, `fine` is added only by the graver.
import { s } from "./dom.ts";
import { ringBand } from "./engrave.ts";

declare const SWAP: boolean;
interface Device { line: string; body: string; fine: string; turn?: number }

const TAU = Math.PI * 2, f = (n: number): string => n.toFixed(2);
const ring = (x: number, y: number, r: number): string => `M${f(x + r)} ${f(y)}a${r} ${r} 0 1 0 ${-2 * r} 0a${r} ${r} 0 1 0 ${2 * r} 0Z`;
const rays = (n: number, a: number, b: number, from = 0, to = 1): string => Array.from({ length: n }, (_, i) => {
  const t = (from + ((to - from) * i) / (to - from === 1 ? n : n - 1)) * TAU - Math.PI / 2;
  return `M${f(12 + a * Math.cos(t))} ${f(12 + a * Math.sin(t))}L${f(12 + b * Math.cos(t))} ${f(12 + b * Math.sin(t))}`;
}).join("");
const star = (n: number, r: number): [number, number][] => Array.from({ length: n }, (_, i) => {
  const t = (i / n) * TAU - Math.PI / 2;
  return [12 + r * Math.cos(t), 12 + r * Math.sin(t)];
});
const rows = (y0: number, y1: number, gap: number, half: (y: number) => number, x = 12): string => {
  let d = "";
  for (let y = y0; y <= y1; y += gap) d += `M${f(x - half(y))} ${f(y)}H${f(x + half(y))}`;
  return d;
};
/** Eight broad teeth of a wheel. */
const gear = ((): string => {
  let d = "";
  for (let i = 0; i < 8; i++) for (const [o, r] of [[-0.3, 7], [-0.2, 9.6], [0.2, 9.6], [0.3, 7]] as const) {
    const t = ((i + o) / 8) * TAU - Math.PI / 2;
    d += `${d ? "L" : "M"}${f(12 + r * Math.cos(t))} ${f(12 + r * Math.sin(t))}`;
  }
  return `${d}Z`;
})();
const FIVE = star(5, 8.6);

const DEVICES: Record<string, Device> = {
  // The stone on the robe, with the point everything starts from.
  home: { line: "M12 2 19.200 12 12 22 4.800 12ZM12 8.200 14.700 12 12 15.800 9.300 12Z", body: "M12 2 19.200 12 12 22 4.800 12ZM12 8.200 9.300 12 12 15.800 14.700 12Z",
    fine: "M12 2v6.200M12 15.800V22M4.800 12h4.500M14.700 12h4.500M12 4.800 17.200 12 12 19.200 6.800 12Z" },
  // The point of the spear, on its way.
  send: { turn: 45, line: "M12 1.500 17.200 11.500 12 9.300 6.800 11.500ZM12 9.300V22.500", body: "M12 1.500 17.200 11.500 12 9.300 6.800 11.500Z",
    fine: "M12 1.500V9.300M10.200 14.500h3.600M10.200 16h3.600M10.200 17.500h3.600M10.700 22.500h2.600M9.400 8.600 12 3.600M14.600 8.600 12 3.600" },
  // An open bowl, and what falls into it.
  receive: { line: "M12 1.800 15 6.300 12 10.800 9 6.300ZM3 12.500H21A9 9 0 0 1 3 12.500Z", body: "M3 12.500H21A9 9 0 0 1 3 12.500ZM12 1.800 15 6.300 12 10.800 9 6.300Z",
    fine: rows(14, 20.500, 1.080, (y) => Math.sqrt(Math.max(0, 81 - (y - 12.500) ** 2)) - 0.300) + "M12 1.800v9M9 6.300h6" },
  // Courses of stone: every block lies on the one before it.
  history: { line: "M12 2.500 15.400 8.400H8.600ZM7.600 10.200h8.800L19 14.700H5ZM4 16.500h16l2.300 4H1.700Z", body: "M12 2.500 15.400 8.400H8.600ZM7.600 10.200h8.800L19 14.700H5ZM4 16.500h16l2.300 4H1.700Z",
    fine: "M12 2.500v5.900M12 10.200v4.500M9 14.700l1-4.500M15 14.700l-1-4.500M8 16.500l-1.300 4M12 16.500v4M16 16.500l1.300 4M6.300 12.450h11.400M2.850 18.500h18.300" },
  // The hood. Nobody is seen inside.
  private: { line: "M12 1.500C8 6 5.300 11.500 4.300 21.500H19.700C18.700 11.500 16 6 12 1.500ZM12 7.300C9.600 9.900 8.500 12.500 8.300 15.500c.900 1.900 2.200 2.900 3.700 3.200 1.500-.3 2.800-1.300 3.700-3.200C15.500 12.500 14.400 9.900 12 7.300Z",
    body: "M12 1.500C8 6 5.300 11.500 4.300 21.500H19.700C18.700 11.500 16 6 12 1.500ZM12 7.300C9.600 9.900 8.500 12.500 8.300 15.500c.900 1.900 2.200 2.900 3.700 3.200 1.500-.3 2.800-1.300 3.700-3.200C15.500 12.500 14.400 9.900 12 7.300Z",
    fine: "M12 1.500v5.800M12 4C9 8 7 12.500 6.100 21.500M12 4c3 4 5 8.500 5.900 17.500M9.200 19.600l-.9 1.900M14.800 19.600l.9 1.900M12 18.700v2.800" },
  // A note and its seal; the right edge has begun to burn.
  offline: { line: `M1.800 6H20l1.700 2.300-1.500 2.200 1.800 2.300-1.700 2.300 1.300 2.900H1.800Z${ring(11, 12, 3.100)}`, body: `M1.800 6H20l1.700 2.300-1.500 2.200 1.800 2.300-1.700 2.300 1.300 2.900H1.800Z${ring(11, 12, 3.100)}`,
    fine: `M3.600 7.800h14.800M3.600 16.200h14.800M3.600 7.800v8.400M5.200 10.500h1.700M5.200 12h1.700M5.200 13.500h1.700M15.200 10.500h2.600M15.200 12h2.600M15.200 13.500h2.600${ring(11, 12, 1.300)}` },
  // Three circles that share a middle.
  zones: { line: ring(12, 8, 5.600) + ring(7.900, 15.200, 5.600) + ring(16.100, 15.200, 5.600), body: ring(12, 8, 5.600) + ring(7.900, 15.200, 5.600) + ring(16.100, 15.200, 5.600),
    fine: ring(12, 8, 4.200) + ring(7.900, 15.200, 4.200) + ring(16.100, 15.200, 4.200) + ring(12, 12.800, 1.100) },
  // A gauge whose hand cannot pass the stop.
  budgets: { line: "M3.900 17.500A9.600 9.600 0 1 1 20.100 17.500M12 12.500 16.800 6.800M10 12.500a2 2 0 1 0 4 0 2 2 0 1 0-4 0M20.100 17.500l-3.400-2.100M3.900 17.500l3.400-2.100", body: "M3.900 17.500A9.600 9.600 0 1 1 20.100 17.500L12 12.500Z",
    fine: rays(19, 7.600, 8.800, -0.32, 0.32) + "M9 19.500h6M10 21h4" },
  // The round door and its wheel.
  safe: { line: ring(12, 12, 10) + ring(12, 12, 2.200) + rays(3, 2.200, 7.300) + ring(12, 12, 7.300), body: ring(12, 12, 10) + ring(12, 12, 7.300),
    fine: rays(24, 8, 9.300) + ring(12, 12, 6.300) + ring(12, 12, 0.900) },
  // One closed block of rules.
  programs: { line: "M12 1.800 20.800 6.900V17.100L12 22.200 3.200 17.100V6.900ZM12 12V22.200M12 12 3.200 6.900M12 12 20.800 6.900", body: "M12 12 20.800 6.900V17.100L12 22.200Z",
    fine: "M12 1.800 12 12M7.600 4.350 16.400 9.450M16.400 4.350 7.600 9.450M4.600 9.600l6 3.500M4.600 11.600l6 3.500M4.600 13.600l6 3.500M4.600 15.600l6 3.500M14 13.100v6.200M16 12v6.200M18.500 10.500v6.200" },
  // A balance: one pan rests, the other moves.
  ...(SWAP ? { swap: { line: "M12 2.500V20M7.500 21.500h9M4 7.500 20 4.500M4 7.500 1.500 14h5ZM20 4.500 17.500 11h5ZM1.500 14a2.500 2.500 0 0 0 5 0M17.500 11a2.500 2.500 0 0 0 5 0", body: "M1.500 14h5a2.500 2.500 0 0 1-5 0ZM17.500 11h5a2.500 2.500 0 0 1-5 0ZM7.500 20h9v1.500h-9Z",
    fine: `${ring(12, 6, 1.300)}M11.300 8v11.500M12.700 8v11.500M2.300 15h3.400M18.300 12h3.400` } } : {}),
  // A column: coins that stand still and hold something up.
  earn: { line: "M4.500 2.200h15v2.700h-15ZM4 19.100h16v2.700H4ZM7.500 4.900v14.200M16.500 4.900v14.200M12 7v10", body: "M4.500 2.200h15v2.700h-15ZM4 19.100h16v2.700H4ZM7.500 4.900h9v14.200h-9Z",
    fine: "M9 6.500v11M10.500 6.500v11M13.500 6.500v11M15 6.500v11M6.500 6h11M6.500 18h11M5.500 3.550h13M5 20.450h14" },
  // Computers that know each other, none above the rest.
  node: { line: FIVE.map(([x, y], i) => { const [u, v] = FIVE[(i + 2) % 5] as [number, number]; return `M${f(x)} ${f(y)}L${f(u)} ${f(v)}`; }).join("") + FIVE.map(([x, y]) => ring(x, y, 2)).join(""),
    body: FIVE.map(([x, y]) => ring(x, y, 2)).join(""), fine: ring(12, 12, 8.600) + FIVE.map(([x, y]) => ring(x, y, 0.800)).join("") },
  // The second key, kept apart (page only, not in the menu).
  recovery: { turn: 45, line: ring(12, 6.700, 4.700) + ring(12, 6.700, 1.900) + "M12 11.400V22.500M12 16.300h3.600v2.500H12M12 20h2.800v2.500H12", body: ring(12, 6.700, 4.700) + ring(12, 6.700, 1.900),
    fine: rays(16, 3, 4).replace(/ (-?[\d.]+)(?=[ML]|$)/g, (_, y: string) => ` ${f(Number(y) - 5.300)}`) + "M10.900 12.400h2.200M10.900 13.700h2.200" },
  // A signet, and the line it has just sealed (page only).
  validator: { line: ring(12, 5, 3.200) + "M10.600 7.900 9.700 13.500h4.600l-.9-5.600M5 13.500h14v4.200H5ZM3 21.300h18", body: ring(12, 5, 3.200) + "M10.600 7.900 9.700 13.500h4.600l-.9-5.600ZM5 13.500h14v4.200H5Z",
    fine: ring(12, 5, 1.500) + "M12 8.400v5.100M6.200 14.700h11.600M6.200 16.400h11.600M4.500 19.500h15" },
  settings: { line: gear + ring(12, 12, 3.200), body: gear + ring(12, 12, 3.200), fine: ring(12, 12, 5) + rays(24, 5, 6.200) },
};

/** For the menu: one weight of line on a body of dark metal. */
export function emblem(name: string): SVGElement {
  const d = DEVICES[name] as Device;
  return s("svg", { class: "emblem", viewBox: "0 0 24 24", "aria-hidden": "true" }, s("g", d.turn ? { transform: `rotate(${d.turn} 12 12)` } : null,
    s("path", { class: "body", "fill-rule": "evenodd", d: d.body }), s("path", { class: "line", d: d.line })));
}

/** The same device struck as a medal. */
export function medal(name: string): SVGElement {
  const d = DEVICES[name] as Device;
  let mill = "", ground = "";
  for (let i = 0; i < 120; i++) {
    const a = (i / 120) * TAU, c = Math.cos(a), q = Math.sin(a);
    mill += `M${f(58.300 * c)} ${f(58.300 * q)}L${f(55.800 * c)} ${f(55.800 * q)}`;
    ground += `M${f(39 * c)} ${f(39 * q)}L${f((i % 2 ? 30 : 22) * c)} ${f((i % 2 ? 30 : 22) * q)}`;
  }
  return s("svg", { class: "medal", viewBox: "-60 -60 120 120", "aria-hidden": "true" },
    s("circle", { class: "enamel", r: 47.500 }), s("circle", { class: "field", r: 40.500 }),
    s("path", { class: "ground", d: ground }), s("path", { class: "mill", d: mill }),
    s("path", { class: "band", d: ringBand(0, 48.500, 54.500, 40, 3) }),
    ...[59, 55.200, 47.800, 40.500].map((r, i) => s("circle", { class: i ? "rim" : "rim bold", r })),
    s("g", { transform: `${d.turn ? `rotate(${d.turn}) ` : ""}scale(2.850) translate(-12 -12)` },
      s("path", { class: "cast", "fill-rule": "evenodd", d: d.body }), s("path", { class: "line", d: d.line }), s("path", { class: "fine", d: d.fine })));
}

/** The metals, defined once for the whole window. */
export function metals(): SVGElement {
  const stops = (...c: [number, string][]): SVGElement[] => c.map(([o, k]) => s("stop", { offset: o, "stop-color": k }));
  return s("svg", { width: 0, height: 0, style: "position:absolute", "aria-hidden": "true" }, s("defs", null,
    s("linearGradient", { id: "gold", x1: 0, y1: 0, x2: 1, y2: 1 }, ...stops([0, "#f8e9c8"], [0.300, "#d8b981"], [0.550, "#a58353"], [0.750, "#dcbf89"], [1, "#86683f"])),
    s("linearGradient", { id: "patina", x1: 0, y1: 0, x2: 1, y2: 1 }, ...stops([0, "#6b5236"], [0.500, "#38291b"], [1, "#1c140d"])),
    s("linearGradient", { id: "bar", x1: 0, y1: 0, x2: 1, y2: 0 }, ...stops([0, "#8a6a43"], [0.350, "#f6e6c2"], [1, "#8d6c43"])),
    s("radialGradient", { id: "enamel", cx: 0.350, cy: 0.300, r: 0.900 }, ...stops([0, "#a32b2d"], [0.500, "#741a1e"], [1, "#360c10"]))));
}
