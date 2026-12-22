// Zones: smaller networks secured by the main one.
import { call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, count } from "../format.ts";
import { zoneRing } from "../figures.ts";
import { type Ctx, type Screen, amountField, button, dialog, head, onEnter, problem, terms, unconnected } from "../ui.ts";
import { review } from "./payments.ts";

export function zones(ctx: Ctx): Screen {
  const el = h("section", { "aria-label": "Zones" },
    head("Zones", "Smaller networks for one place or purpose, protected by the main network's bonds. Coins move between them; no new ones are made.", "zones"));
  const limits = terms(
    ["Backed", "Every coin in a zone is locked on the main network. A zone can never hand out more than its reserve."],
    ["Moving", "A coin is destroyed where it leaves and made where it arrives, with a certificate in between. If one side is slow the move waits; it is never lost or counted twice."],
    ["The risk", "A zone opens only with at least seven different validators. If they all stop, coins there cannot move until enough return."]);
  if (!ctx.view().ready.zones) {
    el.append(unconnected(), h("h2", null, "How they work"), limits);
    return { el };
  }
  const list = h("div");
  const move = button("Move coins", "primary", () => dialog("Move coins", (close) => {
    const bad = problem(), sum = amountField("Amount");
    const places: [string, string][] = [["main", "Main network"], ...ctx.view().zones.filter((z) => z.open).map((z): [string, string] => [z.id, z.name])];
    const pick = (id: string, label: string, at: string): [HTMLElement, HTMLSelectElement] => {
      const e = h("select", { id }, ...places.map(([v, t]) => h("option", { value: v }, t)));
      e.value = at;
      return [h("div", { class: "field" }, h("label", { for: id }, label), e), e];
    };
    const [fromEl, from] = pick("zone-from", "From", "main"), [toEl, to] = pick("zone-to", "To", places[1]?.[0] ?? "main");
    const go = button("Review", "primary", async () => {
      if (from.value === to.value) throw new Error("Choose two different places.");
      const d = await call("prepare", { act: { do: "zone", from: from.value, to: to.value, amount: sum.input.value } });
      close(); review("Move coins", d, "Move", "It arrives after both sides have confirmed, usually within a minute.");
    }, bad);
    const form = h("div", null, h("div", { class: "pair" }, fromEl, toEl), sum.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  }));
  let last = "";
  el.append(h("div", { class: "actions first" }, move), h("h2", null, "Zones"), list, h("h2", null, "How they work"), limits);
  return {
    el,
    update(v) {
      const k = JSON.stringify(v.zones);
      if (k === last) return;
      last = k;
      put(list, v.zones.length ? h("ul", { class: "locks zones" }, ...v.zones.map((z) => h("li", null,
        zoneRing(z.validators, 7, Number(z.reserve) ? Number(z.issued) / Number(z.reserve) : 0),
        h("div", null, h("strong", null, z.name), h("p", null, z.open
          ? `${count(z.validators)} validators, ${amount(z.issued)} in use of ${amount(z.reserve)} in reserve`
          : `Opens with 7 validators, has ${count(z.validators)}`)),
        h("span", { class: "sum" }, amount(z.balance), h("small", null, " yours"))))) : h("p", { class: "quiet" }, "No zone is open."));
    },
  };
}
