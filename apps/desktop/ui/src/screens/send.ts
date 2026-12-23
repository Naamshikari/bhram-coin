import { type Payment, type Preview, type View, call } from "../api.ts";
import { h, put, text } from "../dom.ts";
import { plate, seal } from "../engrave.ts";
import { amount, split } from "../format.ts";
import { type Passage, passage } from "../passage.ts";
import { type Ctx, type Screen, amountField, button, field, head, onEnter, problem } from "../ui.ts";
import { addressBlock } from "./payments.ts";
import { gate } from "./pocket.ts";

const STATE_TEXT: Record<Payment["state"], [string, string]> = {
  draft: ["Preparing", "Nothing has left this computer yet."],
  pending: ["Waiting for approval", "This usually takes a few seconds. You can leave this page or close BHRAM; the payment carries on and is never sent twice."],
  final: ["Sent", "The network approved it. It cannot be changed or taken back."],
  refused: ["Not sent", ""],
};

export function send(ctx: Ctx): Screen {
  const el = h("section", { "aria-label": "Send" });
  let watching: string | null = null;
  let show: ((p: Payment) => void) | null = null, way: Passage | null = null;

  const to = field("To", { placeholder: "bhr1…", class: "address-in" }, "Paste an address or a payment link.");
  const sum = amountField("Amount");
  const bad = problem();
  const all = button("Everything", "quiet", () => { sum.input.value = "max"; review.click(); });
  const free = h("p", { class: "hint" });
  const review = button("Review", "primary", async () => {
    const typed = sum.input.value;
    try {
      confirm(await call("prepare", { act: { do: "send", to: to.input.value, amount: typed } }));
    } finally { if (typed === "max") sum.input.value = ""; }
  }, bad);

  const form = (): void => {
    watching = null; way?.stop(); way = null;
    el.className = "wide form";
    put(el, head("Send", undefined, "send"), h("div", { class: "desk" },
      h("div", null, to.el, sum.el, h("div", { class: "between" }, free, all), bad.el, h("div", { class: "actions" }, review)), blank));
    sketch();
    queueMicrotask(() => (to.input.value ? sum.input : to.input).focus());
  };
  onEnter(el, () => review);

  // The note is engraved while you type. The seal appears when the address is
  // complete, and it is the payee's own, so a wrong address looks wrong here.
  const blank = h("div", { class: "blank", "aria-hidden": "true" });
  let drawn = "";
  const sketch = (): void => {
    const who = to.input.value.trim().replace(/^bhram:/, "").split("?")[0] ?? "", whole = /^bhr1[02-9ac-hj-np-z]{40,}$/.test(who) ? who : "";
    const n = sum.input.value.trim(), typed = /^\d{1,12}([.,]\d{0,6})?$/.test(n) ? n : "";
    if (drawn === `${whole}|${typed}`) return;
    const fresh = !drawn.startsWith(`${whole}|`);
    drawn = `${whole}|${typed}`;
    put(blank, h("div", { class: `bill ${whole ? "addressed" : ""} ${fresh ? "fresh" : ""}` }, plate(470, 236, whole || "blank", 0.760, "live"),
      h("p", { class: `big ${typed.length > 6 ? "long" : ""}` }, typed), h("div", { class: "bill-seal" }, whole ? seal(whole) : null)));
  };
  for (const f of [to, sum]) f.input.addEventListener("input", sketch);

  const confirm = (p: Preview): void => {
    const oops = problem();
    const label = `Send ${amount(p.amount)} BHRAM`;
    const last = gate(p, label, "Signing", async () => {
      result(await call("confirm", { draft: p.draft }), p.to);
    }, oops, () => ctx.go("home"));
    const sum = split(p.amount), have = Number(p.total) + Number(p.left);
    const leaves = have > 0 ? Math.min(100, (Number(p.total) / have) * 100) : 0;
    el.className = "wide sending";
    put(el, head("Check and send"),
      h("div", { class: "bill" }, plate(1076, 384, p.to, 0.81, "live"),
        h("div", { class: "bill-sum" },
          h("p", { class: "big" }, sum.whole, sum.part ? h("span", { class: "part" }, `.${sum.part}`) : null, h("span", { class: "unit" }, " BHRAM")),
          h("h2", { class: "small" }, "To"), addressBlock(p.to)),
        h("div", { class: "bill-seal" }, seal(p.to))),
      p.self ? h("p", { class: "note" }, "This is your own address. You would only pay the fee.") : null,
      p.again ? h("p", { class: "note warn" }, "The same payment is already waiting for approval. Send this one only if you want to pay twice.") : null,
      // The whole length is what you have now; the bright end is what leaves.
      h("div", { class: "purse", "aria-hidden": "true" }, h("i", { style: `width:${leaves.toFixed(3)}%` })),
      h("dl", { class: "figures" },
        h("div", null, h("dt", null, "Left after"), h("dd", null, amount(p.left))),
        h("div", null, h("dt", null, "Fee"), h("dd", null, amount(p.fee))),
        h("div", null, h("dt", null, "Total"), h("dd", null, amount(p.total)))),
      last.el, oops.el,
      h("div", { class: "actions" }, last.button, button("Change", "quiet", form)));
    last.button?.focus();
  };

  const result = (first: Payment, payee: string): void => {
    to.input.value = ""; sum.input.value = "";
    watching = first.id;
    const v = ctx.view(), route = passage(first.id, first.amount, v.wallet.address ?? "", payee, v.network?.validators ?? 0);
    way?.stop(); way = route;
    const title = h("h1", { tabindex: "-1" }), lead = h("p");
    const foot = h("div", { class: "actions" });
    put(el, h("header", { class: "head", role: "status" }, title, lead), route.el, foot);
    let state = "";
    show = (p) => {
      if (p.state === state) return;
      state = p.state;
      const [t, l] = STATE_TEXT[p.state];
      text(title, t);
      text(lead, p.state === "refused" ? `${p.reason ?? "The network refused it."} This payment took nothing from your balance.` : p.reason ?? l);
      route.set(p.state);
      put(foot, ...(p.state === "refused"
        ? [button("Try again", "primary", form), button("Back to Core", "quiet", () => ctx.go("home"))]
        : [button("Done", "primary", () => ctx.go("home")),
          p.state === "final" ? button("Send another", "quiet", form) : null].filter((x) => x !== null)));
      foot.querySelector<HTMLElement>(".primary")?.focus();
    };
    show(first);
  };

  form();
  return {
    el,
    leave: () => way?.stop(),
    update(v: View) {
      text(free, v.balance ? `${amount(v.balance.spendable)} BHRAM to spend` : "Your balance is still being checked");
      const p = watching ? v.payments.find((x) => x.id === watching) : undefined;
      if (p) show?.(p);
    },
  };
}
