// The safe: savings that leave only after a day, to give you time to say no.
import { type Act, call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { amount, fullDate, short, span, split } from "../format.ts";
import { type Ctx, type Screen, amountField, button, dialog, field, head, onEnter, problem, terms, unconnected } from "../ui.ts";
import { door } from "../door.ts";
import { ask, review } from "./payments.ts";

export function safe(ctx: Ctx): Screen {
  const whole = h("span"), part = h("span", { class: "part" }), list = h("div"), bad = problem(), back = h("p", { class: "under" });
  bad.el.classList.add("free");
  const form = (title: string, lead: string, who: [string, string], verb: string, note: string, act: (a: string, w: string) => Act): void =>
    dialog(title, (close) => {
      const oops = problem(), sum = amountField("Amount"), to = field(who[0], { placeholder: "bhr1…", class: "address-in" }, who[1]);
      const go = button("Review", "primary", async () => {
        const d = await call("prepare", { act: act(sum.input.value, to.input.value) });
        close(); review(title, d, verb, note);
      }, oops);
      const f = h("div", null, h("p", null, lead), sum.el, to.el, oops.el, h("div", { class: "actions" }, go));
      onEnter(f, () => go);
      return [f];
    });
  const put1 = button("Put coins in", "primary", () => form("Put coins in", "They stay yours. From now on they leave only after a day.", ["Recovery address", "If someone else tries to take the coins, you send them here. Use a wallet kept somewhere else."],
    "Put in", "The recovery address cannot be changed later.", (a, w) => ({ do: "safein", amount: a, recovery: w })));
  const take = button("Take coins out", "plain", () => form("Take coins out", "They arrive after 24 hours. You can stop it at any time before.", ["To", "Leave empty for your own balance."],
    "Start the day", "Every computer with this wallet shows that coins are leaving.", (a, w) => ({ do: "safeout", amount: a, to: w })));
  let last = "?";
  const wheel = door();
  return {
    leave: wheel.stop,
    el: h("section", { class: "wide", "aria-label": "Vault" },
      head("Vault", "For savings. Coins leave only after 24 hours, and until then you can stop them, even if a thief has this computer.", "safe"),
      ...(ctx.view().ready.safe ? [h("div", { class: "hero vault" }, h("div", null, h("h2", { class: "small" }, "In the vault"), h("p", { class: "balance" }, whole, part, h("span", { class: "unit" }, "BHRAM")), back,
        h("div", { class: "actions" }, put1, take), list, bad.el), wheel.el)] : [unconnected()]),
      h("h2", null, "How it protects you"), terms(
        ["The wait", "The network itself holds the coins for a day. No program, person or stolen key can shorten it."],
        ["The stop", "One press sends the coins to the recovery address you chose when you filled the vault. It works from any computer with your wallet."],
        ["The rule", "The wait helps only if someone looks. BHRAM warns you on this computer whenever coins are leaving."])),
    update(v) {
      wheel.set(v.safe);
      const s = v.safe, b = s ? split(s.amount) : null;
      text(whole, b ? b.whole : "0"); text(part, b?.part ? `.${b.part}` : "");
      text(back, s ? `Recovery address ${short(s.recovery)}` : ""); show(take, s !== null && s.amount !== "0");
      const key = JSON.stringify([s?.leaving, Math.floor(Date.now() / 60_000)]);
      if (key === last) return;
      last = key;
      put(list, s?.leaving.length ? h("ul", { class: "locks" }, ...s.leaving.map((l) => h("li", null,
        h("div", null, h("strong", null, "Leaving the vault"), h("p", null, `To ${short(l.to)} in ${span(Math.max(60_000, l.readyMs - Date.now()))}, ${fullDate(l.readyMs)}`)),
        h("span", { class: "sum" }, amount(l.amount)),
        ask("Stop it", () => ({ do: "safestop", id: l.id }), "Stop it", "The coins go to the recovery address at once.", bad)))) : h("span"));
    },
  };
}
