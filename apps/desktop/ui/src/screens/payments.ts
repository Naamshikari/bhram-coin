// The list of payments, shared by Home and History, and its detail view.
import type { Payment } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, count, fullDate, groups, incoming, paymentTitle, short, when } from "../format.ts";
import { button, copy, dialog } from "../ui.ts";

const STATE: Record<Payment["state"], string> = {
  draft: "Not sent yet", pending: "Waiting for approval", final: "Final", refused: "Refused",
};

export function row(p: Payment): HTMLElement {
  const sign = incoming(p) ? "+" : "";
  const who = p.other ? short(p.other) : "";
  const sub = p.state === "final" ? when(p.timeMs) : STATE[p.state];
  return h("li", null, h("button", { type: "button", class: `pay ${p.state}`, onclick: () => details(p) },
    h("span", { class: "dot", "aria-hidden": "true" }),
    h("span", { class: "what" }, h("strong", null, paymentTitle(p)), h("span", null, who)),
    h("span", { class: "when" }, sub),
    h("span", { class: "sum" }, `${sign}${amount(p.amount)}`)));
}

/** Re-draws only when something changed, so focus is not lost each tick. */
export function list(empty: HTMLElement): { el: HTMLElement; set(items: Payment[]): void } {
  const el = h("div");
  let last = "";
  return {
    el,
    set(items) {
      const key = JSON.stringify(items);
      if (key === last) return;
      last = key;
      const focused = el.contains(document.activeElement)
        ? [...el.querySelectorAll("button")].indexOf(document.activeElement as HTMLButtonElement) : -1;
      put(el, items.length ? h("ul", { class: "pays" }, ...items.map(row)) : empty);
      if (focused >= 0) el.querySelectorAll("button")[focused]?.focus();
    },
  };
}

export function addressBlock(address: string): HTMLElement {
  // Read as one address by a screen reader, seen as groups of four.
  return h("p", { class: "address", "aria-label": address },
    ...groups(address).map((g) => h("span", { "aria-hidden": "true" }, g)));
}

function details(p: Payment): void {
  const line = (k: string, v: string): HTMLElement | null =>
    v ? h("div", null, h("dt", null, k), h("dd", null, v)) : null;
  dialog(paymentTitle(p), () => [
    h("p", { class: "big" }, `${incoming(p) ? "+" : ""}${amount(p.amount)}`, h("span", null, " BHRAM")),
    ...(p.reason ? [h("p", { class: p.state === "refused" ? "problem" : "note" }, p.reason)] : []),
    ...(p.other ? [h("h3", null, incoming(p) ? "From" : "To"), addressBlock(p.other)] : []),
    h("dl", { class: "facts" },
      line("State", STATE[p.state]),
      line("Time", p.timeMs === null ? "" : fullDate(p.timeMs)),
      line("Fee", p.fee === "0" ? "" : `${amount(p.fee)} BHRAM`),
      line("Block", p.height === null ? "" : count(p.height))),
    h("div", { class: "actions" }, button("Copy payment number", "plain", () => copy(p.id, "Payment number copied"))),
  ]);
}
