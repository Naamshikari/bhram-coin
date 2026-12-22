// A payment on its way. The note leaves your seal, stands before the
// validators and, once they agree, lies at the other seal. One pillar is one
// validator. The app is not told who has signed so far, so no pillar claims
// it: they stand closed until the payment is final, then open together.
import type { Payment } from "./api.ts";
import { h, s, text } from "./dom.ts";
import { numerals, plate, seal } from "./engrave.ts";
import { amount, count, short, split } from "./format.ts";

const W = 1076, H = 300, Y = H / 2, GATE = W / 2;

function place(el: SVGElement, x: number, y: number, w: number, hgt: number): SVGElement {
  for (const [k, v] of Object.entries({ x, y, width: w, height: hgt })) el.setAttribute(k, String(v));
  return el;
}

export function passage(micro: string, from: string, to: string, validators: number): { el: HTMLElement; set(state: Payment["state"]): void } {
  const n = Math.min(100, validators), step = Math.min(22, 220 / Math.max(1, n)), w = Math.min(9, step * 0.45);
  const pillars: SVGElement[] = [];
  for (let i = 0; i < n; i++) {
    const x = GATE + (i - (n - 1) / 2) * step - w / 2, cap = Math.min(3, step * 0.14);
    // Capital and foot are wider, as on a temple column; each half moves.
    const half = (dir: 1 | -1): SVGElement => {
      const y = (v: number): number => Y + dir * v;
      return s("path", { class: `half ${dir < 0 ? "up" : "down"}`, style: `--i:${i}`,
        d: `M${x} ${y(0.500)}V${y(112)}h${-cap}v${dir * 5}h${w + cap * 2}v${-dir * 5}h${-cap}V${y(0.500)}` +
          (w > 6 ? `M${x + w / 2} ${y(8)}V${y(104)}M${x} ${y(108)}h${w}M${x} ${y(104)}h${w}` : "") });
    };
    pillars.push(half(-1), half(1));
  }
  const sum = split(micro), signs = numerals(sum.whole);
  const note = s("g", { class: "note-body" },
    ...[3, 2, 1].map((k) => s("rect", { class: "past", x: -k * 15, y: 0, width: 214, height: 104, style: `opacity:${(0.62 - k * 0.15).toFixed(2)}` })),
    s("rect", { class: "paper", x: 0, y: 0, width: 214, height: 104 }),
    place(plate(214, 104, to, 0.72, "live"), 0, 0, 214, 104),
    s("text", { x: 27, y: signs ? 56 : 62, class: "note-sum" }, amount(micro)),
    signs ? place(signs, 27, 66, 110, 15) : null);
  signs?.setAttribute("preserveAspectRatio", "xMinYMid meet");
  const picture = s("svg", { class: "passage-picture", viewBox: `0 0 ${W} ${H}`, "aria-hidden": "true" },
    s("line", { class: "way", x1: 236, x2: W - 236, y1: Y, y2: Y }), s("line", { class: "way gone", x1: 236, x2: W - 236, y1: Y, y2: Y, pathLength: 100 }),
    place(seal(from), 16, Y - 105, 210, 210), place(seal(to), W - 226, Y - 105, 210, 210),
    s("g", { class: "gate" }, ...pillars), s("g", { class: "note-move" }, note));
  const mid = h("p"), end = h("p");
  const el = h("div", { class: "passage" }, picture,
    h("div", { class: "passage-words" }, h("p", null, "Signed by you"), mid, end));
  return {
    el,
    set(state) {
      el.dataset["state"] = state;
      const who = n === 1 ? "1 validator" : `${count(n)} validators`;
      text(mid, state === "final" ? (n ? "More than two thirds of the vote agreed" : "Approved") : state === "refused" ? "Refused"
        : n > 1 ? `${who}, more than two thirds of the vote must agree` : n === 1 ? "1 validator must agree" : "Waiting for validators");
      text(end, state === "final" ? `With ${short(to)}` : short(to));
    },
  };
}
