// The staker's duty: keep old records and show them when asked. The figures
// are this node's own; without them nothing is drawn.
import { type DutyView, type View, call } from "../api.ts";
import { h, put, show } from "../dom.ts";
import { piecesRing } from "../figures.ts";
import { bytes, count } from "../format.ts";
import { button, facts, problem } from "../ui.ts";
import { review } from "./payments.ts";

const round = (d: DutyView): string => d.asked === 0 ? "Not asked in this round"
  : d.answered === d.asked ? "Answered in this round"
    : d.answered + d.able >= d.asked ? "Asked in this round, not answered yet" : "Asked in this round, but this computer does not answer for every stake";

/** For the list on Nodes. */
export function kept(v: View): string {
  const p = v.duty?.pieces;
  return p ? `${count(p.held)} pieces, ${bytes(p.bytes)}` : v.duty ? round(v.duty) : "—";
}

export function dutyPart(view: () => View): { el: HTMLElement; set(v: View): void } {
  const d = (): DutyView | null => view().duty, p = (): NonNullable<DutyView["pieces"]> | null => d()?.pieces ?? null;
  const base = facts([
    ["Question of the network", () => { const x = d(); return x ? round(x) : "—"; }],
  ]);
  const more = facts([
    ["Pieces that belong here", () => count(p()?.needed ?? 0)],
    ["Pieces that are here", () => { const x = p(); return x ? `${count(x.held)}, ${bytes(x.bytes)}` : "—"; }],
  ]);
  const ring = h("div"), lead = h("p", { class: "quiet" }), why = h("p"), bad = problem(), alone = h("div", { class: "notice" }, why, button("Let this computer answer", "plain", async () => {
    const x = d(), id = x?.silent[0] ?? x?.elsewhere[0];
    if (id) review(await call("prepare", { act: { do: "duty", position: id, on: true } }), "Let it answer");
  }, bad));
  const el = h("div", null, h("h2", null, "Keeping the records"), h("div", { class: "keep" }, h("div", null, lead, more.el, base.el, alone, bad.el), ring));
  let columns = -1;
  return { el, set(v) {
    const x = v.duty?.pieces ?? null, mine = x?.columns ?? 0;
    show(el, v.duty !== null);
    show(more.el, x !== null); show(ring, mine > 0);
    put(lead, `Old records are cut into 96 columns each round. Any 32 give everything back, so no computer keeps it all.${mine ? ` Your stake keeps ${count(mine)}.` : ""}`);
    if (mine !== columns) { columns = mine; put(ring, piecesRing(columns)); }
    put(why, v.duty?.silent.length ? "Nobody answers for one of your stakes, so it earns nothing."
      : v.duty?.elsewhere.length ? "Another computer answers for one of your stakes. If you no longer use that one, the stake earns nothing." : "");
    show(alone, (v.duty?.silent.length ?? 0) + (v.duty?.elsewhere.length ?? 0) > 0);
    base.update(); more.update();
  } };
}
