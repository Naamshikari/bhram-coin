// The ring around the coin, and it is a clock: a mark lights for every
// second since the last block, sixty for the whole way round. The network
// makes a block at least once a minute, so a full ring means silence. When a
// block arrives, its light runs once round the coin and the count begins
// again. While the history is still being checked, the ring shows how far.
import type { NodeView } from "./api.ts";
import { h, s, text } from "./dom.ts";
import { count, nodeLine, progress } from "./format.ts";
import { calm } from "./live.ts";

const C = 220, TAU = Math.PI * 2, N = 120;

export function dial(): { el: HTMLElement; set(n: NodeView): void; stop(): void } {
  const ticks: SVGElement[] = [];
  for (let i = 0; i < N; i++) {
    const a = (i / N) * TAU - Math.PI / 2, r1 = 219, r2 = i % 10 === 0 ? 204 : i % 2 === 0 ? 208 : 212, c = Math.cos(a), q = Math.sin(a);
    ticks.push(s("line", { x1: (C + r1 * c).toFixed(2), y1: (C + r1 * q).toFixed(2), x2: (C + r2 * c).toFixed(2), y2: (C + r2 * q).toFixed(2) }));
  }
  const svg = s("svg", { class: "dial-face", viewBox: "0 0 440 440", role: "img" }, ...ticks);
  const plate = h("div", { class: "dial-plate" }, svg, h("img", { src: "coin.webp", alt: "" }), h("i", { class: "glint", "aria-hidden": "true" }));
  const line = h("p", { class: "dial-line" }), last = h("p", { class: "dial-last" });
  let node: NodeView | null = null, shown = "", height = -1;

  const tick = (): void => {
    if (!node) return;
    const live = node.phase === "synced" || node.phase === "stalled", known = node.lastBlockMs;
    const sec = known === null || !live ? null : Math.max(0, Math.floor((Date.now() - known) / 1000));
    const lit = sec !== null ? Math.min(N, sec * 2 + 1) : live ? N : Math.floor((progress(node) ?? 0) * N);
    const key = `${lit}`;
    if (key !== shown) { shown = key; ticks.forEach((t, i) => t.classList.toggle("on", i < lit)); }
    svg.dataset["state"] = node.phase;
    svg.setAttribute("aria-label", live ? "Seconds since the last block" : "How much of the history is checked");
    text(last, node.height <= 0 ? "" : sec === null ? `Block ${count(node.height)}` : `Block ${count(node.height)}, ${ago(sec)}`);
  };
  const timer = window.setInterval(() => { if (!document.hidden) tick(); }, 1000);
  return {
    el: h("div", { class: "dial" }, plate, line, last),
    set(n) {
      const live = n.phase === "synced" || n.phase === "stalled";
      if (live && height >= 0 && n.height > height && !calm()) { plate.classList.remove("struck"); void plate.offsetWidth; plate.classList.add("struck"); }
      height = live ? n.height : -1;
      node = n;
      text(line, nodeLine(n));
      tick();
    },
    stop: () => window.clearInterval(timer),
  };
}

export const ago = (sec: number): string => sec < 1 ? "just now" : sec < 90 ? `${sec} second${sec === 1 ? "" : "s"} ago` : `${count(Math.round(sec / 60))} minutes ago`;
