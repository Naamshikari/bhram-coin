// Spending limits for programs that act for you, enforced by the network.
// The program has its own wallet, so no key of yours is ever handed out.
import { call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, fullDate, short, span } from "../format.ts";
import { type Ctx, type Screen, amountField, button, dialog, field, head, meter, onEnter, problem } from "../ui.ts";
import { ask, review } from "./payments.ts";
import { pocketPart } from "./pocket.ts";

const DAY = 86_400_000;

export function budgets(ctx: Ctx): Screen {
  const bad = problem(), list = h("div"), pocket = pocketPart(ctx.view);
  bad.el.classList.add("free");
  const make = button("New limit", "primary", () => dialog("New limit", (close) => {
    const oops = problem(), name = field("Name", { placeholder: "Travel assistant", maxlength: "40" });
    const to = field("The program's address", { placeholder: "bhr1…", class: "address-in", spellcheck: "false" }, "The program has its own BHRAM wallet. Your keys stay with you.");
    const limit = amountField("May spend"), total = amountField("Set aside in all");
    const period = h("select", { id: "period" }, h("option", { value: String(DAY) }, "Every day"),
      h("option", { value: String(7 * DAY) }, "Every week"), h("option", { value: String(30 * DAY) }, "Every 30 days"));
    const ends = field("Last day", { type: "date" }, "Leave empty for no end.");
    const only = field("May only pay", { placeholder: "Anyone", class: "address-in", spellcheck: "false" }, "To restrict it, enter one or more addresses with spaces between them.");
    const go = button("Review", "primary", async () => {
      const at = ends.input.value ? new Date(`${ends.input.value}T23:59:59`).getTime() : null;
      const d = await call("prepare", { act: { do: "budget", name: name.input.value, to: to.input.value, limit: limit.input.value,
        total: total.input.value, periodMs: Number(period.value), endsMs: at, only: only.input.value } });
      close(); review("New limit", d, "Set limit", "This amount leaves your balance now. Stop it at any time to get back what is left. The program finds it by your address.");
    }, oops);
    const form = h("div", null, name.el, to.el, h("div", { class: "pair" }, limit.el, h("div", { class: "field" }, h("label", { for: "period" }, "Renews"), period)),
      total.el, h("div", { class: "pair" }, ends.el, only.el), oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  }));
  let last = "";
  return {
    leave: pocket.stop,
    el: h("section", { "aria-label": "Limits" },
      head("Limits", "Let an AI agent or another program pay for you, up to a limit. The network enforces the limit, so a mistaken or stolen program cannot go past it.", "budgets"),
      pocket.el, h("div", { class: "actions first" }, make), h("h2", null, "Your limits"), list, bad.el, h("h2", null, "What a program can do"),
      h("dl", { class: "terms" },
        h("div", null, h("dt", null, "It needs"), h("dd", null, h("p", null, "Its own BHRAM wallet, and your address to find the limit. Never give it your words or password."))),
        h("div", null, h("dt", null, "It can"), h("dd", null, h("p", null, "Pay up to the limit in each period, without asking you first. Unless you name who it may pay, it can pay anyone, itself included."))),
        h("div", null, h("dt", null, "It cannot"), h("dd", null, h("p", null, "Spend more, reach the rest of your balance, or keep going after you stop it. What it has already paid does not come back."))))),
    update(v) {
      pocket.set(v);
      const k = JSON.stringify(v.budgets);
      if (k === last) return;
      last = k;
      put(list, v.budgets.length ? h("ul", { class: "locks" }, ...v.budgets.map((b) => {
        // Only a drawing; the sum itself comes from the network's rules.
        const share = b.ended ? 0 : Math.min(100, Number((BigInt(b.left) * 1000n) / (BigInt(b.limit) || 1n)) / 10);
        return h("li", null, h("div", null, h("strong", null, b.name || short(b.to)),
          meter(share / 100, `${Math.round(share)}% of the limit left`),
          h("p", null, b.ended ? "Ended. Take back what is left." : `${amount(b.left)} of ${amount(b.limit)} left, renews every ${b.periodMs === DAY ? "day" : span(b.periodMs)}${b.endsMs ? `, until ${fullDate(b.endsMs)}` : ""}${b.payees ? `, pays only ${b.payees === 1 ? "one address" : `${b.payees} addresses`}` : ""}`)),
        h("span", { class: "sum" }, amount(b.total), h("small", null, " set aside")),
        ask(b.ended ? "Take back" : "Stop", () => ({ do: "stopbudget", id: b.id }), b.ended ? "Take back" : "Stop", "It can no longer pay anyone. What is left comes back to your balance.", bad));
      })) : h("p", { class: "quiet" }, "None yet."));
    },
  };
}
