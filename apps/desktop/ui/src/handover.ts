// One offline note between two people. It moves only when a message has
// really been made or read: it lies with the giver, crosses when the giver
// makes the message that is the money, and lands when the receipt is read.
import { h, s } from "./dom.ts";
import { plate, seal } from "./engrave.ts";
import { amount } from "./format.ts";

export type Stage = "start" | "met" | "ready" | "crossing" | "done" | "refused";
const W = 640, H = 196, Y = H / 2, R = 78;

function place(el: SVGElement, x: number, y: number, w: number, hgt: number): SVGElement {
  for (const [k, v] of Object.entries({ x, y, width: w, height: hgt })) el.setAttribute(k, String(v));
  return el;
}

export function handover(side: "give" | "receive", mine: string): { el: HTMLElement; set(stage: Stage, other?: string | null, sum?: string | null): void } {
  const spot = (left: boolean): SVGElement => s("g", { class: "spot", transform: `translate(${left ? 2 : W - 2 * R - 2} ${Y - R})` },
    s("circle", { class: "unknown", cx: R, cy: R, r: R - 1 }));
  const giver = spot(true), taker = spot(false), note = s("g", { class: "carry" });
  (side === "give" ? giver : taker).append(place(seal(mine), 0, 0, 2 * R, 2 * R));
  let known = "", drawn = "";
  const el = h("div", { class: "handover" }, s("svg", { viewBox: `0 0 ${W} ${H}`, "aria-hidden": "true" },
    s("path", { class: "way", d: `M${2 * R + 14} ${Y}H${W - 2 * R - 14}` }), note, giver, taker));
  el.dataset["stage"] = "start";
  return {
    el,
    set(stage, other, sum) {
      if (other && other !== known) { known = other; const g = place(seal(other), 0, 0, 2 * R, 2 * R); g.classList.add("arrive"); (side === "give" ? taker : giver).append(g); }
      if (sum && sum !== drawn) {
        drawn = sum;
        note.replaceChildren(s("rect", { class: "paper", width: 176, height: 96 }), place(plate(176, 96, sum + known, 0.800, "live"), 0, 0, 176, 96),
          place(seal(side === "give" ? mine : known), 110, 21, 54, 54), s("text", { x: 20, y: 59, class: "note-sum", style: `font-size:${Math.min(34, 130 / amount(sum).length).toFixed(1)}px` }, amount(sum)));
      }
      void el.getBoundingClientRect();
      el.dataset["stage"] = stage;
    },
  };
}
