// Spending limits for programs that act for you, enforced by the network.
import { type BudgetView, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, fullDate, span } from "../format.ts";
import { type Ctx, type Screen, UNREVIEWED, amountField, button, copy, dialog, field, head, notReady, onEnter, problem } from "../ui.ts";
import { ask, review } from "./payments.ts";

const DAY = 86_400_000;

async function key(b: BudgetView): Promise<void> {
  const c = await call("handover", { id: b.id });
  dialog(`Key for ${b.name}`, (close) => [
    h("p", null, "Give this to the program and to nobody else. Whoever has it can spend this budget, but never more than its limit and nothing else of yours."),
    h("p", { class: "secret" }, c.text),
    h("div", { class: "actions" }, button("Copy key", "primary", () => copy(c.text, "Key copied")), button("Done", "quiet", close)),
  ]);
}

export function budgets(ctx: Ctx): Screen {
  const el = h("section", { "aria-label": "Budgets" },
    head("Budgets", "Let an AI agent or another program pay for you, up to a limit. The network enforces the limit, so a mistaken or stolen program cannot go past it."));
  const limits = h("dl", { class: "terms" },
    h("div", null, h("dt", null, "It can"), h("dd", null, h("p", null, "Pay anyone it likes, up to the limit in each period. It does not ask you first."))),
    h("div", null, h("dt", null, "It cannot"), h("dd", null, h("p", null, "Spend more, reach the rest of your balance, or keep going after you stop it. What it has already paid does not come back."), h("p", null, UNREVIEWED))));
  if (!ctx.view().ready.budgets) {
    el.append(notReady("Budgets cannot be made yet."), limits);
    return { el };
  }
  const bad = problem(), list = h("div");
  bad.el.classList.add("free");
  const make = button("New budget", "primary", () => dialog("New budget", (close) => {
    const oops = problem(), name = field("Name", { placeholder: "Travel assistant", maxlength: "40" }), sum = amountField("Limit");
    const period = h("select", { id: "period" }, h("option", { value: String(DAY) }, "Every day"),
      h("option", { value: String(7 * DAY) }, "Every week"), h("option", { value: String(30 * DAY) }, "Every 30 days"));
    const ends = field("Stops by itself on", { type: "date" }, "Leave empty for no end.");
    const go = button("Review", "primary", async () => {
      if (!name.input.value.trim()) throw new Error("Give it a name, so you recognise it later.");
      const at = ends.input.value ? new Date(`${ends.input.value}T23:59:59`).getTime() : null;
      const d = await call("prepare", { act: { do: "budget", name: name.input.value.trim(), amount: sum.input.value, periodMs: Number(period.value), endsMs: at } });
      close(); review("New budget", d, "Create budget", "The limit is set aside from your balance now and filled up again each period.");
    }, oops);
    const form = h("div", null, name.el, sum.el, h("div", { class: "field" }, h("label", { for: "period" }, "Renews"), period), ends.el, oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  }));
  let last = "";
  el.append(h("div", { class: "actions first" }, make), h("h2", null, "Your budgets"), list, bad.el, h("h2", null, "What a program can do"), limits);
  return {
    el,
    update(v) {
      const k = JSON.stringify(v.budgets);
      if (k === last) return;
      last = k;
      put(list, v.budgets.length ? h("ul", { class: "locks" }, ...v.budgets.map((b) => {
        // Only a drawing; the sum itself is made by the network.
        const share = Number((BigInt(b.spent) * 1000n) / (BigInt(b.limit) || 1n)) / 10;
        return h("li", null, h("div", null, h("strong", null, b.name),
          h("div", { class: "meter", role: "img", "aria-label": `${Math.round(share)}% of the limit used` }, h("i", { style: `width:${Math.min(100, share)}%` })),
          h("p", null, b.stopped ? "Stopped" : `${amount(b.spent)} of ${amount(b.limit)} used, renews every ${span(b.periodMs)}${b.endsMs ? `, until ${fullDate(b.endsMs)}` : ""}`)),
        b.stopped ? null : button("Key", "plain", () => key(b), bad),
        b.stopped ? null : ask("Stop", () => ({ do: "stopbudget", id: b.id }), "Stop", "It can no longer pay anyone. What is left comes back to your balance.", bad));
      })) : h("p", { class: "quiet" }, "None yet."));
    },
  };
}
