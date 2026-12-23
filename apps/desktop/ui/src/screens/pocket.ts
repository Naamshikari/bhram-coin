// Safe by default: a pocket for each day, a wait before a large first payment
// or one above the pocket, and an heir. The wallet and the vault's contract
// decide all of it; this words it and offers what they allow.
import { type HeirMove, type HeirView, type PocketRules, type Preview, type SafeView, type View, type WaitView, call } from "../api.ts";
import { edge, h, put, show, text } from "../dom.ts";
import { amount, fullDate, short, span, split } from "../format.ts";
import { ticker } from "../live.ts";
import { type Problem, amountField, button, dialog, facts, field, onEnter, problem, say } from "../ui.ts";
import { addressBlock, ask, review } from "./payments.ts";

/** Only a drawing; every sum itself comes from the wallet. */
const share = (part: string, all: string): number => (all === "0" ? 0 : Number(BigInt(part) * 1000n / BigInt(all)) / 1000);
const left = (ms: number): string => span(Math.max(60_000, ms - Date.now()));
/** A setting, not a moment: "30 minutes", "24 hours". */
const long = (ms: number): string => (ms === 0 ? "no time" : ms < 90 * 60_000 ? span(ms) : ms % 86_400_000 === 0 && ms > 86_400_000 ? span(ms) : `${Math.round(ms / 3_600_000)} hours`);

/** The last step before a payment, with what the wallet has to say about it:
 * boxes to tick, a wait to begin in place of a signature, or no button. */
export function gate(d: Preview, label: string, busy: string, run: () => Promise<void>, bad: Problem, waiting: () => void): { el: HTMLElement; button: HTMLButtonElement | null } {
  const list = d.notices, wait = list.find((n) => n.level === "wait"), ticks: HTMLInputElement[] = [];
  const el = h("div", { class: "notices" }, ...list.map((n, i) => {
    if (n.level !== "confirm") return h("p", { class: n.level === "block" ? "problem free" : n.level === "wait" ? "note warn" : "note" }, n.text);
    const box = h("input", { type: "checkbox", id: `yes-${i}` });
    ticks.push(box);
    return h("div", { class: "tick" }, box, h("label", { for: `yes-${i}` }, n.text));
  }));
  if (list.some((n) => n.level === "block")) return { el, button: null };
  return { el, button: button(wait ? `Start the wait of ${left(wait.untilMs ?? 0)}` : label, "primary", async () => {
    if (ticks.some((t) => !t.checked)) throw new Error("Read each point and tick it, or go back.");
    if (!wait) { await run(); return; }
    await call("wait_start", { draft: d.draft });
    say("It is waiting. Nothing is signed yet."); waiting();
  }, bad, wait ? "One moment" : busy) };
}

const WHY: Record<WaitView["why"], string> = {
  stranger: "A large first payment to somebody new", over_pocket: "More than your pocket of these 24 hours", new_vault: "A large first sum into a new vault",
};
/** Payments that are not signed yet, each with its stop. */
export function waits(): { el: HTMLElement; set(v: View): void; stop(): void } {
  const list = h("ul", { class: "locks waits" }), bad = problem(), el = h("div", null, h("h2", null, "Waiting to leave"), list, bad.el);
  bad.el.classList.add("free");
  let last = "", all: WaitView[] = [];
  const lines = new Map<string, HTMLElement>();
  const tick = (): void => all.forEach((w) => { const p = lines.get(w.id); if (p) text(p, `${WHY[w.why]}. ${w.over ? "The wait is over. Nothing leaves until you send it." : `${left(w.untilMs)} left. Nothing is signed yet.`}`); });
  show(el, false);
  return {
    el,
    set(v) {
      all = v.pocket?.waits ?? [];
      show(el, all.length > 0);
      const key = JSON.stringify(all);
      if (key !== last) {
        last = key; lines.clear();
        put(list, ...all.map((w) => {
          const line = h("p");
          lines.set(w.id, line);
          return h("li", null, h("div", null, h("strong", { title: w.to }, `To ${short(w.to)}`), line), h("span", { class: "sum" }, amount(w.amount)),
            h("div", { class: "actions" }, w.over ? button("Send now", "primary", async () => review(await call("wait_send", { id: w.id }), "Send"), bad) : null,
              button("Stop it", "plain", async () => { await call("wait_stop", { id: w.id }); say("Stopped. Nothing left your wallet."); }, bad)));
        }));
      }
      tick();
    },
    stop: ticker(10_000, tick),
  };
}

function change(now: PocketRules): void {
  dialog("Change your pocket", (close) => {
    const bad = problem(), limit = amountField("Can leave in 24 hours", "Payments, contracts and money for paying offline count together.");
    const large = amountField("A first payment is large above", "To somebody you never paid before.");
    limit.input.value = amount(now.limit).replaceAll(",", ""); large.input.value = amount(now.large).replaceAll(",", "");
    const wait = h("select", { id: "stranger-wait" }, ...[...new Set([30, 120, 1440, 4320, Math.round(now.waitMs / 60_000)])].sort((a, b) => a - b).map((m) => h("option", { value: String(m * 60_000) }, long(m * 60_000))));
    wait.value = String(Math.round(now.waitMs / 60_000) * 60_000);
    const go = button("Change", "primary", async () => {
      const d = await call("pocket_set", { limit: limit.input.value, large: large.input.value, waitMs: Number(wait.value) });
      close(); if (d) review(d, "Change"); else say("Changed");
    }, bad);
    const f = h("div", null, limit.el, h("div", { class: "pair" }, large.el, h("div", { class: "field" }, h("label", { for: "stranger-wait" }, "It then waits"), wait)), h("p", { class: "note" }, "What is stricter counts at once. What is looser counts after 24 hours, and you can put it back until then."), bad.el, h("div", { class: "actions" }, go));
    onEnter(f, () => go);
    return [f];
  });
}

/** On Limits: how much can leave today, and what somebody else could take. */
export function pocketPart(view: () => View): { el: HTMLElement; set(v: View): void; stop(): void } {
  const whole = h("span"), part = h("span", { class: "part" }), of = h("p", { class: "under" }), nextText = h("p"), next = h("div", { class: "notice" }, nextText, button("Keep it as it is", "plain", async () => {
    const r = p()?.rules;
    if (!r) return;
    const plain = (m: string): string => amount(m).replaceAll(",", ""), d = await call("pocket_set", { limit: plain(r.limit), large: plain(r.large), waitMs: r.waitMs });
    if (d) review(d, "Keep it"); else say("Your pocket stays as it is");
  }));
  const dial = edge(250, 96, "How much of the pocket is left"), bad = problem(), waiting = waits();
  bad.el.classList.add("free");
  const p = (): View["pocket"] => view().pocket;
  const f = facts([
    ["Someone with this computer and its key can take at most", () => (p() ? `${amount(p()?.reach ?? "")} BHRAM` : "—")],
    ["Of it, ready for paying without internet", () => (p() ? `${amount(p()?.offline ?? "")} BHRAM` : "—")],
    ["A first payment to somebody new waits", () => { const x = p()?.rules; return x ? `${long(x.waitMs)}, above ${amount(x.large)} BHRAM` : "—"; }],
  ]);
  const spareText = h("p"), spare = h("div", { class: "notice" }, spareText, button("Put it in the vault", "plain", async () => {
    const s = view().safes.find((x) => x.isOwner && x.can.includes("putin")), n = p()?.spare;
    if (!s || !n) throw new Error("Start your vault first. Its page is Vault.");
    review(await call("prepare", { act: { do: "safein", vault: s.id, amount: amount(n).replaceAll(",", ""), recovery: "" } }), "Put in");
  }, bad));
  const el = h("div", null, h("div", { class: "hero vault pocket" }, h("div", null, h("h2", { class: "small" }, "Left in your pocket"),
    h("p", { class: "balance" }, whole, part, h("span", { class: "unit" }, "BHRAM")), of,
    h("div", { class: "actions" }, button("Change", "plain", () => { const x = p(); if (x) change(x.rules); })), next, bad.el),
  h("div", { class: "column" }, dial.el)), spare, f.el, waiting.el);
  return {
    el, stop: waiting.stop,
    set(v) {
      const x = v.pocket, b = x ? split(x.left) : null;
      show(el, v.ready.pocket);
      text(whole, b ? b.whole : "—"); text(part, b?.part ? `.${b.part}` : "");
      text(of, x ? `of ${amount(x.rules.limit)} in any 24 hours. More than that waits a day, and you can stop it.` : "");
      dial.set(x ? share(x.left, x.rules.limit) : null);
      text(nextText, x?.next ? `From ${fullDate(x.next.fromMs)} your pocket is ${amount(x.next.limit)} BHRAM, and a first payment above ${amount(x.next.large)} waits ${long(x.next.waitMs)}. Not you? Keep it as it is.` : ""); show(next, x?.next != null);
      text(spareText, x?.spare ? `${amount(x.spare)} BHRAM lie outside the vault and above your pocket. In the vault a thief could not take them at once.` : ""); show(spare, x?.spare != null);
      f.update(); waiting.set(v);
    },
  };
}

const ago = (x: HeirView): string => `The last sign of life was on ${fullDate(x.seenMs)}.`;
/** For every screen: an heir has asked although somebody is still here. */
export function heirSign(v: View): string {
  const s = v.safes.find((x) => x.heir !== null && !x.heir.mine && x.heir.readyMs !== null), at = s?.heir?.readyMs;
  return s && at ? `Your heir has asked for everything in your vault, ${amount(s.amount)} BHRAM. It goes to them ${at > Date.now() ? `on ${fullDate(at)}` : "at any moment"}. You are here? Say so now.` : "";
}

/** On Vault: who gets it if both keys fall silent. */
export function heirPart(): { el: HTMLElement; set(s: SafeView | null): void } {
  const el = h("div"), bad = problem();
  bad.el.classList.add("free");
  let last = "?";
  const name = (s: SafeView, title: string): HTMLButtonElement => button(title, "plain", () => dialog(title, (close) => {
    const oops = problem(), who = field("Address of the heir", { placeholder: "bhr1…", class: "address-in" }, "Their own wallet. Tell them about it; BHRAM does not. Leave empty for nobody.");
    const go = button("Review", "primary", async () => {
      const heir = who.input.value.trim(), d = await call("prepare", { act: { do: "heir", vault: s.id, heir } });
      close(); review(d, heir ? "Name them" : "Name nobody");
    }, oops);
    onEnter(who.el, () => go);
    return [who.el, h("p", { class: "note" }, "They can do nothing while you or your recovery key sign something at least once a year. BHRAM reminds you."), oops.el, h("div", { class: "actions" }, go)];
  }));
  const move = (s: SafeView, step: HeirMove, label: string): HTMLButtonElement => ask(label, () => ({ do: "heirmove", vault: s.id, step }), label, bad);
  return {
    el,
    set(s) {
      const x = s?.heir ?? null, key = JSON.stringify([s?.id, x, Math.floor(Date.now() / 60_000)]);
      show(el, x !== null);
      if (key === last) return;
      last = key;
      if (!s || !x) { put(el); return; }
      const can = (c: HeirView["can"][number]): boolean => x.can.includes(c), asked = x.readyMs;
      put(el, h("h2", null, x.mine ? "You are the heir" : "Your heir"),
        asked !== null ? h("p", { class: x.mine ? "lead" : "problem" }, x.mine ? `You have asked for everything in this vault. It is yours from ${fullDate(asked)}, unless one of its keys signs before.`
          : `Your heir has asked for everything. It goes to them on ${fullDate(asked)}, unless you say that you are here.`)
          : h("p", { class: "quiet" }, x.mine ? `If neither key of this vault signs anything, you can ask for everything from ${fullDate(x.asksFromMs)}. Then 30 more days pass.`
            : x.address ? `If neither of your keys signs anything for a year, they can ask for everything from ${fullDate(x.asksFromMs)}. Then 30 more days pass, and any signature of yours ends it.`
              : "Nobody is named. If both of your keys are lost, what is in the vault stays there for good."),
        x.address && !x.mine ? addressBlock(x.address) : null, h("p", { class: "note" }, ago(x)), bad.el,
        h("div", { class: "actions" },
          can("alive") ? move(s, "alive", "I am here") : null,
          can("name") ? name(s, x.address ? "Change the heir" : "Name an heir") : null,
          can("inherit") ? move(s, "inherit", "Ask for everything") : null,
          can("finishinherit") ? move(s, "finishinherit", x.mine ? "Take it now" : "Let it go to the heir") : null));
    },
  };
}
