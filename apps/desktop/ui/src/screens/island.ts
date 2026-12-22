// Island: a place without internet where seven keepers decide together.
import { type View } from "../api.ts";
import { h, put, text } from "../dom.ts";
import { amount, count } from "../format.ts";
import { type Ctx, type Screen, facts, head, tabs, terms, unconnected } from "../ui.ts";

/** Seven marks, one per keeper; lit when it answers. */
function keepers(total: number, here: number): HTMLElement {
  return h("div", { class: "strikes", role: "img", "aria-label": `${here} of ${total} keepers answer` },
    ...Array.from({ length: total }, (_, i) => h("i", { class: i < here ? "on" : "" })));
}

export function island(ctx: Ctx): Screen {
  const v = (): View["island"] => ctx.view().island;
  const marks = h("div"), line = h("p", { class: "lead", role: "status" });
  const f = facts([
    ["Island", () => v()?.name ?? "—"],
    ["You have here", () => `${amount(v()?.balance ?? "")} BHRAM`],
    ["A payment needs", () => { const i = v(); return i ? `${count(i.needed)} of ${count(i.keepers)} keepers` : "—"; }],
  ]);
  let last = "";
  const el = h("section", { "aria-label": "Island" },
    head("Offline", "On an island, seven keepers on the spot confirm each payment. No internet, and no copy gets through.", "offline"),
    tabs("Ways to pay offline", [["offline", "Two people"], ["island", "Island"]], "island", ctx.go),
    ...(ctx.view().ready.island ? [h("div", { class: "statement" }, marks, line), f.el] : [unconnected()]),
    h("h2", null, "How it works"), terms(
      ["Keepers", "Seven known computers or phones at one place, such as a market or a ship. Each signs a note once and never again."],
      ["Five of seven", "Five signatures make a payment final on the island. Up to two keepers may fail or cheat without harm."],
      ["Fewer than five", "BHRAM falls back to a note between two people, with its bond and its limits. It tells you before you accept."],
      ["Back online", "Anyone who was there can bring the signatures to the network. The result is the same whoever does."]));
  return {
    el,
    update(x) {
      const i = x.island;
      if (!i) { text(line, "No island in reach."); return; }
      const key = `${i.keepers}/${i.reachable}`;
      if (key !== last) { last = key; put(marks, keepers(i.keepers, i.reachable)); }
      text(line, i.reachable >= i.needed ? `${count(i.reachable)} keepers answer. Payments here are final.` : `Only ${count(i.reachable)} keepers answer, ${count(i.needed)} are needed. Payments fall back to two-person notes.`);
      f.update();
    },
  };
}
