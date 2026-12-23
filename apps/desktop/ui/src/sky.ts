// The computers this one talks to, and the blocks as they come in. A line is
// a live connection. When a block arrives, light runs in along the lines; its
// seal shows one mark for each part of the vote, lit where a signature is in it.
import type { NodeView } from "./api.ts";
import { h, put, s, text } from "./dom.ts";
import { medal } from "./emblem.ts";
import { ago } from "./dial.ts";
import { count } from "./format.ts";
import { type Pulse, calm, pulses, ticker } from "./live.ts";

const TAU = Math.PI * 2;
type Block = Extract<Pulse, { what: "block" }>;

export function sky(): { el: HTMLElement; set(n: NodeView): void; stop(): void } {
  const lines = s("g"), stars = s("g"), waves = s("g");
  const core = medal("home");
  for (const [k, v] of Object.entries({ x: -46, y: -46, width: 92, height: 92 })) core.setAttribute(k, String(v));
  let far = "";
  for (let i = 0; i < 180; i++) { const a = (i / 180) * TAU; far += `M${(206 * Math.cos(a)).toFixed(1)} ${(206 * Math.sin(a)).toFixed(1)}L${((i % 15 ? 202 : 196) * Math.cos(a)).toFixed(1)} ${((i % 15 ? 202 : 196) * Math.sin(a)).toFixed(1)}`; }
  const svg = s("svg", { class: "sky-map", viewBox: "-215 -215 430 430", role: "img", "aria-label": "Computers this one is connected to" },
    s("path", { class: "marks", d: far }), s("circle", { class: "orbit", r: 150 }), s("circle", { class: "orbit", r: 98 }), lines, waves, stars, core);
  const chain = h("ol", { class: "chain" }), title = h("h2", { class: "small" }, "Latest blocks");
  const el = h("div", { class: "sky" }, svg);
  const blocks = h("div", { class: "blocks" }, title, chain);
  let peers: string[] = [], named = false, node: NodeView | null = null, seen: Block[] = [];
  const spot = (i: number, n: number): [number, number] => { const a = (i / Math.max(1, n)) * TAU - Math.PI / 2 + 0.300, r = i % 2 ? 150 : 128; return [r * Math.cos(a), r * Math.sin(a)]; };
  const held = new Map<string, { star: SVGElement; line: SVGElement }>();
  const draw = (): void => {
    const list = peers.slice(0, 40), n = list.length;
    for (const [k, v] of held) if (!list.includes(k)) { held.delete(k); v.star.remove(); v.line.remove(); }
    list.forEach((p, i) => {
      const [x, y] = spot(i, n);
      let q = held.get(p);
      if (!q) {
        q = { line: s("path", { class: "link", pathLength: 1 }), star: s("g", { class: "star" }, s("path", { class: "gem", d: "M0 -13 9 0 0 13 -9 0Z" }), s("path", { class: "facet", d: "M0 -13V13M-9 0H9" }), named ? s("text", { "text-anchor": "middle" }, p.slice(0, 6)) : null) };
        held.set(p, q); lines.append(q.line); stars.append(q.star);
      }
      q.line.setAttribute("d", `M${x.toFixed(1)} ${y.toFixed(1)}L0 0`);
      q.star.querySelector("text")?.setAttribute("y", y > 0 ? "30" : "-21");
      q.star.setAttribute("transform", `translate(${x.toFixed(1)} ${y.toFixed(1)})`);
    });
    svg.setAttribute("aria-label", `Connected to ${n} computers`);
  };
  const age = (): void => { chain.querySelectorAll<HTMLElement>("[data-ms]").forEach((e) => text(e, ago(Math.max(0, Math.floor((Date.now() - Number(e.dataset["ms"])) / 1000))))); };
  const cube = (b: Block): HTMLElement => {
    const n = Math.min(100, Math.max(b.total, b.signers.length)), parts = Array.from({ length: n }, (_, i) => {
      const a = (i / n) * TAU - Math.PI / 2, g = Math.min(0.180, 0.700 / n), a1 = a + g, a2 = a + TAU / n - g;
      const p = (r: number, t: number): string => `${(r * Math.cos(t)).toFixed(2)} ${(r * Math.sin(t)).toFixed(2)}`;
      return n === 1 ? s("circle", { class: "part on", r: 24, fill: "none" }) : s("path", { class: `part ${i < b.signers.length ? "on" : ""}`, d: `M${p(24, a1)}A24 24 0 0 1 ${p(24, a2)}` });
    });
    return h("li", { title: `${b.signers.length} of ${b.total} signatures` },
      s("svg", { viewBox: "-32 -32 64 64", "aria-hidden": "true" }, s("circle", { class: "rim", r: 30 }), ...parts, s("circle", { class: "rim", r: 18 }), s("path", { class: "gem", d: "M0 -11 7.500 0 0 11 -7.500 0Z" })),
      h("div", null, h("strong", null, `Block ${count(b.height)}`), h("p", null, `${b.signers.length} of ${b.total} signed${b.tookMs === null ? "" : `, ${(b.tookMs / 1000).toFixed(1)} s`}`), h("p", { "data-ms": String(b.ms) })));
  };
  let ready = false;
  const off = pulses((p) => {
    if (p.what === "joined") { if (!named) { named = true; peers = []; } if (!peers.includes(p.peer)) peers = [...peers, p.peer]; draw(); }
    else if (p.what === "left") { peers = peers.filter((x) => x !== p.peer); draw(); }
    else {
      const b = p as Block;
      seen = [b, ...seen.filter((x) => x.height !== b.height)].sort((a, b) => b.height - a.height).slice(0, 4);
      const fresh = ready && !calm() && Date.now() - p.ms < 5000;
      put(chain, ...seen.map(cube)); age(); blocks.hidden = false;
      if (fresh) {
        chain.firstElementChild?.classList.add("new");
        waves.replaceChildren(...[...held.values()].map((q) => s("path", { class: "wave", pathLength: 1, d: q.line.getAttribute("d") })));
        svg.classList.remove("struck"); void svg.getBoundingClientRect(); svg.classList.add("struck");
      }
    }
  });
  window.setTimeout(() => { ready = true; }, 400);
  blocks.hidden = true;
  const stop = ticker(1000, age);
  el.append(blocks);
  return {
    el,
    set(n) {
      node = n; svg.dataset["state"] = node.phase;
      // Without names: as many as the app counts, and nothing said about them.
      if (!named && peers.length !== n.peers) { peers = Array.from({ length: n.remote ? 0 : n.peers }, (_, i) => `#${i}`); draw(); }
    },
    stop() { off(); stop(); },
  };
}
