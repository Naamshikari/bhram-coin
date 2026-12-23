// Which computer this wallet asks, and what that computer knows: the ones it
// talks to, and the blocks as they come in. A mark in a block's seal is one
// validator, lit where its signature is in the block.
import { LOCAL_NODE, localHelp, saveNode } from "../lib/chosen-node.ts";
import { h, put, svg as s, text } from "../lib/dom.ts";
import { amount, count, many } from "../lib/format.ts";
import { NodeClient, NodeError, type BlockView, type Voting } from "../lib/rpc.ts";
import { call } from "./client.ts";
import { ago } from "./dial.ts";
import { medal } from "./emblem.ts";
import { calm, live, people, ticker } from "./live.ts";
import { app, now, words } from "./state.ts";
import { field, form, onLeave, onRefresh, page, pairs, press, section } from "./ui.ts";
import { blockSeal } from "../lib/block-seal.ts";

const TAU = Math.PI * 2;
/** Asks a node who it is and whether it takes payments from this site; then uses it. */
export async function useNode(address: string): Promise<void> {
  const t = await call("try_node", address), c = new NodeClient(t.url, () => Promise.resolve(t.status)), st = await c.status();
  if (st.network !== __NETWORK_ID__) throw new NodeError("OTHER_NETWORK", `This node belongs to another network (${st.network}).`, true);
  if (__GENESIS__ !== null && st.genesis !== null && st.genesis !== __GENESIS__) throw new NodeError("OTHER_NETWORK", "This node follows a network with the same name but another beginning.", true);
  saveNode(t.url); Object.assign(now, { node: t.url, pays: t.pays, status: st, synced: false, nodeSays: "" });
  await call("set_node", t.url); live.use(t.url);
}

function sky(): { el: SVGElement; set(ids: string[], n: number): void; beat(): void } {
  const lines = s("g"), stars = s("g"), waves = s("g"), core = medal("home");
  for (const [k, v] of Object.entries({ x: -46, y: -46, width: 92, height: 92 })) core.setAttribute(k, String(v));
  let far = "";
  for (let i = 0; i < 180; i++) { const a = (i / 180) * TAU, r = i % 15 ? 202 : 196; far += `M${(206 * Math.cos(a)).toFixed(1)} ${(206 * Math.sin(a)).toFixed(1)}L${(r * Math.cos(a)).toFixed(1)} ${(r * Math.sin(a)).toFixed(1)}`; }
  const el = s("svg", { class: "sky-map", viewBox: "-215 -215 430 430", role: "img", "aria-label": "Your node" }, s("path", { class: "marks", d: far }), s("circle", { class: "orbit", r: 150 }), s("circle", { class: "orbit", r: 98 }), lines, waves, stars, core);
  let drawn = "?", ways: string[] = [];
  return { el,
    set(ids, n) {
      const key = `${n}|${ids.join()}`; if (key === drawn) return; drawn = key;
      const k = Math.min(40, n), spots = Array.from({ length: k }, (_, i) => { const a = (i / Math.max(1, k)) * TAU - Math.PI / 2 + 0.3, r = i % 2 ? 150 : 128; return [r * Math.cos(a), r * Math.sin(a)] as const; });
      ways = spots.map(([x, y]) => `M${x.toFixed(1)} ${y.toFixed(1)}L0 0`);
      lines.replaceChildren(...ways.map((d) => s("path", { class: "link", pathLength: 1, d })));
      stars.replaceChildren(...spots.map(([x, y], i) => s("g", { class: "star", transform: `translate(${x.toFixed(1)} ${y.toFixed(1)})` }, s("path", { class: "gem", d: "M0 -13 9 0 0 13 -9 0Z" }), s("path", { class: "facet", d: "M0 -13V13M-9 0H9" }), ids[i] ? s("text", { "text-anchor": "middle", y: y > 0 ? 30 : -21 }, ids[i]!.slice(0, 6)) : null)));
      el.setAttribute("aria-label", `Your node is connected to ${people(n)}`);
    },
    beat() { if (calm()) return; waves.replaceChildren(...ways.map((d) => s("path", { class: "wave", pathLength: 1, d }))); el.classList.remove("struck"); void el.getBoundingClientRect(); el.classList.add("struck"); },
  };
}

export function nodes(): void {
  const u = field("Node address", { inputmode: "url", autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "https://node.example", value: now.node ?? "" }, "A node sees your IP address and which address you ask about. It never gets your keys. It could hide payments from you, so pick one you trust, best of all your own.");
  const use = async (a: string): Promise<void> => { await useNode(a); app.go("node"); void app.refresh(); };
  const map = sky(), facts = h("div"), chain = h("ol", { class: "chain" }), told = h("p", { class: "hint after" });
  page("node", "Nodes", "The wallet asks one node about your coins and hands your payments to it. This page is not a node itself.",
    now.node === null ? null : h("div", { class: "sky" }, map.el, h("div", null, h("h2", { class: "form-title" }, "Latest blocks"), chain)), now.node === null ? null : h("div", null, facts, told),
    section(now.node === null ? "Choose a node" : "Use another node", h("div", { class: "narrow" }, form("Use this node", [u.row], () => use(u.input.value), u, press("Use the node on this computer", "quiet", () => use(LOCAL_NODE).catch((e: unknown) => { u.bad(`${words(e)} ${localHelp()}`); })), "Asking the node…"))));
  const c = live.client; if (!c) return;
  const seen = new Map<number, BlockView>(); let set: Voting | null = null, top = -1, busy = false, left = false;
  onLeave(() => { left = true; });
  const age = (): void => chain.querySelectorAll<HTMLElement>("[data-ms]").forEach((e) => text(e, ago(Math.max(0, Math.floor((Date.now() - Number(e.dataset["ms"])) / 1000)))));
  onLeave(ticker(1000, age));
  const draw = async (): Promise<void> => {
    if (busy) return; busy = true;
    try {
      const st = await c.status(), [peers, v] = await Promise.all([c.peers().catch(() => null), set ?? c.validators().catch(() => null)]);
      if (left) return;
      now.status = st; set = v;
      const n = peers?.count ?? st.peers ?? 0; map.set(peers?.ids ?? [], n);
      if (st.height !== null && st.height !== top) {
        const fresh = top >= 0; top = st.height;
        for (let k = 0; k < 4 && top - k >= 0; k++) if (!seen.has(top - k)) { const b = await c.block(top - k).catch(() => null); if (left) return; if (b) seen.set(b.height, b); }
        const list = [...seen.values()].sort((a, b) => b.height - a.height).slice(0, 4), voters = set?.list.filter((x) => x.weight !== null && x.weight !== "0") ?? [];
        put(chain, ...list.map((b) => h("li", null, blockSeal(b, voters), h("div", null, h("strong", null, `Block ${count(b.height)}`), h("p", null, b.signers === null ? many(b.txs.length, "entry", "entries") : `${count(b.signers.length)}${voters.length ? ` of ${count(voters.length)}` : ""} signed`), b.timeMs === null ? null : h("p", { "data-ms": String(b.timeMs) })))));
        age(); if (fresh) { chain.firstElementChild?.classList.add("new"); map.beat(); }
      }
      put(facts, pairs(["Address", now.node], ["Connected to", n ? people(n) : "Nobody"], ["State", st.message ?? st.health], ["Block", st.height === null ? null : count(st.height)], ["Waiting payments", st.waiting === null ? null : count(st.waiting)], ["Version", st.version], ["Validators", set ? `${count(set.list.filter((x) => x.weight !== "0").length)}${set.needed && set.total ? `; ${amount(set.needed)} of ${amount(set.total)} must agree` : ""}` : null], ["Takes payments from this site", now.pays ? "Yes" : "No"]));
      text(told, live.detailed ? "This node runs on your computer, so it tells every step of your payments." : "A node elsewhere does not say which way a payment went or when each validator voted. This page then shows only what stands in the blocks.");
    } catch (e) { if (!left) put(facts, h("p", { class: "note-bad", role: "alert" }, words(e))); } finally { busy = false; }
  };
  onRefresh(() => void draw());
}
