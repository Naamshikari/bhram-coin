import "./site.ts";
import { byId, put, svg } from "../lib/dom.ts";
import { fold } from "../lib/fold.ts";
import { millions } from "../lib/format.ts";
import { ring } from "../lib/ring.ts";
import { NodeClient } from "../lib/rpc.ts";
import { startNode } from "../lib/chosen-node.ts";

const host = byId("ring");
put(host, ring(0));

// More payments fold the strip tighter. The proof is drawn the same.
const past = byId("past-n") as HTMLInputElement;
past.addEventListener("input", () => {
  const n = Number(past.value);
  byId("past-out").textContent = String(n);
  put(byId("fold"), ...[false, true].map((turned) => { const f = fold(n, turned); return svg("svg", { viewBox: f.box, class: turned ? "tall" : "wide" }, ...f.shapes.map((o) => svg(o.tag, o.at))); }));
});
byId("past").hidden = false;

// Gold marks only once the network runs, and only from a node of that same
// network that answered just now. Before that there are none, whatever a
// node on somebody's computer says.
const url = __NETWORK_OPEN__ && __GENESIS__ !== null ? startNode() : null;
if (url) void (async () => {
  const node = new NodeClient(url), [status, supply] = await Promise.all([node.status(), node.supply()]);
  if (status.network !== __NETWORK_ID__ || status.genesis !== __GENESIS__ || supply.issued === null) return;
  const lit = millions(supply.issued);
  put(host, ring(lit));
  byId("ring-note").textContent = `369 marks around the coin, one for each million that can ever exist. ${lit === 0 ? "Fewer than a million exist so far." : `${lit} of them, in gold, exist so far.`}`;
})().catch(() => { /* leave the marks dark */ });
