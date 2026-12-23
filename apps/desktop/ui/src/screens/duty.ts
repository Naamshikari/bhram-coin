// The staker's duty: keep old records and show them when asked. The figures
// are this node's own; without them nothing is drawn.
import type { DutyView, View } from "../api.ts";
import { h, put, show } from "../dom.ts";
import { piecesRing } from "../figures.ts";
import { amount, bytes, count, fullDate } from "../format.ts";
import { facts } from "../ui.ts";

const round = (d: DutyView): string => d.asked === 0 ? "Not asked in this round"
  : d.answered === d.asked ? "Answered in this round"
    : d.answered + d.able >= d.asked ? "Asked in this round, the answer is on its way" : "Asked in this round, but this computer lacks the record";
const CHECK = { none: "No old proof in this round", waiting: "One is being checked", done: "One checked in this round", wrong: "The last check was wrong" } as const;

/** For the list on Nodes. */
export function kept(v: View): string {
  const p = v.duty?.pieces;
  return p ? `${count(p.held)} pieces, ${bytes(p.bytes)}` : v.duty ? round(v.duty) : "—";
}

export function dutyPart(view: () => View): { el: HTMLElement; set(v: View): void } {
  const d = (): DutyView | null => view().duty, p = (): NonNullable<DutyView["pieces"]> | null => d()?.pieces ?? null;
  const base = facts([
    ["Question of the network", () => { const x = d(); return x ? round(x) : "—"; }],
    ["Paid for it so far", () => { const x = d()?.earned; return x == null ? "—" : `${amount(x)} BHRAM`; }],
  ]);
  const more = facts([
    ["Pieces that belong here", () => count(p()?.needed ?? 0)],
    ["Pieces that are here", () => { const x = p(); return x ? `${count(x.held)}, ${bytes(x.bytes)}` : "—"; }],
    ["Old proofs checked again", () => { const x = p(); return x ? CHECK[x.check] : "—"; }],
  ]);
  const ring = h("div"), lead = h("p", { class: "quiet" }), unpaid = h("p", { class: "problem free" });
  const el = h("div", null, h("h2", null, "Keeping the records"), h("div", { class: "keep" }, h("div", null, lead, more.el, base.el, unpaid), ring));
  let columns = -1;
  return { el, set(v) {
    const x = v.duty?.pieces ?? null;
    show(el, v.duty !== null && (v.duty.asked > 0 || v.duty.earned !== "0" || x !== null));
    show(more.el, x !== null); show(ring, x !== null);
    put(lead, x ? `Old records are cut into 96 columns each round. Any 32 give everything back, so no computer keeps it all. Your stake keeps ${count(x.columns)}.`
      : "Once a round the network asks each stake for one old record. Who shows it is paid.");
    if (x && x.columns !== columns) { columns = x.columns; put(ring, piecesRing(columns)); }
    put(unpaid, x?.unpaidUntilMs ? `An answer from here was wrong, so this duty is not paid until ${fullDate(x.unpaidUntilMs)}.` : ""); show(unpaid, x?.unpaidUntilMs != null);
    base.update(); more.update();
  } };
}
