// Private payments. Amount, sender and receiver stay inside the proof.
import { type Act, call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { count, short, split } from "../format.ts";
import { type Ctx, type Screen, amountField, button, copy, dialog, field, head, onEnter, problem, terms, unconnected } from "../ui.ts";
import { review } from "./payments.ts";

/** The check number an address begins with, in groups of four. It covers
 * every key in the address. */
const number = (address: string): string | null =>
  /^bhrp2[0-9a-f]{32}/.exec(address.trim())?.[0].slice(5).match(/.{4}/g)?.join(" ") ?? null;

export function hidden(ctx: Ctx): Screen {
  const on = ctx.view().ready.private;
  const halt = h("div", { class: "notice", role: "status" }, h("p", null, h("strong", null, "The private pool is stopped."),
    " Its two independent checks disagreed about a proof, so the network accepts no private payment for now, on any computer. Nothing you hold inside is spent. Public payments go on as always."));
  const moves = h("div", { class: "actions" });
  const ask = (title: string, lead: string, verb: string, act: (to: string, amount: string) => Act, to = false): void =>
    dialog(title, (close) => {
      const bad = problem(), sum = amountField("Amount");
      const who = field("To", { placeholder: "Private address, starts with bhrp2", class: "address-in" });
      const same = h("p", { class: "hint", role: "status" });
      who.input.addEventListener("input", () => {
        const n = number(who.input.value);
        text(same, n ? `Check number: ${n}. Compare it with the one on the receiver's screen, by phone or in person. If they differ, someone changed the address.` : "");
      });
      const go = button("Review", "primary", async () => {
        const d = await call("prepare", { act: act(who.input.value, sum.input.value) });
        close(); review(title, d, verb, "Your computer makes the proof when you confirm. That takes a few seconds.");
      }, bad);
      const form = h("div", null, h("p", null, lead), to ? who.el : null, to ? same : null, sum.el, bad.el, h("div", { class: "actions" }, go));
      onEnter(form, () => go);
      return [form];
    });
  const whole = h("span"), part = h("span", { class: "part" });
  const mine = h("div"), why = h("p", { class: "problem free", role: "status" });
  let shown = "?";
  const out = button("Make public", "quiet", () => ask("Make public", "The amount becomes visible to everyone.", "Make public", (_, a) => ({ do: "reveal", amount: a })));
  const el = h("section", { "aria-label": "Shielded" },
    head("Shielded", "Coins you move here can be paid without showing who paid, who was paid or how much.", "private"));
  if (on) el.append(h("div", { class: "statement dark" }, h("h2", { class: "small" }, "Shielded balance"),
    h("p", { class: "balance" }, whole, part, h("span", { class: "unit" }, "BHRAM")), why,
    halt, moves), mine);
  else el.append(unconnected());
  moves.append(
      button("Send privately", "primary", () => ask("Send privately", "Nobody but the two of you sees this payment.", "Send", (t, a) => ({ do: "sendhidden", to: t, amount: a }), true)),
      button("Make coins private", "plain", () => ask("Make coins private", "The amount you move in is visible to everyone. What happens to it afterwards is not.", "Make private", (_, a) => ({ do: "hide", amount: a }))),
      out);
  el.append(h("h2", null, "What it hides"), terms(
    ["Hidden", "Sender, receiver and amount of every payment inside."],
    ["Visible", "What goes in and what comes out. If you put in 137.5 and take out 137.5 a minute later, anyone can connect the two. Wait, and use round amounts."],
    ["If you use someone else's node", "It sees your public address and what you ask about it. Your private payments go to it on a connection of their own, so it is not told that they are yours. It does see that a private payment came in and when, and could guess from the time or, with a plain proxy, from the shared proxy. With your own node nobody is asked at all."],
    ["Always checked", "The total inside is public. The pool can never pay out more than was paid in, whatever happens inside it."]));
  return {
    el,
    update(v) {
      const b = v.hidden ? split(v.hidden.balance) : null;
      text(whole, b ? b.whole : "—"); text(part, b?.part ? `.${b.part}` : "");
      const stopped = v.hidden?.stopped === true;
      text(why, stopped ? "" : v.hidden?.problem ?? "");
      show(halt, stopped); show(moves, !stopped);
      show(out, v.hidden !== null && v.hidden.balance !== "0");
      const a = v.hidden?.address ?? "";
      if (a === shown) return;
      shown = a;
      put(mine, a ? h("div", { class: "row" }, h("div", null, h("strong", null, "Your private address"),
        h("p", { class: "hint" }, `${short(a)}, ${count(a.length)} letters. It is long because it carries a key that is built to withstand quantum computers.`),
        h("p", { class: "hint" }, `Check number: ${number(a) ?? "none"}. Tell it to the payer another way than the address, so nobody can swap the address unseen.`)),
      button("Copy", "plain", () => copy(a, "Private address copied"))) : h("span"));
    },
  };
}
