import { call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { amount, bytes, count, nodeLine, people, short, when } from "../format.ts";
import { sky } from "../sky.ts";
import { type Ctx, type Screen, button, copy, facts, field, head, onEnter, problem, say, toggle } from "../ui.ts";
import { kept } from "./duty.ts";
import { partsPart, rulesPart } from "./rules.ts";

/** The key is long; its ends and the place are what people compare. */
const brief = (p: string): string => { const [id = "", at = ""] = p.split("@"); return at ? `${short(id)} at ${at}` : short(id); };

export function node(ctx: Ctx): Screen {
  const n = (): ReturnType<Ctx["view"]>["node"] => ctx.view().node;
  const net = (): ReturnType<Ctx["view"]>["network"] => ctx.view().network;
  const map = sky();
  const line = h("p", { class: "lead", role: "status" });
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
    ["Validators", () => { const x = net(); return x ? `${count(x.validators)}, more than two thirds approve each block` : "—"; }],
    ["Coins in existence", () => { const x = net(); return x ? `${amount(x.minted)} of ${amount(x.cap)}` : "—"; }],
    ["Destroyed with fees", () => { const x = net(); return x ? amount(x.burned) : "—"; }],
    ["Name", () => net()?.id ?? "—"],
    ["Network number", () => ctx.view().networkNumber ?? "—"],
    ["Official", () => { const o = ctx.view().official; return o === null ? "There is no official network yet" : o ? "Yes" : "NO"; }],
  ]);

  const bad = problem();
  const add = field("Connect to someone", { placeholder: "Paste their computer's address" },
    "One is enough; BHRAM finds the others through it. Computers in the same home find each other without this.");
  const peers = h("ul", { class: "plain" });
  const draw = (): void => {
    const list = ctx.settings().peers;
    put(peers, ...list.map((p) => h("li", null, h("span", { title: p }, brief(p)), button("Remove", "quiet", async () => {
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

  const inviteBad = problem();
  const invite = h("div", { class: "row" }, h("div", null, h("strong", null, "Invite someone"),
    h("p", { class: "hint" }, "Send them the invitation. With it their BHRAM joins this network and finds this computer. It says nothing about your wallet."), inviteBad.el),
  h("div", { class: "actions tight" },
    button("Copy invitation", "plain", async () => { await copy(await call("network_invite", {}), "Invitation copied"); }, inviteBad),
    button("Save as file", "quiet", async () => { if (await call("network_invite_save", {})) say("Invitation saved"); }, inviteBad)));
  const mineText = h("strong"), share = h("div", { class: "row" }, h("div", null, mineText,
    h("p", { class: "hint" }, "Give this to a friend so their BHRAM can connect to yours. It says nothing about your wallet.")),
  button("Copy", "plain", () => copy(n().address ?? "", "Address copied")));
  const doorBad = problem(), ways = h("select", { id: "visitors", "aria-describedby": "visitors-d" },
    ...([["", "Off"], ["tor", "By Tor"], ["nym", "By Nym"], ["tor,nym", "By both"]] as const).map(([v, t]) => h("option", { value: v }, t)));
  ways.value = ctx.settings().visitors.join();
  ways.addEventListener("change", () => {
    const visitors = ways.value.split(",").filter((x) => x === "tor" || x === "nym");
    doorBad.set("");
    call("settings_save", { change: { visitors } }).then((x) => { ctx.setSettings(x); }, (e: unknown) => {
      ways.value = ctx.settings().visitors.join(); doorBad.set(e instanceof Error ? e.message : String(e));
    });
  });
  const doors = h("div"), hidden = h("div", null, h("div", { class: "row" }, h("div", null, h("label", { for: "visitors" }, "Let others reach my node by Tor or Nym"),
    h("p", { class: "hint", id: "visitors-d" }, "Friends can then use your node without seeing where it is, and your node does not see where they are. They can read the chain and send payments, nothing of yours. Nym sends filler all the time, up to 8 MB a minute."), doorBad.el), ways), doors);
  const records = facts([["Old records kept here", () => kept(ctx.view())]]);
  const parts = partsPart(), rules = rulesPart(ctx, true);
  let drawn = "?";
  return {
    leave: map.stop,
    el: h("section", { class: "wide", "aria-label": "Nodes" }, head("Nodes",
      "BHRAM has no central server. This computer checks every block itself and talks to others directly, or through an encrypted relay where a router is in the way.", "node"),
    map.el, line, mine.el, records.el,
    help.el,
    h("h2", null, "Connections"), invite, share, peers, h("div", { class: "inline" }, add.el, go), bad.el, hidden,
    h("h2", null, "The whole network"), all.el, parts.el, rules.el),
    update(v) {
      map.set(v.node);
      text(line, v.node.phase === "failed" ? v.node.message ?? "Stopped" : nodeLine(v.node));
      show(invite, !v.node.remote);
      show(share, v.node.address !== null);
      text(mineText, "This computer's address");
      help.set(v.node.helping);
      mine.update(); all.update(); parts.set(v); rules.set(v); records.update(); show(records.el, (v.duty?.asked ?? 0) > 0);
      show(hidden, v.ready.nym && !v.node.remote);
      const key = JSON.stringify([v.node.visitors, v.node.hiddenAddresses]);
      if (key !== drawn) {
        drawn = key;
        const name = (w: string): string => (w === "tor" ? "Tor" : "Nym");
        put(doors, ...v.node.visitors.map((w) => {
          const at = v.node.hiddenAddresses.find((x) => x[0] === w)?.[1];
          return h("div", { class: "row" }, h("div", null, h("strong", null, `Your node's ${name(w)} address`),
            h("p", { class: "hint", title: at ?? "" }, at ? `${at.slice(0, 22)}…${at.slice(-12)}` : `${name(w)} is getting ready. This can take some minutes.`)),
          at ? button("Copy", "plain", () => copy(at, "Address copied")) : null);
        }));
      }
    },
  };
}
