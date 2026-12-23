// Zones: separate sets of coins, checked by the whole main network.
import { type Act, type ZoneView, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, count } from "../format.ts";
import { zoneRing } from "../figures.ts";
import { type Ctx, type Screen, amountField, button, copy, dialog, field, head, onEnter, problem, say, terms, unconnected } from "../ui.ts";
import { ask, review } from "./payments.ts";

export function zones(ctx: Ctx): Screen {
  const el = h("section", { "aria-label": "Zones" },
    head("Zones", "Separate sets of coins for one place or purpose. The whole network checks every payment in them. Coins move between them; no new ones are made.", "zones"));
  const limits = terms(
    ["Backed", "Every coin in a zone is locked on the main network. A zone can never hand out more than its reserve."],
    ["Moving", "Coins that leave are paid out in the same block. Between two zones they wait at the other door until that zone takes them in; they are never lost or counted twice."],
    ["The risk", "The zone's validators cannot take your coins, but they can keep you waiting for up to two epochs. After that you can finish it yourself. Payments in a zone are public."]);
  if (!ctx.view().ready.zones) {
    el.append(unconnected(), h("h2", null, "How they work"), limits);
    return { el };
  }
  const bad = problem(), list = h("div"), open = h("div");
  const send = async (title: string, act: Act, verb: string): Promise<void> => review(title, await call("prepare", { act }), verb);

  const move = button("Move coins", "primary", () => dialog("Move coins", (close) => {
    const oops = problem(), sum = amountField("Amount"), who = field("For somebody else (leave empty for yourself)");
    const places: [string, string][] = [["main", "Main network"], ...ctx.view().zones.map((z): [string, string] => [z.id, z.name])];
    const pick = (id: string, label: string, at: string): [HTMLElement, HTMLSelectElement] => {
      const e = h("select", { id }, ...places.map(([v, t]) => h("option", { value: v }, t)));
      e.value = at;
      return [h("div", { class: "field" }, h("label", { for: id }, label), e), e];
    };
    const [fromEl, from] = pick("zone-from", "From", "main"), [toEl, to] = pick("zone-to", "To", places[1]?.[0] ?? "main");
    const go = button("Review", "primary", async () => {
      if (from.value === to.value) throw new Error("Choose two different places.");
      const act: Act = { do: "zone", from: from.value, to: to.value, amount: sum.input.value, who: who.input.value };
      const d = await call("prepare", { act });
      close(); review("Move coins", d, "Move");
    }, oops);
    const form = h("div", null, h("div", { class: "pair" }, fromEl, toEl), sum.el, who.el, oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  }));

  const pay = (z: ZoneView): void => dialog(`Pay in ${z.name}`, (close) => {
    const oops = problem(), to = field("To"), sum = amountField("Amount");
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: { do: "zonepay", zone: z.id, to: to.input.value, amount: sum.input.value } });
      close(); review(`Pay in ${z.name}`, d, "Pay");
    }, oops);
    const form = h("div", null, to.el, sum.el, oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });

  const show = async (payment: string): Promise<void> => {
    const o = await call("zone_open_text", { payment });
    dialog("The validators have to sign", (close) => [
      h("p", { class: "lead" }, "Nothing was sent yet. Give this text to one validator; each signs and passes the new text on. The last signature sends it."),
      h("p", null, "It is not secret. Nobody can change it."),
      h("div", { class: "actions" }, button("Copy text", "primary", () => copy(o.text, "Text copied")), button("Done", "quiet", close))]);
  };
  const start = button("Open a zone", "plain", () => dialog("Open a zone", (close) => {
    const oops = problem(), who = field("7 to 15 validators, with spaces between"), sum = amountField("First coins, yours in the zone");
    const go = button("Review", "primary", async () => {
      const act: Act = { do: "zoneopen", validators: who.input.value, amount: sum.input.value };
      close(); await send("Open a zone", act, "Sign");
    }, oops);
    return [who.el, sum.el, oops.el, h("div", { class: "actions" }, go)];
  }));
  const serve = button("Sign for a new zone", "plain", () => dialog("Sign for a new zone", (close) => {
    const oops = problem(), text = field("Text you were given"), facts = h("div");
    const mine = button("Copy this validator's name", "quiet", async () => copy(await call("zone_validator", {}), "Name copied"), oops);
    const go = button("Look at it", "primary", async () => {
      const o = await call("zone_open_look", { text: text.input.value });
      put(facts, h("p", null, `A zone with ${amount(o.reserve)} BHRAM and ${count(o.validators.length)} validators; ${count(o.validators.filter((w) => w.signed).length)} have signed.`),
        h("p", null, "You can lose nothing by signing. This computer then makes the zone's steps in its turn."),
        h("div", { class: "actions" }, button("Sign", "primary", async () => {
          const s = await call("zone_open_sign", { text: text.input.value });
          close(); await copy(s.text, "Signed. The text for the next validator is copied");
        }, oops, "Signing")));
    }, oops);
    return [text.el, facts, oops.el, h("div", { class: "actions" }, go, mine)];
  }));

  let last = "";
  el.append(h("div", { class: "actions first" }, move, start, serve), bad.el, open, h("h2", null, "Zones"), list, h("h2", null, "How they work"), limits);
  return {
    el,
    update(v) {
      const waiting = v.payments.filter((p) => p.zone !== null && p.state === "pending");
      const k = JSON.stringify([v.zones, waiting]);
      if (k === last) return;
      last = k;
      put(open, waiting.length ? h("ul", { class: "locks" }, ...waiting.map((p) => h("li", null,
        h("div", null, h("strong", null, `${amount(p.amount)} BHRAM`), h("p", null, p.zone === "open" ? "A new zone waits for its validators" : "On its way: a validator of the zone has it")),
        p.zone === "open" ? button("Show the text", "plain", () => show(p.id), bad)
          : ask("Go past the validators", () => ({ do: "zoneask", payment: p.id }), "Bring it", "Only if it takes too long.", bad)))) : null);
      put(list, v.zones.length ? h("ul", { class: "locks zones" }, ...v.zones.map((z) => h("li", null,
        zoneRing(z.validators, 7, Number(z.reserve) ? Number(z.balance) / Number(z.reserve) : 0),
        h("div", null, h("strong", null, z.name), h("p", null, `${count(z.validators)} validators, ${amount(z.reserve)} BHRAM in it`),
          z.late ? h("p", { class: "note" }, "This zone's validators are late. You can finish what waits yourself.") : null,
          h("div", { class: "actions" },
            z.used ? button("Pay", "plain", () => pay(z)) : button("Use this zone", "plain", async () => { await call("zone_use", { zone: z.id }); say("This computer keeps its coins now"); }, bad),
            z.late && z.used ? button("Finish it", "plain", async () => { await call("zone_finish", { zone: z.id }); say("Sent"); }, bad, "Signing") : null)),
        h("span", { class: "sum" }, amount(z.balance), h("small", null, " yours"))))) : h("p", { class: "quiet" }, "No zone is open."));
    },
  };
}
