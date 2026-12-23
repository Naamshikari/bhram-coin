// A payment on its way, drawn from what really happened to it (live.ts).
// The note leaves your seal, other computers have it, it stands in a block
// before the validators. One pillar is one validator: its lower half lights
// when it accepts the block, the upper half when it signs for good. The beam
// above fills with the share of the vote and has a red notch where more than
// two thirds is reached; then the gate opens. A pillar whose signature never
// arrived stays dark. Steps that come too fast to see are shown in their real
// order, at most a moment later; words that matter never wait for a picture.
// The desktop app's drawing (apps/desktop/ui/src/passage.ts). A public node
// tells a browser less, so here it can also begin with "your node has it" and
// go straight to the signatures under the block.
import type { State } from "./engine.ts";
import { h, put, show, svg as s, text } from "../lib/dom.ts";
import { plate, seal } from "./engrave.ts";
import { amount, count, short } from "../lib/format.ts";
import { type Step, type Voter, calm, live, people, steps as follow, ticker } from "./live.ts";

const W = 1076, H = 372, Y = H / 2, GATE = W / 2, SEAL = 176;

function place(el: SVGElement, x: number, y: number, w: number, hgt: number): SVGElement {
  for (const [k, v] of Object.entries({ x, y, width: w, height: hgt })) el.setAttribute(k, String(v));
  return el;
}

export interface Passage { el: HTMLElement; set(state: State): void; stop(): void }

/** `height`: it was final before anybody looked, so only the end is drawn. */
export function passage(id: string, micro: string, from: string, to: string, height: number | null = null): Passage {
  const gate = s("g", { class: "gate" }), beam = s("rect", { class: "beam-fill", y: 2, height: 9, width: 0 }), notch = s("path", { class: "notch" });
  const lintel = s("rect", { class: "lintel", y: 2, height: 9 }), floor = s("rect", { class: "lintel", y: H - 11, height: 9 });
  const steps = s("path", { class: "rule faint" });
  const clip = s("rect", { y: 11, height: H - 22 });
  let pillars = new Map<string, SVGElement[]>(), voters: Voter[] = [], half = 0, needed: number | null = null;

  const build = (list: Voter[]): void => {
    voters = list;
    const n = Math.max(1, Math.min(120, list.length)), step = Math.min(30, 210 / n), most = Math.max(...list.map((v) => v.weight), 1e-9);
    half = (n * step) / 2 + 16;
    pillars = new Map();
    const kids = list.slice(0, 120).map((v, i) => {
      const w = Math.max(1, step * 0.560 * Math.sqrt(v.weight / most)), x = GATE + (i - (n - 1) / 2) * step - w / 2, cap = Math.min(4.500, step * 0.160);
      const part = (dir: 1 | -1): SVGElement => {
        const y = (q: number): number => Y + dir * q;
        const shape = `M${x} ${y(0)}V${y(168)}h${-cap}v${dir * 7}h${w + cap * 2}v${-dir * 7}h${-cap}V${y(0)}Z`;
        const flutes = w > 9 ? [0.25, 0.5, 0.75].map((q) => `M${x + w * q} ${y(0)}V${y(154)}`).join("") + `M${x} ${y(158)}h${w}M${x} ${y(163)}h${w}` : "";
        const lit = s("g", { class: "lit" }, s("path", { class: "bar", d: shape }), s("path", { class: "flute", d: flutes }));
        return s("g", { class: `half ${dir < 0 ? "up" : "down"}` }, s("path", { class: "stone", d: shape }), s("path", { class: "groove", d: flutes }), lit);
      };
      const pair = [part(1), part(-1)];
      pillars.set(v.who, pair);
      return s("g", null, ...pair);
    });
    gate.replaceChildren(...kids);
    for (const r of [lintel, floor]) { r.setAttribute("x", String(GATE - half)); r.setAttribute("width", String(half * 2)); }
    clip.setAttribute("x", String(GATE - half)); clip.setAttribute("width", String(half * 2));
    beam.setAttribute("x", String(GATE - half));
    steps.setAttribute("d", `M${GATE - half - 14} ${H - 0.500}h${half * 2 + 28}`);
  };
  build([]);
  void live.voters().then((v) => { if (alive && !all.some((x) => x.what === "included") && v.list.length) { build(v.list); needed = v.needed; drawBeam(); words(); } });

  const peers = s("g", { class: "peers" });
  const block = s("g", { class: "block" }, s("rect", { x: -13, y: -17, width: 232, height: 146, pathLength: 100 }), s("path", { d: "M-13 -17l9 -9h232l-9 9M228 -26v146l-9 9" }));
  const blockName = s("text", { class: "block-name", x: 103, y: -36, "text-anchor": "middle" });
  block.append(blockName);
  const note = s("g", { class: "note-body" },
    s("rect", { class: "paper", x: 0, y: 0, width: 206, height: 112 }),
    place(plate(206, 112, to, 0.800, "live"), 0, 0, 206, 112),
    place(seal(to), 128, 25, 62, 62),
    s("text", { x: 25, y: 68, class: "note-sum", css: { "font-size": `${Math.min(36, 150 / amount(micro).length).toFixed(1)}px` } }, amount(micro)));
  const picture = s("svg", { class: "passage-picture", viewBox: `0 0 ${W} ${H}`, "aria-hidden": "true" },
    s("path", { class: "way", d: `M${SEAL + 12} ${Y}H${W - SEAL - 12}` }), s("path", { class: "way gone", d: `M${SEAL + 12} ${Y}H${W - SEAL - 12}`, pathLength: 100 }),
    s("clipPath", { id: "gateway" }, clip),
    s("g", { class: "at-block" }, block), peers,
    s("g", { "clip-path": "url(#gateway)" }, gate), lintel, floor, steps, beam, notch,
    s("g", { class: "note-move" }, note),
    s("g", { class: "home-seal" }, s("circle", { cx: SEAL / 2, cy: Y, r: SEAL / 2 }), place(seal(from), 0, Y - SEAL / 2, SEAL, SEAL)),
    s("g", { class: "far-seal" }, s("circle", { cx: W - SEAL / 2, cy: Y, r: SEAL / 2 }), place(seal(to), W - SEAL, Y - SEAL / 2, SEAL, SEAL)));
  const left = h("p"), mid = h("p"), end = h("p");

  // The record under the picture: every step at its real time.
  const axis = h("div", { class: "axis" }), hand = h("i", { class: "axis-hand" }), marks = h("div", { class: "axis-marks" }), took = h("p", { class: "took" });
  const slow = h("button", { type: "button", class: "btn quiet", onclick: () => again() }, "Play slowly");
  put(axis, marks, hand);
  const record = h("div", { class: "record" }, axis, h("div", { class: "record-foot" }, took, slow));
  show(record, false); show(slow, false);
  const el = h("div", { class: "passage" }, picture, h("div", { class: "passage-words" }, left, mid, end), record);

  const all: Step[] = [];
  let at = 0, shownAt = 0, speed = 1, state: State = "pending", scene = "start", block_ = 0, handed = 0, node = false, alive = true;
  let first = new Set<string>(), signed = new Map<string, number>(), span = 2400, endWait = 0;

  const weight = (m: Iterable<number>): number => [...m].reduce((a, b) => a + b, 0);
  const total = (): number => weight(voters.map((v) => v.weight));
  const even = (): boolean => voters.every((v) => v.weight === voters[0]?.weight);
  const go = (to_: string): void => { scene = to_; el.dataset["scene"] = to_; };
  const drawBeam = (): void => {
    const part = total() ? weight(signed.values()) / total() : 0;
    beam.setAttribute("width", String(half * 2)); beam.style.transform = `scaleX(${part.toFixed(4)})`; beam.style.transformOrigin = `${GATE - half}px 0`;
    if (needed !== null && total()) { const x = GATE - half + (needed / total()) * half * 2; notch.setAttribute("d", `M${x} -5v23`); }
  };
  const words = (): void => {
    const n = voters.length, who = n === 1 ? "1 validator" : `${count(n)} validators`;
    text(left, scene === "start" && all.length ? "" : handed ? `Signed by you\n${people(handed)} ${handed === 1 ? "has" : "have"} it` : node ? "Signed by you\nYour node has it" : "Signed by you");
    const of = even() ? `${count(signed.size)} of ${count(n)} signed` : `${Math.floor((weight(signed.values()) / (total() || 1)) * 100)}% of the vote signed`;
    text(mid, state === "refused" ? "Refused"
      : scene === "open" || scene === "final" ? (signed.size ? `${of}, more than two thirds of the vote` : n ? "More than two thirds of the vote agreed" : "Approved")
        : scene === "again" ? "Not enough agreed on that block. The next one is on its way"
          : scene === "block" ? (signed.size ? of : first.size ? `${count(first.size)} of ${count(n)} accept the block` : `In block ${count(block_)}`)
            : n > 1 ? `${who}: more than two thirds of the vote must agree` : n === 1 ? "1 validator must agree" : "Waiting for validators");
    text(end, short(to));
  };
  const light = (who: string, stage: 1 | 2 | undefined): void => {
    const p = pillars.get(who);
    p?.[0]?.classList.add("on");
    if (stage !== 1) p?.[1]?.classList.add("on");
  };
  const dark = (): void => { first = new Set(); signed = new Map(); gate.querySelectorAll(".on").forEach((x) => x.classList.remove("on")); drawBeam(); };

  /** One step in the picture. */
  const draw = (x: Step): void => {
    switch (x.what) {
      case "proving": go("proving"); break;
      case "proved": break;
      case "signed": go("signed"); break;
      case "node": node = true; go("handed"); break;
      case "handed": {
        handed = x.peers; go("handed");
        const n = Math.min(24, x.peers);
        peers.replaceChildren(...Array.from({ length: n }, (_, i) => {
          const a = n === 1 ? 0 : (i / (n - 1) - 0.500) * Math.min(1.900, n * 0.300);
          return s("path", { class: "peer", d: "M0 -7 5 0 0 7 -5 0Z", css: { "--x": `${(Math.sin(a) * 150).toFixed(1)}px`, "--y": `${(-Math.cos(a) * 128).toFixed(1)}px` } });
        }));
        break;
      }
      case "open": el.classList.add("everywhere"); break;
      case "included":
        block_ = x.height; needed = x.needed ?? null;
        if (x.validators?.length) build(x.validators);
        text(blockName as unknown as Element, `Block ${count(x.height)}`);
        dark(); go("block"); break;
      case "vote":
        first.add(x.who);
        if (x.stage !== 1) signed.set(x.who, x.weight);
        light(x.who, x.stage); drawBeam(); break;
      case "passed": needed = x.needed; drawBeam(); go("open"); break;
      case "again": dark(); go("again"); break;
      case "final":
        if (!signed.size && x.signers) {
          if (![...pillars.keys()].some((k) => x.signers?.some((v) => v.who === k)) && x.signers.length) build(x.signers);
          for (const v of x.signers) { signed.set(v.who, v.weight); light(v.who, undefined); }
          drawBeam();
        }
        go("final"); break;
      case "refused": break;
    }
    words();
  };

  const NAMES: Partial<Record<Step["what"], (x: Step) => string>> = {
    proving: () => "Proof begun", proved: () => "Proof made", signed: () => "Signed", node: () => "At your node", handed: (x) => people((x as { peers: number }).peers),
    included: () => "In a block", passed: () => "Two thirds", final: () => "Final", again: () => "New round", refused: () => "Refused",
  };
  const t0 = (): number => all[0]?.ms ?? 0;
  const plot = (now: number): void => {
    const last = all.at(-1), over = last?.what === "final" || last?.what === "refused";
    span = Math.max(2400, over ? (last.ms - t0()) * 1.120 : now * 1.180);
    const tick = span <= 6000 ? 100 : span <= 60_000 ? 1000 : 10_000;
    axis.style.setProperty("--tick", `${((tick / span) * 100).toFixed(4)}%`); axis.style.setProperty("--ten", `${((tick * 10 / span) * 100).toFixed(4)}%`);
    hand.style.left = `${Math.min(100, (now / span) * 100).toFixed(3)}%`;
    const ends = [-100, -100];
    put(marks, ...all.slice(0, at).map((x) => {
      const p = ((x.ms - t0()) / span) * 100, name = NAMES[x.what]?.(x);
      if (!name) return x.what === "vote" ? h("i", { class: `vote s${x.stage ?? 2}`, css: { left: `${p.toFixed(3)}%` } }) : null;
      const row = p > (ends[0] as number) ? 0 : p > (ends[1] as number) ? 1 : 2;
      if (row < 2) ends[row] = p + name.length * 0.780 + 1.500;
      return h("i", { class: `mark ${x.what}`, css: { left: `${p.toFixed(3)}%` } }, row < 2 ? h("span", { class: row ? "low" : "" }, name) : null);
    }));
  };

  const run = (): void => {
    const now = Date.now();
    while (at < all.length) {
      const x = all[at] as Step, gap = at ? Math.min(1500, x.ms - (all[at - 1] as Step).ms) / speed : 0;
      if (!calm() && at && now - shownAt < gap) break;
      shownAt = at && !calm() ? Math.min(now, shownAt + gap) : now;
      at++; draw(x);
      if (at === 1) show(record, height === null);
    }
    if (!all.length) return;
    const done = at === all.length, last = all[at - 1] as Step, over = done && (last.what === "final" || last.what === "refused");
    const next = done ? Infinity : (all[at] as Step).ms - last.ms;
    plot(last.ms - t0() + (over ? 0 : Math.min(next, (now - shownAt) * speed)));
    if (over && last.what === "final" && last.tookMs !== null) text(took, live.detailed ? `Final ${(last.tookMs / 1000).toFixed(2)} seconds after you signed` : `Seen final ${(last.tookMs / 1000).toFixed(0)} seconds after you signed. This node is asked once a second and does not tell the steps between.`);
    show(slow, over && last.what === "final" && height === null && !calm());
    if (over) stopRun();
  };
  let halt: (() => void) | null = null;
  const stopRun = (): void => { halt?.(); halt = null; };
  const startRun = (): void => { halt ??= ticker(40, run); run(); };

  function again(): void {
    at = 0; speed = 0.420; handed = 0; node = false; el.classList.remove("everywhere"); el.classList.add("rewind");
    peers.replaceChildren(); dark(); go("start"); show(slow, false); words();
    // One frame without transitions, so the note is back at once.
    void el.getBoundingClientRect(); el.classList.remove("rewind");
    shownAt = Date.now(); startRun();
  }

  go("start"); drawBeam();
  const hear = (x: Step): void => { all.push(x); startRun(); };
  const off = height === null ? follow(id, hear) : () => undefined;
  if (height !== null) void live.settled(id, height).then((l) => { if (alive) l.forEach(hear); });
  return {
    el,
    set(next) {
      state = next; el.dataset["state"] = next;
      window.clearTimeout(endWait);
      // Nothing was told about the way: show only what the payment itself says.
      if (next === "final") endWait = window.setTimeout(() => { if (all.at(-1)?.what !== "final") go("final"); words(); }, all.length ? 2500 : 0);
      else if (!all.length) go("signed");
      words();
    },
    stop() { alive = false; off(); stopRun(); window.clearTimeout(endWait); },
  };
}
