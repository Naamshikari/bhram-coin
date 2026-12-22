import { type LockView, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, fullDate, lockLine } from "../format.ts";
import { type Screen, amountField, button, field, head, problem, say } from "../ui.ts";
import { ask, review } from "./payments.ts";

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
  const from = field("Their address", { placeholder: "bhr1…", class: "address-in", spellcheck: "false" }, "Coins they set aside or locked for you then appear in the list above.");
  const nope = problem();
  const look = button("Look for them", "plain", async () => {
    await call("watch", { address: from.input.value });
    from.input.value = ""; say("This wallet now looks at that address too");
  }, nope);
  let last = "?";
  const go = button("Review", "primary", async () => {
    const at = new Date(date.input.value).getTime();
    if (!Number.isFinite(at)) throw new Error("Choose a date and time.");
    const d = await call("prepare", { act: { do: "lock", to: to.input.value, amount: sum.input.value, untilMs: at } });
    review("Lock payment", d, "Lock", `Nobody can move these coins before ${fullDate(at)}.`);
  }, bad);
  return {
    el: h("section", { "aria-label": "Advanced" }, head("Script payments",
      "Coins that obey a condition written in BHRAM Script. Every computer on the network enforces it; nobody can waive it, not even you."),
    h("h2", null, "Your locked payments"), locks, oops.el,
    h("h2", null, "Lock until a date"),
    h("div", { class: "narrow" }, to.el, sum.el, date.el,
      h("p", { class: "note" }, "This cannot be undone. The network uses its own clock, which can differ from yours by a few seconds."),
      bad.el, h("div", { class: "actions" }, go)),
    h("h2", null, "Coins someone locked for you"),
    h("div", { class: "narrow" }, from.el, nope.el, h("div", { class: "actions" }, look)),
    h("h2", null, "Other conditions"),
    h("p", { class: "quiet" }, "Payments against a secret, payments that need several approvals and allowances are made with the bhram command.")),
    update(v) {
      const key = JSON.stringify(v.locks);
      if (key === last) return;
      last = key;
      put(locks, v.locks.length ? h("ul", { class: "locks" }, ...v.locks.map((l) => h("li", null,
        h("div", null, h("strong", null, NAMES[l.template]), h("p", null, lockLine(l))),
        h("span", { class: "sum" }, amount(l.amount)),
        l.claimable ? ask("Claim", () => ({ do: "claim", id: l.id }), "Claim", "The coins move to your balance.", oops) : null)))
        : h("p", { class: "quiet" }, "None."));
    },
  };
}
