import { type Payment, call } from "../api.ts";
import { h, show } from "../dom.ts";
import { type Screen, button, head, problem } from "../ui.ts";
import { list } from "./payments.ts";

export function history(): Screen {
  let older: Payment[] = [];
  let recent: Payment[] = [];
  const bad = problem();
  const pays = list(h("p", { class: "empty" }, "Payments you send and receive are listed here."));
  const draw = (): void => {
    const seen = new Set(recent.map((p) => p.id));
    pays.set([...recent, ...older.filter((p) => !seen.has(p.id))]);
  };
  const more = button("Show older", "plain", async () => {
    const last = older.at(-1) ?? recent.at(-1);
    const r = await call("history", { before: last?.id ?? null });
    older = [...older, ...r.items];
    draw(); show(more, r.more);
  }, bad);
  return {
    el: h("section", { "aria-label": "Ledger" }, head("Ledger", "Every payment of this wallet, newest first.", "history"), pays.el, h("div", { class: "actions" }, more), bad.el),
    update(v) { recent = v.payments; draw(); if (!recent.length) show(more, false); },
  };
}
