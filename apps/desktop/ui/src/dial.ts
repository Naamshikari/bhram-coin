// The dial around the coin. Everything on it is measured:
//   scale    seconds since the last block, 60 at the top. The network makes
//            a block at least once a minute, so a full scale means silence.
//   band     engraved as far as this computer has checked the history.
//   diamonds the computers it is connected to.
import type { NodeView } from "./api.ts";
import { h, put, s, show, text } from "./dom.ts";
import { numerals, ringBand } from "./engrave.ts";
import { count, nodeLine, progress } from "./format.ts";

const C = 280, TAU = Math.PI * 2;
const at = (r: number, turn: number): [string, string] => {
  const a = turn * TAU - Math.PI / 2;
  return [(C + r * Math.cos(a)).toFixed(2), (C + r * Math.sin(a)).toFixed(2)];
};

export function dial(): { el: HTMLElement; set(n: NodeView): void; stop(): void } {
  const ticks: SVGElement[] = [];
  for (let i = 0; i < 240; i++) {
    const [x1, y1] = at(278, i / 240), [x2, y2] = at(i % 40 === 0 ? 260 : i % 20 === 0 ? 263 : i % 4 === 0 ? 268 : 273, i / 240);
    ticks.push(s("line", { class: i % 4 === 0 ? "whole" : "", x1, y1, x2, y2 }));
  }
  const tens = [1, 2, 3, 4, 5, 6].map((n) => {
    const g = numerals(String(n * 10), 3) as SVGElement;
    const [x, y] = at(242, n / 6), tall = n > 3 ? 21 : 15;
    const [, , w = 1, hgt = 1] = (g.getAttribute("viewBox") ?? "").split(" ").map(Number);
    const wide = (tall * w) / hgt;
    for (const [k, v] of [["x", Number(x) - wide / 2], ["y", Number(y) - tall / 2], ["width", wide], ["height", tall]] as const) g.setAttribute(k, v.toFixed(1));
    return g;
  });
  const hand = s("path", { class: "hand", d: `M${C} 1.500l5 -9h-10z` });
  const done = s("circle", { cx: C, cy: C, r: 215, fill: "none", stroke: "#fff", "stroke-width": 26, pathLength: 1000, transform: `rotate(-90 ${C} ${C})` });
  const band = ringBand(C, 205, 225, 60, 4);
  const svg = s("svg", { class: "dial-face", viewBox: "-8 -14 576 588", role: "img", "aria-label": "Seconds since the last block, and how much of the history is checked" },
    s("mask", { id: "checked", maskUnits: "userSpaceOnUse", x: 0, y: 0, width: 560, height: 560 }, done),
    s("g", { class: "scale" }, ...ticks), hand, ...tens,
    s("circle", { class: "rule", cx: C, cy: C, r: 226.500 }), s("circle", { class: "rule", cx: C, cy: C, r: 203.500 }),
    s("path", { class: "ink unread", d: band }), s("path", { class: "ink", d: band, mask: "url(#checked)" }));
  const jewels = h("p", { class: "jewels", "aria-hidden": "true" });
  const line = h("p", { class: "dial-line" }), last = h("p", { class: "dial-last" });
  let node: NodeView | null = null, shown = -1;

  const tick = (): void => {
    const known = node?.lastBlockMs ?? null, live = node?.phase === "synced" || node?.phase === "stalled";
    const sec = known === null || !live ? null : Math.max(0, Math.floor((Date.now() - known) / 1000));
    const lit = sec === null ? 0 : Math.min(60, sec);
    if (lit !== shown) { shown = lit; ticks.forEach((t, i) => t.classList.toggle("on", sec !== null && i <= lit * 4 && !(lit === 0 && i > 0))); }
    hand.setAttribute("transform", `rotate(${lit * 6} ${C} ${C})`);
    hand.classList.toggle("off", sec === null);
    if (node) text(last, node.height <= 0 ? "" : sec === null ? `Block ${count(node.height)}` : `Block ${count(node.height)}, ${ago(sec)}`);
  };
  const timer = window.setInterval(tick, 1000);
  return {
    el: h("div", { class: "dial" }, h("div", { class: "dial-plate" }, svg, h("img", { src: "coin.webp", alt: "" })), jewels, line, last),
    set(n) {
      node = n;
      const p = progress(n);
      done.setAttribute("stroke-dasharray", `${((p ?? 0) * 1000).toFixed(0)} 1001`);
      svg.dataset["state"] = n.phase;
      if (jewels.childElementCount !== Math.min(24, n.peers)) put(jewels, ...Array.from({ length: Math.min(24, n.peers) }, () => h("i")));
      show(jewels, n.peers > 0 && !n.remote);
      text(line, nodeLine(n));
      tick();
    },
    stop: () => window.clearInterval(timer),
  };
}

const ago = (sec: number): string => sec < 1 ? "just now" : sec < 90 ? `${sec} second${sec === 1 ? "" : "s"} ago` : `${count(Math.round(sec / 60))} minutes ago`;
