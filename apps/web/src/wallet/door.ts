// The door of the vault: a wheel with twenty-four hours. Coins that are
// leaving stand on it as an arc of the time still to pass, by this computer's
// clock and the time the network named. It turns as slowly as time does.
import type { VaultView } from "./engine.ts";
import { h, svg as s, text } from "../lib/dom.ts";
import { ringBand } from "./engrave.ts";
import { ticker } from "./live.ts";

const TAU = Math.PI * 2, at = (r: number, t: number): string => `${(r * Math.sin(t * TAU)).toFixed(2)} ${(-r * Math.cos(t * TAU)).toFixed(2)}`;
export const clock = (ms: number): string => {
  const q = Math.max(0, Math.ceil(ms / 1000)), two = (n: number): string => String(n).padStart(2, "0");
  if (q >= 48 * 3600) return `${Math.floor(q / 86_400)} days, ${Math.floor(q / 3600) % 24} h`;
  return `${Math.floor(q / 3600)}:${two(Math.floor(q / 60) % 60)}:${two(q % 60)}`;
};

/** The whole wait: a week for the recovery key, 30 days in a dispute, else a day. */
export const waitOf = (v: VaultView): number => (v.stage === "recovery" ? (v.leaving && v.leaving.left_ms > 7 * 86_400_000 ? 30 : 7) : 1) * 86_400_000;

export function door(): { el: HTMLElement; set(v: VaultView | null): void; stop(): void } {
  let marks = "", spokes = "", bolts = "";
  for (let i = 0; i < 288; i++) marks += `M${at(186, i / 288)}L${at(i % 12 === 0 ? 170 : i % 6 === 0 ? 176 : 181, i / 288)}`;
  for (let i = 0; i < 6; i++) {
    // A spoke swells at the hub and ends in a grip outside the rim.
    const t = i / 6;
    spokes += `M${at(20, t - 0.050)}Q${at(40, t - 0.014)} ${at(80, t - 0.009)}L${at(98, t - 0.007)}L${at(101, t - 0.011)}L${at(104, t - 0.010)}L${at(105, t)}L${at(104, t + 0.010)}L${at(101, t + 0.011)}L${at(98, t + 0.007)}L${at(80, t + 0.009)}Q${at(40, t + 0.014)} ${at(20, t + 0.050)}Z`;
  }
  for (let i = 0; i < 12; i++) { const [x, y] = at(117, (i + 0.500) / 12).split(" ").map(Number) as [number, number]; bolts += `M${x + 5} ${y}a5 5 0 1 0 -10 0a5 5 0 1 0 10 0Z`; }
  const arcs = s("g"), hours = s("g", { class: "hours" }, ...[6, 12, 18, 24].map((n) => {
    const [x, y] = at(158, n / 24).split(" ").map(Number) as [number, number];
    return s("text", { x, y: y + 5, "text-anchor": "middle" }, String(n));
  }));
  const wheel = s("g", { class: "wheel" }, s("circle", { class: "felly", r: 86 }), s("circle", { class: "rim", r: 90 }), s("circle", { class: "rim", r: 82 }), s("path", { class: "cast", d: spokes }),
    s("circle", { class: "hub", r: 24 }), s("circle", { class: "rim", r: 24 }), s("circle", { class: "enamel", r: 15 }), s("circle", { class: "rim", r: 15 }));
  const svg = s("svg", { viewBox: "-202 -202 404 404", role: "img", "aria-label": "Hours until coins leave" },
    s("circle", { class: "leaf", r: 200 }), s("circle", { class: "rim bold", r: 200 }), s("circle", { class: "rim", r: 188 }),
    s("path", { class: "marks", d: marks }), hours, arcs,
    s("circle", { class: "rim", r: 142 }), s("path", { class: "band", d: ringBand(0, 128, 140, 72, 4) }), s("circle", { class: "rim", r: 126 }),
    s("circle", { class: "well", r: 108 }), s("circle", { class: "rim", r: 108 }), s("path", { class: "bolts", d: bolts }), wheel);
  const line = h("p", { class: "door-time" }), under = h("p", { class: "door-line" });
  let safe: VaultView | null = null;
  const tick = (): void => {
    const now = Date.now(), wait = safe ? waitOf(safe) : 86_400_000, out = (safe?.leaving ? [safe.leaving] : []).map((l) => l.ready_ms - now).filter((x) => x > 0).sort((a, b) => a - b);
    // The dial is a day; for the longer waits only its top is named.
    const days = Math.round(wait / 86_400_000);
    [...hours.children].forEach((x, i) => { x.textContent = days > 1 ? (i === 3 ? `${days} days` : "") : String((i + 1) * 6); });
    arcs.replaceChildren(...out.slice(0, 6).map((left, i) => {
      const t = Math.min(0.9999, left / wait), r = 178 - i * 7, big = t > 0.5 ? 1 : 0;
      return s("g", null, s("path", { class: "arc", d: `M${at(r, 0)}A${r} ${r} 0 ${big} 1 ${at(r, t)}` }), s("path", { class: "arc-end", d: `M${at(r + 12, t)}L${at(r - 14, t)}` }));
    }));
    // The wheel stands where the first arc ends, so it turns with the time left.
    wheel.style.transform = `rotate(${(((out[0] ?? 0) / wait) * 360).toFixed(3)}deg)`;
    const free = !out.length && safe?.leaving != null;
    text(line, out[0] ? clock(out[0]) : free ? "Open" : "Closed");
    text(under, out[0] ? "until the first coins leave" : free ? "The coins can go now" : "Nothing is leaving");
  };
  const stop = ticker(1000, tick);
  return { el: h("div", { class: "door" }, svg, line, under), set(v) { safe = v; tick(); }, stop };
}
