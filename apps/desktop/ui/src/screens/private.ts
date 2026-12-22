// Private payments. The screen is complete; it stays an explanation until
// the pool is connected (view.ready.private).
import { type Act, call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { amount, split } from "../format.ts";
import { type Ctx, type Screen, UNREVIEWED, amountField, button, copy, dialog, facts, field, head, notReady, onEnter, problem } from "../ui.ts";
import { addressBlock, review } from "./payments.ts";

export function hidden(ctx: Ctx): Screen {
  const on = ctx.view().ready.private;
  const el = h("section", { "aria-label": "Private" },
    head("Private", "Coins you move here can be paid without showing who paid, who was paid or how much. Moving coins in and out is public, amount included."));
  const limits = h("dl", { class: "terms" },
    h("div", null, h("dt", null, "Hidden"), h("dd", null, h("p", null, "Sender, receiver and amount of payments inside."))),
    h("div", null, h("dt", null, "Not hidden"), h("dd", null, h("p", null, "What goes in and what comes out. If you put in 137.5 and take out 137.5 a minute later, anyone can connect the two. Wait, and use round amounts."))),
    h("div", null, h("dt", null, "Checked"), h("dd", null, h("p", null, "The total inside is public. It can never pay out more than was paid in, whatever happens inside."), h("p", null, UNREVIEWED))));
  if (!on) {
    el.append(notReady("Your wallet cannot use the private pool yet."), limits);
    return { el };
  }

  const ask = (title: string, lead: string, verb: string, act: (to: string, amount: string) => Act, to = false): void =>
    dialog(title, (close) => {
      const bad = problem(), sum = amountField("Amount");
      const who = field("To", { placeholder: "Private address", class: "address-in" });
      const go = button("Review", "primary", async () => {
        const d = await call("prepare", { act: act(who.input.value, sum.input.value) });
        close(); review(title, d, verb);
      }, bad, "Making the proof");
      const form = h("div", null, h("p", null, lead), to ? who.el : null, sum.el, bad.el, h("div", { class: "actions" }, go));
      onEnter(form, () => go);
      return [form];
    });
  const whole = h("span"), part = h("span", { class: "part" });
  const mine = h("div");
  let shown = "";
  const f = facts([
    ["In the whole pool", () => `${amount(ctx.view().hidden?.pool ?? "")} BHRAM`],
    ["Making a proof here takes", () => { const n = ctx.view().hidden?.proofSecs; return n ? `about ${n} seconds` : "a few seconds, not measured yet"; }],
  ]);
  const out = button("Make public", "quiet", () => ask("Make public", "The amount becomes visible to everyone.", "Make public", (_, a) => ({ do: "reveal", amount: a })));
  el.append(h("h2", { class: "small" }, "Private balance"),
    h("p", { class: "balance" }, whole, part, h("span", { class: "unit" }, "BHRAM")),
    h("div", { class: "actions" },
      button("Send privately", "primary", () => ask("Send privately", "Nobody but the two of you sees this payment.", "Send", (t, a) => ({ do: "sendhidden", to: t, amount: a }), true)),
      button("Make coins private", "plain", () => ask("Make coins private", "The amount you move in is visible to everyone. What happens to it afterwards is not.", "Make private", (_, a) => ({ do: "hide", amount: a }))),
      out),
    h("h2", null, "Your private address"), mine, h("h2", null, "The pool"), f.el, h("h2", null, "What it hides"), limits);
  return {
    el,
    update(v) {
      const b = split(v.hidden?.balance ?? "");
      text(whole, b.whole); text(part, b.part ? `.${b.part}` : "");
      show(out, (v.hidden?.balance ?? "0") !== "0");
      f.update();
      const a = v.hidden?.address ?? "";
      if (a !== shown) {
        shown = a;
        put(mine, addressBlock(a), h("div", { class: "actions" }, button("Copy private address", "plain", () => copy(a, "Private address copied"))));
      }
    },
  };
}
