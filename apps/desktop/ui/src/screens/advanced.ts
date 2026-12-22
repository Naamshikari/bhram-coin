import { type LockView, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount } from "../format.ts";
import { type Screen, amountField, button, field, head, problem, say } from "../ui.ts";

const NAMES: Record<LockView["template"], string> = {
  timelock: "Not before a date", hashlock: "Against a secret", multi_key: "Several approvals", allowance: "Allowance",
};

export function advanced(): Screen {
  const bad = problem(), oops = problem();
  oops.el.classList.add("free");
  const to = field("To", { placeholder: "bhr1…", class: "address-in" }, "Leave empty to lock coins for yourself.");
  const sum = amountField("Amount");
  const date = field("Can be spent from", { type: "datetime-local" });
  const locks = h("div");
  let last = "?";
  const go = button("Lock payment", "primary", async () => {
    const at = new Date(date.input.value).getTime();
    if (!Number.isFinite(at)) throw new Error("Choose a date and time.");
    await call("lock_until", { to: to.input.value, amount: sum.input.value, untilMs: at });
    to.input.value = ""; sum.input.value = ""; say("Waiting for approval");
  }, bad, "Signing");
  return {
    el: h("section", { "aria-label": "Advanced" }, head("Script payments",
      "Coins that obey a condition written in BHRAM Script. Every computer on the network enforces it; nobody can waive it, not even you."),
    h("h2", null, "Your locked payments"), locks, oops.el,
    h("h2", null, "Lock until a date"),
    h("div", { class: "narrow" }, to.el, sum.el, date.el,
      h("p", { class: "note" }, "This cannot be undone. The network uses its own clock, which can differ from yours by a few seconds."),
      bad.el, h("div", { class: "actions" }, go)),
    h("h2", null, "Other conditions"),
    h("p", { class: "quiet" }, "Payments against a secret, payments that need several approvals and allowances are made with the bhram command. When one can be claimed by this wallet, it appears in the list above.")),
    update(v) {
      const key = JSON.stringify(v.locks);
      if (key === last) return;
      last = key;
      put(locks, v.locks.length ? h("ul", { class: "locks" }, ...v.locks.map((l) => h("li", null,
        h("div", null, h("strong", null, NAMES[l.template]), h("p", null, l.summary)),
        h("span", { class: "sum" }, amount(l.amount)),
        l.claimable ? button("Claim", "plain", async () => { await call("lock_claim", { id: l.id }); say("Waiting for approval"); }, oops, "Signing") : null)))
        : h("p", { class: "quiet" }, "None."));
    },
  };
}
