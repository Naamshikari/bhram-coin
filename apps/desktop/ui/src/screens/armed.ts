// Ready for a shop: money locked for one shop before the tap. At the till a
// few secrets are shown, and the shop needs no internet to check them. What it
// costs in privacy is said by the wallet before anything is locked.
import { type View, call } from "../api.ts";
import type { ArmedView } from "../coming.ts";
import { h, put, show } from "../dom.ts";
import { amount, fullDate, short, span } from "../format.ts";
import { type Ctx, type Problem, amountField, button, dialog, field, onEnter, problem } from "../ui.ts";
import { message } from "./offline.ts";
import { ask, review, said } from "./payments.ts";

const HOUR = 3_600_000;
const left = (ms: number): string => span(Math.max(60_000, ms - Date.now()));

function lock(): void {
  dialog("Lock money for a shop", (close) => {
    const bad = problem(), to = field("The shop's address", { placeholder: "bhr1…", class: "address-in" }, "Ask the shop for it, or read its code. Only this shop can take the money.");
    const sum = amountField("At most", "What you may spend there. The rest comes back.");
    const time = h("select", { id: "armed-time" }, ...([[2, "2 hours"], [6, "6 hours"], [24, "1 day"], [72, "3 days"], [168, "7 days"]] as const).map(([n, t]) => h("option", { value: String(n * HOUR) }, t)));
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: { do: "arm", to: to.input.value, amount: sum.input.value, lastsMs: Number(time.value) } });
      close(); review(d, "Lock it");
    }, bad);
    const f = h("div", null, to.el, h("div", { class: "pair" }, sum.el, h("div", { class: "field" }, h("label", { for: "armed-time" }, "Comes back after"), time)), bad.el, h("div", { class: "actions" }, go));
    onEnter(f, () => go);
    return [f];
  });
}

/** At the till. The amount is fixed with the first message: a second one
 * for another amount would give the shop both. */
function pay(a: ArmedView): void {
  dialog("Pay at the till", (close) => {
    const bad = problem(), sum = amountField("The price", `In steps of ${amount(a.grain)}. At most ${amount(a.amount)}.`);
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: { do: "armedpay", id: a.id, amount: sum.input.value } });
      close();
      dialog(d.says.title, (shut) => {
        const oops = problem();
        return [...said(d.says), oops.el, h("div", { class: "actions" }, button("Pay", "primary", async () => { const m = await call("armed_promise", { draft: d.draft }); shut(); give(m); }, oops, "Signing"), button("Cancel", "quiet", shut))];
      });
    }, bad);
    onEnter(sum.el, () => go);
    return [sum.el, bad.el, h("div", { class: "actions" }, go)];
  });
}
const give = (m: Awaited<ReturnType<typeof call<"armed_promise">>>): void => dialog("Show this to the shop", (close) => [
  h("p", { class: "lead" }, "This is the payment. Only this shop can use it."), message(m), h("div", { class: "actions" }, button("Done", "primary", close))]);

function take(a: ArmedView): void {
  dialog("Take a payment", (close) => {
    const bad = problem(), sum = amountField("The price", `At most ${amount(a.amount)}.`), id = "armed-text", area = h("textarea", { id, rows: "4", spellcheck: "false" });
    const go = button("Check it", "primary", async () => {
      const d = await call("armed_check", { id: a.id, price: sum.input.value, text: area.value });
      close();
      // Checked and kept on this device: it is collected as soon as there is a network.
      dialog(d.says.title, (shut) => [...said(d.says), h("div", { class: "actions" }, button("Done", "primary", shut))]);
    }, bad, "Checking");
    return [sum.el, h("div", { class: "field" }, h("label", { for: id }, "The customer's message"), area), bad.el, h("div", { class: "actions" }, go)];
  });
}

const STATE = (a: ArmedView): string => {
  const shop = a.role === "shop", price = a.price === null ? "" : `${amount(a.price)} BHRAM`;
  switch (a.state) {
    case "arming": return "Waiting for approval. The shop cannot count on it yet.";
    case "ready": return shop ? (a.takeUntilMs > Date.now() ? `Ready for ${left(a.takeUntilMs)}. Take no payment after that.` : "Too close to its end. Take no payment on it.")
      : a.forgotten ? `This wallet was restored and does not know if it has paid already, so it signs nothing here. Ask the shop to let it go, or wait until ${fullDate(a.endMs)}.` : `Ready to pay at the till. What is left comes back, at the latest ${fullDate(a.endMs)}.`;
    case "promised": return shop ? `${price} are yours. BHRAM collects them when it is connected, and has to before ${fullDate(a.endMs)}.` : `You showed the shop ${price}. The rest comes back when the shop collects.`;
    case "over": return shop ? "The time is over. The money belongs to the customer again." : "The time is over. The money is yours again; take it back.";
  }
};

export function armedPart(ctx: Ctx): { el: HTMLElement; set(v: View): void } {
  const list = h("ul", { class: "locks" }), bad: Problem = problem();
  bad.el.classList.add("free");
  const el = h("div", { class: "armed" }, h("div", { class: "aside" }, h("div", null, h("h2", null, "Ready for a shop"),
    h("p", null, "Lock an amount for one shop before you reach the till. There it takes a moment, and the shop needs no internet.")), button("Lock money for a shop", "plain", lock)), list, bad.el);
  let last = "?";
  return { el, set(v) {
    show(el, v.ready.armed);
    const all = v.armed ?? [], key = JSON.stringify([all, Math.floor(Date.now() / 60_000)]);
    if (key === last) return;
    last = key;
    put(list, ...all.map((a) => {
      const can = (c: ArmedView["can"][number]): boolean => a.can.includes(c);
      return h("li", null, h("div", null, h("strong", { title: a.other }, a.role === "shop" ? `From a customer, ${short(a.other)}` : `For the shop ${short(a.other)}`), h("p", { class: a.state === "promised" && a.role === "shop" && ctx.view().node.phase !== "synced" ? "bad" : "" }, STATE(a))),
        h("span", { class: "sum" }, amount(a.amount), h("small", null, " locked")),
        h("div", { class: "actions" }, can("pay") ? button("Pay at the till", "primary", () => pay(a), bad) : null,
          can("show") ? button("Show it again", "plain", async () => give(await call("armed_show", { id: a.id })), bad) : null,
          can("take") ? button("Take a payment", "primary", () => take(a), bad) : null,
          can("release") ? ask("Let it go", () => ({ do: "armedrelease", id: a.id }), "Let it go", bad) : null,
          can("back") ? ask("Take it back", () => ({ do: "armedback", id: a.id }), "Take it back", bad) : null));
    }));
  } };
}
