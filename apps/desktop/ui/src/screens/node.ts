import { call } from "../api.ts";
import { edge, h, put, text } from "../dom.ts";
import { amount, bytes, count, nodeLine, people, progress, when } from "../format.ts";
import { type Ctx, type Screen, button, facts, field, head, onEnter, problem, say, toggle } from "../ui.ts";

export function node(ctx: Ctx): Screen {
  const n = (): ReturnType<Ctx["view"]>["node"] => ctx.view().node;
  const net = (): ReturnType<Ctx["view"]>["network"] => ctx.view().network;
  const ring = edge(180, 90, "Progress of checking the network's history");
  const line = h("p", { class: "ring-line", role: "status" });
  const help = toggle("Help run the network",
    "Keeps BHRAM running when the window is closed, answers other computers and earns on your stake. It uses your internet connection and some disk space.",
    n().helping, async (on) => { await call("node_help", { on }); });
  const mine = facts([
    ["Connected to", () => (n().peers ? people(n().peers) : "Nobody")],
    ["Blocks checked", () => (n().target !== null && n().phase === "syncing" ? `${count(n().height)} of ${count(n().target ?? 0)}` : count(n().height))],
    ["Last block", () => when(n().lastBlockMs) || "—"],
    ["Disk space used", () => bytes(n().diskBytes)],
  ]);
  const all = facts([
    ["Validators", () => { const x = net(); return x ? `${count(x.validators)}, ${count(x.approvalsNeeded)} must approve each block` : "—"; }],
    ["Coins in existence", () => { const x = net(); return x ? `${amount(x.minted)} of ${amount(x.cap)}` : "—"; }],
    ["Destroyed with fees", () => { const x = net(); return x ? amount(x.burned) : "—"; }],
    ["Network", () => net()?.id ?? "—"],
  ]);

  const bad = problem();
  const add = field("Add a computer", { placeholder: "name or number, then :port" },
    "BHRAM finds others by itself once it knows one. Ask someone who runs it for their address.");
  const peers = h("ul", { class: "plain" });
  const draw = (): void => {
    const list = ctx.settings().peers;
    put(peers, ...list.map((p) => h("li", null, h("span", null, p), button("Remove", "quiet", async () => {
      ctx.setSettings(await call("settings_save", { change: { peers: ctx.settings().peers.filter((x) => x !== p) } }));
      draw();
    }, bad))));
  };
  const go = button("Add", "plain", async () => {
    const p = add.input.value.trim();
    if (!p) throw new Error("Type an address first.");
    ctx.setSettings(await call("settings_save", { change: { peers: [...ctx.settings().peers.filter((x) => x !== p), p] } }));
    add.input.value = ""; draw(); say("Added");
  }, bad);
  onEnter(add.el, () => go);
  draw();

  return {
    el: h("section", { "aria-label": "Node" }, head("Node",
      "BHRAM has no central server. This computer checks every block itself and talks to others directly."),
    h("div", { class: "node-top" }, h("div", { class: "ring" }, ring.el, line), mine.el),
    help.el,
    h("h2", null, "Known computers"), peers, h("div", { class: "inline" }, add.el, go), bad.el,
    h("h2", null, "The whole network"), all.el),
    update(v) {
      ring.set(progress(v.node), v.node.phase);
      text(line, v.node.phase === "failed" ? v.node.message ?? "Stopped" : nodeLine(v.node));
      help.set(v.node.helping);
      mine.update(); all.update();
    },
  };
}
