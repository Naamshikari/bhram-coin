// The ring around the coin, and it is a clock: a mark lights for every second
// since the last block, sixty for the whole way round. The network makes a
// block at least once a minute, so a full ring means silence, of the network
// or of your node. When a block arrives, its light runs once round the coin.
import { h, svg as s, text } from "../lib/dom.ts";
import { count } from "../lib/format.ts";
import type { Status } from "../lib/rpc.ts";
import { calm, ticker } from "./live.ts";

const C = 220, N = 120;
export const ago = (sec: number): string => (sec < 1 ? "just now" : sec < 90 ? `${sec} second${sec === 1 ? "" : "s"} ago` : sec < 7200 ? `${count(Math.round(sec / 60))} minutes ago` : `${count(Math.round(sec / 3600))} hours ago`);

export function dial(): { el: HTMLElement; set(n: Status | null, line: string): void; stop(): void } {
  const ticks = Array.from({ length: N }, (_, i) => {
    const a = (i / N) * Math.PI * 2 - Math.PI / 2, r1 = 219, r2 = i % 10 === 0 ? 204 : i % 2 === 0 ? 208 : 212, c = Math.cos(a), q = Math.sin(a);
    return s("line", { x1: (C + r1 * c).toFixed(2), y1: (C + r1 * q).toFixed(2), x2: (C + r2 * c).toFixed(2), y2: (C + r2 * q).toFixed(2) });
  });
  const face = s("svg", { class: "dial-face", viewBox: "0 0 440 440", role: "img", "aria-label": "Seconds since the last block" }, ...ticks);
  const plate = h("div", { class: "dial-plate" }, face, h("img", { src: "/coin-1024.webp", alt: "", width: "1024", height: "1024" }), h("i", { class: "glint", "aria-hidden": "true" }));
  const line = h("p", { class: "dial-line" }), last = h("p", { class: "dial-last" });
  let node: Status | null = null, height = -1;
  const tick = (): void => {
    const sec = node?.blockTimeMs == null ? null : Math.max(0, Math.floor((Date.now() - node.blockTimeMs) / 1000)), lit = sec === null ? 0 : Math.min(N, sec * 2 + 1);
    ticks.forEach((t, i) => t.classList.toggle("on", i < lit));
    text(last, node?.height == null ? "" : `Block ${count(node.height)}${sec === null ? "" : `, ${ago(sec)}`}`);
  };
  const stop = ticker(1000, tick);
  return { el: h("div", { class: "dial" }, plate, line, last), stop, set(n, words) {
    if (n?.height != null) { if (height >= 0 && n.height > height && !calm()) { plate.classList.remove("struck"); void plate.offsetWidth; plate.classList.add("struck"); } height = n.height; }
    node = n; face.dataset["state"] = n ? "synced" : "alone"; text(line, words); tick();
  } };
}
