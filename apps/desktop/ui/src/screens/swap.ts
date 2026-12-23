// The balance swap: one side keeps a value in a currency, the other takes the
// swing. It is no promise of price, so every page that asks for a yes shows how
// far the price may fall and what is left after deep falls. The app works out
// every number; this only words them. In no build unless BHRAM_SWAP=1.
import { type SwapAct, type SwapMove, type SwapOutcome, type SwapTerms, type SwapView, call } from "../api.ts";
import { h, put, show } from "../dom.ts";
import { amount, fullDate, short } from "../format.ts";
import { type Ctx, type Problem, type Screen, amountField, button, dialog, field, head, onEnter, problem, say, terms, unconnected } from "../ui.ts";
import { handOver, takeOver } from "./joint.ts";
import { addressBlock, review } from "./payments.ts";

/** Rounded down, so it never says more than is true. */
const percent = (bps: number): string => `${(Math.floor(bps / 10) / 10).toString()}%`;
const line = (k: string, v: string): HTMLElement => h("div", null, h("dt", null, k), h("dd", null, v));
const act = (a: SwapAct): { do: "swap"; act: SwapAct } => ({ do: "swap", act: a });

interface Numbers { currency: string; owed: string; pot: string; safePrice: string; safeFallBps: number; outcomes: SwapOutcome[] }

/** The warning, with this swap's own numbers. */
function warning(n: Numbers, steady: boolean, swing: boolean): Node[] {
  const at = (p: number): SwapOutcome | undefined => n.outcomes.find((o) => o.percent === p);
  const after = (p: number): string => {
    const o = at(p);
    if (!o) return "";
    if (steady) return o.whole ? `After a fall of ${-p}% you still have ${amount(n.owed)} ${n.currency}. `
      : `After a fall of ${-p}% you get all ${amount(n.pot)} BHRAM, and they are worth ${amount(o.steadyWorth)} of your ${amount(n.owed)} ${n.currency}. `;
    // Said once: a deeper fall leaves nothing either.
    if (o.swing === "0") return n.outcomes.some((x) => x.percent < 0 && x.percent > p && x.swing === "0") ? "" : `From a fall of ${-p}% on nothing is left for you. `;
    return `After a fall of ${-p}% you have ${amount(o.swing)} BHRAM, worth ${amount(o.swingWorth)} ${n.currency}. `;
  };
  const fall = `one BHRAM costs at least ${amount(n.safePrice)} ${n.currency}, a fall of ${percent(n.safeFallBps)} from the start`;
  return [
    h("p", { class: "lead" }, steady ? `You keep the value of ${amount(n.owed)} ${n.currency} as long as ${fall}.`
      : swing ? `You take every rise and every fall. The other side is whole as long as ${fall}; below that you have lost everything you put in.`
        : `The steady side is whole as long as ${fall}.`),
    ...(steady || swing ? [h("p", { class: "problem" }, `${after(-20)}${after(-50)}${after(-80)}`.trim())] : []),
    h("p", { class: "note" }, steady ? "Nobody owes you the difference, and nobody promises a price. Every rise goes to the other side." : "Nobody promises a price, and nobody makes up for a loss."),
  ];
}
function table(n: Numbers): HTMLElement {
  const cell = (coins: string, worth: string): HTMLElement => h("td", null, `${amount(worth)} ${n.currency}`, h("small", null, `${amount(coins)} BHRAM`));
  return h("table", { class: "outcomes" },
    h("thead", null, h("tr", null, ...["Price moves", "One BHRAM", "Steady side", "Swing side"].map((t) => h("th", { scope: "col" }, t)))),
    h("tbody", null, ...n.outcomes.map((o) => h("tr", { class: o.whole ? "" : "short" }, h("th", { scope: "row" }, `${o.percent > 0 ? "+" : "−"}${Math.abs(o.percent)}%`),
      h("td", null, `${amount(o.price)} ${n.currency}`), cell(o.steady, o.steadyWorth), cell(o.swing, o.swingWorth)))));
}

/** No yes without a tick under the numbers. */
function agreeing(title: string, numbers: Node[], verb: string, note: string, a: SwapAct): void {
  dialog(title, (close) => {
    const bad = problem(), sure = h("input", { type: "checkbox", id: "swap-sure" });
    const go = button("Review", "primary", async () => {
      if (!sure.checked) throw new Error("Tick the box once you have read the numbers.");
      const d = await call("prepare", { act: act(a) });
      close(); review(title, d, verb, note);
    }, bad);
    return [...numbers, h("div", { class: "tick" }, sure, h("label", { for: "swap-sure" }, "I have read these numbers and can bear the worst of them.")), bad.el,
      h("div", { class: "actions" }, go, button("Cancel", "quiet", close))];
  });
}

const choice = (label: string, items: [string, string][]): { el: HTMLElement; input: HTMLSelectElement } => {
  const id = `swap-${label.toLowerCase().replace(/\W+/g, "-")}`, input = h("select", { id }, ...items.map(([v, t]) => h("option", { value: v }, t)));
  return { input, el: h("div", { class: "field" }, h("label", { for: id }, label), input) };
};

function fresh(): void {
  dialog("New balance swap", (close) => {
    const bad = problem();
    const side = choice("You are", [["steady", "The steady side: keep a value"], ["swing", "The swing side: take rises and falls"]]);
    const other = field("Address of the other side", { placeholder: "bhr1…", class: "address-in" }, "Somebody you have agreed with. Only this wallet can join.");
    const currency = field("Currency", { placeholder: "USD", maxlength: "3" }), price = field("Price of one BHRAM now", { inputmode: "decimal", placeholder: "0" }, "Both of you agree to it. Nobody checks whether it is true.");
    const stake = amountField("Coins that keep their value"), margin = amountField("Margin of the swing side", "At least as many. More margin bears a deeper fall.");
    const days = field("Days", { type: "number", min: "1", max: "30", value: "7" }, "From 1 to 30. The shorter, the safer for the steady side.");
    const fee = amountField("Fee between you", "Empty for none."), to = choice("Fee goes to", [["steady", "The steady side"], ["swing", "The swing side"]]);
    const area = h("textarea", { id: "swap-sources", rows: "4", spellcheck: "false" });
    const tip = amountField("For each source that speaks", "The swing side pays it. Empty for none.");
    const stands = choice("The offer stands for", [["60", "1 hour"], ["360", "6 hours"], ["1440", "1 day"]]);
    const go = button("Show what this means", "primary", async () => {
      const t: SwapTerms = { steady: side.input.value === "steady", other: other.input.value, currency: currency.input.value, price: price.input.value, stake: stake.input.value, margin: margin.input.value,
        charge: fee.input.value, chargeToSteady: to.input.value === "steady", sources: area.value, tip: tip.input.value, days: Number(days.input.value), joinMinutes: Number(stands.input.value) };
      if (!Number.isInteger(t.days) || t.days < 1) throw new Error("A swap lasts from 1 to 30 days.");
      const p = await call("swap_plan", { terms: t });
      close();
      agreeing("New balance swap", [...warning(p, t.steady, !t.steady), table(p), h("dl", { class: "facts" }, line("You put in", `${amount(p.due)} BHRAM`), line("The other side puts in", `${amount(p.otherDue)} BHRAM`))],
        "Offer it", "Your coins are set aside until the other side joins, you take the offer back, or it lapses.", { do: "start", terms: t });
    }, bad);
    const form = h("div", null, side.el, other.el, currency.el, price.el, stake.el, margin.el, days.el, fee.el, to.el,
      h("div", { class: "field" }, h("label", { for: "swap-sources" }, "Price sources"), area, h("p", { class: "hint" }, "3 or 5 addresses that you both trust and that do not copy each other. They are asked for the price at the end. If more than half of them lie together, they decide who gets the coins.")),
      tip.el, stands.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

const STAGE: Record<SwapView["stage"], string> = { waiting: "Waiting for the other side", running: "Running", ended: "Over, waiting for the price", priced: "The price is settled" };

/** A small form of one or two fields, then the exact cost. */
function form(title: string, lead: string, fields: { el: HTMLElement }[], verb: string, note: string, a: () => SwapAct): void {
  dialog(title, (close) => {
    const bad = problem(), go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: act(a()) });
      close(); review(title, d, verb, note);
    }, bad);
    const f = h("div", null, h("p", null, lead), ...fields.map((x) => x.el), bad.el, h("div", { class: "actions" }, go));
    onEnter(f, () => go);
    return [f];
  });
}

function buttons(v: SwapView, bad: Problem): (HTMLElement | null)[] {
  const can = (m: SwapMove): boolean => v.can.includes(m), swap = v.id, c = v.currency;
  const one = (label: string, a: SwapAct, note: string): HTMLButtonElement => button(label, "plain", async () => review(label, await call("prepare", { act: act(a) }), label, note), bad);
  return [
    can("join") ? button("Look at it and join", "primary", () => agreeing("Join this swap", [
      h("p", { class: "problem" }, "Anybody can send you an offer. Join only if you agreed on it with the person behind this address:"), addressBlock(v.isSteady ? v.swing : v.steady),
      ...warning(v, v.isSteady, v.isSwing), table(v), facts(v), h("p", { class: "lead" }, `You put in ${amount(v.due)} BHRAM.`)],
    "Join", `Check the start price of ${amount(v.price)} ${c} against the real price once more. It may have moved since the offer was made.`, { do: "join", swap })) : null,
    can("cancel") ? one(v.wrote ? "Take the offer back" : "End the lapsed offer", { do: "cancel", swap }, "All coins go back to whoever put them in.") : null,
    can("spend") ? button("Pay out of it", "primary", () => {
      const worth = field(`Amount in ${c}`, { inputmode: "decimal", placeholder: "0" }), to = field("To", { placeholder: "bhr1…", class: "address-in" }, "Leave empty for your own balance.");
      form("Pay out of the swap", `The other side lets you take value out at ${amount(v.bid)} ${c} for one BHRAM, until ${fullDate(v.bidUntilMs)}. Compare that with the real price first.`, [worth, to], "Pay", "What is left keeps running as before.",
        () => ({ do: "spend", swap, worth: worth.input.value, to: to.input.value }));
    }) : null,
    can("offer") ? button("Offer a price", "plain", () => {
      const price = field(`Price of one BHRAM in ${c}`, { inputmode: "decimal", placeholder: "0" }), time = choice("It stands for", [["60", "1 hour"], ["15", "15 minutes"], ["360", "6 hours"]]);
      form("Offer a price", "The steady side may take value out at this price while it stands. If the real price rises above it, that costs you: keep it a little above the real price and short.", [price, time], "Offer", "It replaces the offer before.",
        () => ({ do: "offer", swap, price: price.input.value, minutes: Number(time.input.value) }));
    }) : null,
    can("add") ? button("Add margin", "plain", () => {
      const sum = amountField("Amount");
      form("Add margin", "The swap then bears a deeper fall. It comes back to you only at the end, as far as it is left.", [sum], "Add", "You can lose these coins too.", () => ({ do: "add", swap, amount: sum.input.value }));
    }) : null,
    can("leave") ? one("End it early", { do: "leave", swap }, `It ends in one hour, at the price of that moment, which nobody knows yet. Use it when the price comes near ${amount(v.safePrice)} ${c}. The fee counts up to then.`) : null,
    can("agree") ? button("End it together", "plain", () => dialog("End it together", (close) => {
      const oops = problem(), sum = amountField("BHRAM for the steady side", "All else goes to the swing side, fee and tips included.");
      const go = button("Sign", "primary", async () => {
        const d = await call("prepare", { act: act({ do: "agree", swap, steady: sum.input.value }) }), paid = await call("confirm", { draft: d.draft });
        close();
        if (paid.jointUntilMs !== null) await handOver(paid.id, "Balance swap"); else say("Waiting for approval");
      }, oops, "Signing");
      onEnter(sum.el, () => go);
      return [h("p", null, "Any division you both sign counts, at once, and no price source is asked. The other wallet signs on its own device."), sum.el, oops.el, h("div", { class: "actions" }, go)];
    })) : null,
    can("say") ? button("Say the price", "primary", () => {
      const price = field(`Price of one BHRAM in ${c}`, { inputmode: "decimal", placeholder: "0" });
      form("Say the price", `Both sides chose you as a price source. Say what one BHRAM cost at ${fullDate(v.endMs)}. You can say it once, and everyone can see who said what.`, [price], "Say it", "It cannot be changed later.", () => ({ do: "say", swap, price: price.input.value }));
    }) : null,
    can("fix") ? one("Settle the price", { do: "fix", swap }, "The middle of what the sources said counts.") : null,
    can("noprice") ? one("Go on without a price", { do: "noprice", swap }, `Too few sources spoke in 14 days. The start price of ${amount(v.price)} ${c} counts.`) : null,
    can("finish") ? one("Pay both out", { do: "finish", swap }, "Each side gets its part and the swap is over.") : null,
  ];
}

function facts(v: SwapView): HTMLElement {
  const spoke = v.sources.filter((s) => s.said !== "0").length, c = v.currency;
  return h("dl", { class: "facts" },
    line(v.stage === "priced" ? "Settled price" : "Start price", `${amount(v.price)} ${c}`),
    line("Steady side", v.isSteady ? "You" : short(v.steady)), line("Swing side", v.isSwing ? "You" : short(v.swing)),
    line("In the pot", `${amount(v.pot)} BHRAM`), line("Kept for the steady side", `${amount(v.owed)} ${c}`),
    line("Fee", v.charge === "0" ? "None" : `${amount(v.charge)} BHRAM to the ${v.chargeToSteady ? "steady" : "swing"} side`),
    v.stage === "waiting" ? line("Join before", fullDate(v.joinByMs)) : line("Began", fullDate(v.startMs)), line("Ends", fullDate(v.endMs)),
    v.bid === "0" ? null : line("Price offered now", `${amount(v.bid)} ${c} until ${fullDate(v.bidUntilMs)}`),
    line("Price sources", v.stage === "ended" || v.stage === "priced" ? `${spoke} of ${v.sources.length} spoke: ${v.sources.filter((s) => s.said !== "0").map((s) => amount(s.said)).join(", ") || "none yet"}` : v.sources.map((s) => (s.mine ? "you" : short(s.address))).join(", ")));
}

function card(v: SwapView, bad: Problem): HTMLElement {
  const role = v.isSteady ? "You keep the value" : v.isSwing ? "You take the swing" : "You are a price source";
  return h("section", { class: "swap", "aria-label": `Swap ${short(v.id)}` }, h("h2", null, role), h("p", { class: "under" }, v.can.includes("join") ? "An offer for you" : STAGE[v.stage]),
    ...(v.stage === "priced" ? [] : [...warning(v, v.isSteady, v.isSwing), table(v)]), facts(v), h("div", { class: "actions" }, ...buttons(v, bad)));
}

export function swapScreen(ctx: Ctx): Screen {
  const bad = problem(), mine = h("div", { "aria-live": "polite" }), on = ctx.view().ready.programs;
  bad.el.classList.add("free");
  let last = "?", at = "", busy = false;
  const first = button("New swap", "primary", fresh), sign = button("Sign with this key", "quiet", () => takeOver(ctx.view()));
  const rules = h("div", null, h("p", { class: "note" }, "The swap is a contract, and it is not on this network yet. One person publishes it once, for everyone."),
    h("div", { class: "actions" }, button("Publish the rules", "plain", async () => review("Publish the rules", await call("prepare", { act: act({ do: "rules" }) }), "Publish", "Once this is final, anybody can offer a swap."), bad)));
  show(rules, false); show(first, false);
  const load = async (): Promise<void> => {
    if (busy) return;
    busy = true;
    try {
      const b = await call("swap_list", {}), key = JSON.stringify([b, Math.floor(Date.now() / 60_000)]);
      bad.set(""); show(rules, !b.rules); show(first, b.rules);
      if (key !== last) { last = key; put(mine, ...(b.swaps.length ? b.swaps.map((v) => card(v, bad)) : [h("p", { class: "quiet" }, b.rules ? "No swaps yet." : "")])); }
    } catch (e) { bad.set(e instanceof Error ? e.message : String(e)); at = ""; } finally { busy = false; }
  };
  return {
    el: h("section", { class: "wide", "aria-label": "Balance swap" },
      head("Balance swap", "Two people lock coins together. One keeps a value in dollars or another currency, the other takes the rises and falls. It is no promise of price.", "swap"),
      ...(on ? [h("div", { class: "actions first" }, first, sign), rules, bad.el, mine] : [unconnected()]),
      h("h2", null, "Before you do this"), terms(
        ["It has a limit", "The steady side is whole only until the other side's coins are used up. Each swap says how deep that is. In a crash both people's coins fall together."],
        ["Who says the price", "At the end you agree, or 3 or 5 sources you both chose say it and the middle one counts. If most of them lie, or the market itself was pushed, the wrong person gets the coins."],
        ["When it ends", "The steady side holds plain BHRAM again. Nobody has to renew a swap, least of all in a crash."],
        ["Everyone can see it", "Both addresses, the sums and the price are public."],
        ["The law", "In many countries this counts as a derivative. Find out whether you may use it where you live."])),
    update(v) {
      // Contracts change only with a block.
      const now = `${v.node.height}|${v.wallet.state}`;
      if (!on || now === at) return;
      at = now; void load();
    },
  };
}
