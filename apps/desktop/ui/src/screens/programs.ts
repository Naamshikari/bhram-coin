// Programs written in BHRAM Script, and coins that wait for a condition.
import { type LockView, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, fullDate, lockLine } from "../format.ts";
import { type Ctx, type Screen, amountField, button, dialog, field, head, onEnter, problem, say, terms, unconnected } from "../ui.ts";
import { ask, review } from "./payments.ts";

const NAMES: Record<LockView["template"], string> = {
  timelock: "Not before a date", hashlock: "Against a secret", multi_key: "Several approvals", allowance: "Budget for you",
};

function lockDialog(): void {
  dialog("Lock until a date", (close) => {
    const bad = problem(), to = field("To", { placeholder: "bhr1…", class: "address-in" }, "Leave empty to lock coins for yourself.");
    const sum = amountField("Amount"), date = field("Can be spent from", { type: "datetime-local" });
    const go = button("Review", "primary", async () => {
      const at = new Date(date.input.value).getTime();
      if (!Number.isFinite(at)) throw new Error("Choose a date and time.");
      const d = await call("prepare", { act: { do: "lock", to: to.input.value, amount: sum.input.value, untilMs: at } });
      close(); review("Lock until a date", d, "Lock", `Nobody can move these coins before ${fullDate(at)}, not even you.`);
    }, bad);
    const form = h("div", null, to.el, sum.el, date.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}
function watchDialog(): void {
  dialog("Find coins locked for you", (close) => {
    const bad = problem(), from = field("Their address", { placeholder: "bhr1…", class: "address-in" }, "Coins they locked or set aside for you then appear in the list.");
    const go = button("Look for them", "primary", async () => {
      await call("watch", { address: from.input.value });
      close(); say("This wallet now looks at that address too");
    }, bad);
    const form = h("div", null, from.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

export function programs(ctx: Ctx): Screen {
  const bad = problem(), locks = h("div"), mine = h("div");
  bad.el.classList.add("free");
  let last = "?", lastP = "?";
  const on = ctx.view().ready.programs;
  return {
    el: h("section", { "aria-label": "Contracts" }, head("Contracts",
      "Coins that follow rules written in BHRAM Script. Every computer on the network enforces them; nobody can waive them, not even you.", "programs"),
    ...(on ? [h("h2", { class: "top" }, "Your contracts"), mine] : [unconnected()]),
    h("h2", null, "Coins with a condition"), locks, bad.el,
    h("div", { class: "actions" }, button("Lock until a date", "plain", lockDialog), button("Find coins locked for you", "quiet", watchDialog)),
    h("h2", null, "What a contract can do"), terms(
      ["It can", "Hold coins, pay by its rules, make its own tokens and remember its own data. Its rules are public and read the same for everyone."],
      ["It cannot", "Create or copy BHRAM, reach your balance, or change its rules unless it said so from the start, with a waiting time you can see."],
      ["Before you use one", "Read what it says about itself. The network enforces a bad rule as strictly as a good one."])),
    update(v) {
      const p = JSON.stringify(v.programs);
      if (p !== lastP) {
        lastP = p;
        put(mine, v.programs.length ? h("ul", { class: "locks" }, ...v.programs.map((x) => h("li", null,
          h("div", null, h("strong", null, x.name), h("p", null, x.about), ...x.rows.map(([k, t]) => h("p", null, `${k}: ${t}`))),
          h("span", { class: "sum" }, amount(x.holds))))) : h("p", { class: "quiet" }, "None yet."));
      }
      const key = JSON.stringify(v.locks);
      if (key === last) return;
      last = key;
      put(locks, v.locks.length ? h("ul", { class: "locks" }, ...v.locks.map((l) => h("li", null,
        h("div", null, h("strong", null, NAMES[l.template]), h("p", null, lockLine(l))),
        h("span", { class: "sum" }, amount(l.amount)),
        l.claimable ? ask("Claim", () => ({ do: "claim", id: l.id }), "Claim", "The coins move to your balance.", bad) : null)))
        : h("p", { class: "quiet" }, "None."));
    },
  };
}
