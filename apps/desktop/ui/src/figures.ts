// Three small pictures of plain figures. Every line in them is a number the
// network gave; nothing here moves by itself.
import { s } from "./dom.ts";

const n2 = (n: number): string => n.toFixed(2);

/** One pillar for each one who must sign; the lit ones answer. A red mark
 * stands where enough of them are reached. */
export function pillars(total: number, lit: number, needed: number, label: string): SVGElement {
  const n = Math.max(1, Math.min(40, total)), gap = 26, w = 14, width = n * gap + 16;
  const at = (i: number): number => 8 + i * gap + (gap - w) / 2;
  return s("svg", { class: "pillars", viewBox: `0 0 ${width} 106`, width, height: 106, role: "img", "aria-label": label },
    ...Array.from({ length: n }, (_, i) => {
      const x = at(i), d = `M${x - 3} 12h${w + 6}v5h-3v72h3v5h${-w - 6}v-5h3v-72h-3Z`;
      return s("g", { class: i < lit ? "pillar on" : "pillar" }, s("path", { class: "bar", d }),
        s("path", { class: "flute", d: `M${x + w * 0.25} 20v66M${x + w * 0.5} 20v66M${x + w * 0.75} 20v66` }));
    }),
    s("path", { class: "slab", d: `M0.500 3.500h${width - 1}v5.500h${1 - width}ZM0.500 97h${width - 1}v5.500h${1 - width}Z` }),
    needed > 0 && needed < n ? s("path", { class: "enough", d: `M${8 + needed * gap} 0v12` }) : null);
}

/** A zone: its validators stand around it, the arc is what is in use of its
 * reserve. Places still empty before it may open are hollow. */
export function zoneRing(validators: number, places: number, used: number): SVGElement {
  const n = Math.max(1, Math.min(48, Math.max(validators, places))), part = Math.max(0, Math.min(1, used));
  const stones = Array.from({ length: n }, (_, i) => {
    const t = (i / n) * Math.PI * 2 - Math.PI / 2, q = Math.min(3.600, 70 / n), x = 34 * Math.cos(t), y = 34 * Math.sin(t);
    return s("path", { class: i < validators ? "stone on" : "stone", d: `M${n2(x)} ${n2(y - q)}l${n2(q)} ${n2(q)} ${n2(-q)} ${n2(q)} ${n2(-q)} ${n2(-q)}Z` });
  });
  return s("svg", { class: "zone-ring", viewBox: "-40 -40 80 80", "aria-hidden": "true" },
    s("circle", { class: "track", r: 23.500 }),
    part > 0 ? s("circle", { class: "used", r: 23.500, pathLength: 100, "stroke-dasharray": `${n2(part * 100)} 100`, transform: "rotate(-90)" }) : null,
    s("circle", { class: "rim", r: 28 }), s("circle", { class: "rim", r: 19 }), ...stones);
}

/** A column of what is staked. One drum is one stake, as high as its share;
 * coins on their way back are lifted off and hollow. */
export function drums(staked: number[], leaving: number[]): SVGElement {
  const list = [...staked].sort((a, b) => b - a), few = list.slice(0, 14), rest = list.slice(14).reduce((a, b) => a + b, 0);
  if (rest > 0) few.push(rest);
  const out = leaving.reduce((a, b) => a + b, 0), all = few.reduce((a, b) => a + b, 0) + out;
  const kids: SVGElement[] = [];
  let y = 262;
  const drum = (part: number, cls: string): void => {
    const hgt = Math.max(7, part * 186 - 3), a = (262 - y) * 0.030, w = 41 - a, top = w - hgt * 0.030;
    y -= hgt;
    const flutes = [-0.75, -0.5, -0.25, 0, 0.25, 0.5, 0.75].map((q) => `M${n2(100 + q * w)} ${n2(y + hgt - 1.500)}L${n2(100 + q * top)} ${n2(y + 1.500)}`).join("");
    kids.push(s("g", { class: cls }, s("path", { class: "bar", d: `M${n2(100 - w)} ${n2(y + hgt)}L${n2(100 - top)} ${n2(y + 1)}H${n2(100 + top)}L${n2(100 + w)} ${n2(y + hgt)}Z` }), s("path", { class: "flute", d: flutes })));
  };
  for (const a of few) drum(a / Math.max(all, 1), "drum");
  if (out > 0) { y -= 9; drum(out / Math.max(all, 1), "drum away"); y -= 9; }
  if (!all) { drum(1, "drum none"); }
  return s("svg", { class: "drums", viewBox: "0 0 200 300", "aria-hidden": "true" },
    s("path", { class: "slab", d: "M46 264h108v7H46ZM36 271h128v9H36ZM24 280h152v11H24Z" }), ...kids,
    s("path", { class: "slab", d: `M62 ${n2(y - 1)}h76l8 -10H54ZM46 ${n2(y - 11)}h108v-9H46Z` }));
}

/** The 96 columns that each round's records are cut into. The lit ones are
 * kept here; the red mark stands where enough are together to restore all. */
export function piecesRing(columns: number): SVGElement {
  const ALL = 96, ENOUGH = 32;
  const cell = (i: number): SVGElement => {
    const row = i % 3, a = (Math.floor(i / 3) / (ALL / 3)) * 360, r = 82 - row * 15;
    return s("path", { class: i < columns ? "cell on" : "cell", d: `M0 ${-r - 5}l4.500 5-4.500 5-4.500-5Z`, transform: `rotate(${n2(a)})` });
  };
  return s("svg", { class: "pieces", viewBox: "-100 -100 200 200", role: "img", "aria-label": `${columns} of ${ALL} columns are kept here. Any ${ENOUGH} restore everything.` },
    s("circle", { class: "rim", r: 94 }), s("circle", { class: "rim", r: 40 }), ...Array.from({ length: ALL }, (_, i) => cell(i)),
    s("path", { class: "enough", d: "M0 -99v11", transform: `rotate(${n2((ENOUGH / ALL) * 360 - 3)})` }));
}
