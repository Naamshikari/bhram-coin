import "./site.ts";
import { byId, h, put, svg } from "../lib/dom.ts";
import { fold } from "../lib/fold.ts";
import { amount } from "../lib/format.ts";
import { NodeClient } from "../lib/rpc.ts";
import { startNode } from "../lib/chosen-node.ts";
import { startStage } from "./stage.ts";

// The coin. `live` on the page gives the scenes their length; without it
// every scene is an ordinary section with a still picture.
const page = document.documentElement, stage = byId("stage") as unknown as HTMLCanvasElement;
const laws = [...document.querySelectorAll("#laws article")];
function still(): void {
  page.classList.remove("live"); stage.hidden = true;
  for (const f of document.querySelectorAll("figure.coin")) put(f, h("img", { src: "/coin-1024.webp", width: "1024", height: "1024", alt: "" }));
}
page.classList.add("live"); stage.hidden = false;
if (!startStage(stage, (i) => laws.forEach((a, n) => a.classList.toggle("on", n === i)), still)) still();

// Five of seven, one after the other, when the reader gets there.
const votes = byId("votes");
if (page.classList.contains("live")) {
  votes.classList.add("open");
  new IntersectionObserver((seen, o) => { if (seen.some((s) => s.isIntersecting)) { votes.classList.remove("open"); o.disconnect(); } }, { threshold: .9 }).observe(votes);
}

// More payments fold the strip tighter. The proof is drawn the same.
const past = byId("past-n") as HTMLInputElement;
past.addEventListener("input", () => {
  const n = Number(past.value);
  byId("past-out").textContent = String(n);
  put(byId("fold"), ...[false, true].map((turned) => { const f = fold(n, turned); return svg("svg", { viewBox: f.box, class: turned ? "tall" : "wide" }, ...f.shapes.map((o) => svg(o.tag, o.at))); }));
});
byId("past").hidden = false;

// How many coins exist: only from a node of this very network that answered just now.
const url = __NETWORK_OPEN__ && __GENESIS__ !== null ? startNode() : null;
if (url) void (async () => {
  const node = new NodeClient(url), [status, supply] = await Promise.all([node.status(), node.supply()]);
  if (status.network !== __NETWORK_ID__ || status.genesis !== __GENESIS__ || supply.issued === null) return;
  const now = byId("now"); now.textContent = `${amount(supply.issued)} exist now.`; now.hidden = false;
})().catch(() => { /* say nothing */ });
