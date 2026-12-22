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

// Gold marks only ever come from a node that answered just now.
const url = startNode();
if (url) void new NodeClient(url).supply().then((s) => {
  if (s.issued === null) return;
  const lit = millions(s.issued);
  put(host, ring(lit));
  byId("ring-note").textContent = `369 marks around the coin, one for each million that can ever exist. ${lit === 0 ? "Fewer than a million exist so far." : `${lit} of them, in gold, exist so far.`}`;
}).catch(() => { /* leave the marks dark */ });
