// The vault: savings behind two keys. No single one can take everything at
// once; each can say no to the other. The contract decides, `can` says what is
// possible now, and this only words it.
import { type Act, type SafeLeaving, type SafeMove, type SafeStep, type SafeView, type View, call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { amount, fullDate, short, span, split } from "../format.ts";
import { type Ctx, type Screen, amountField, button, dialog, field, head, onEnter, problem, say, terms, unconnected, copy } from "../ui.ts";
import { door } from "../door.ts";
import { handOver, takeOver } from "./joint.ts";
import { addressBlock, ask, review } from "./payments.ts";
import { startSafe } from "./firstsafe.ts";
import { heirPart } from "./pocket.ts";

const left = (l: SafeLeaving): string => span(Math.max(60_000, l.readyMs - Date.now()));

/** What is happening in one vault, for its page and every other screen. */
function alarmLine(s: SafeView, l: SafeLeaving): string {
  const sum = `${amount(l.amount)} BHRAM`;
  if (l.shut) return `The vault that should get ${sum} is closed or stopped. Nothing leaves by itself. Take it back, or let it go to that person's own address.`;
  if (l.over) return `The wait is over: ${sum} can leave the vault at any moment. You can still say no.`;
  if (s.stage === "recovery") {
    return s.isOwner ? `Your recovery key wants to take everything from the vault, ${sum}, in ${left(l)}. Not you? Say no now.`
      : `The recovery key takes everything from the vault, ${sum}, in ${left(l)}.`;
  }
  if (s.stage === "both") return `Both keys sent ${sum} from the vault to ${short(l.to)}. They leave in ${left(l)}.`;
  return s.isOwner ? `${sum} leave the vault for ${short(l.to)} in ${left(l)}. Not you? Say no now.`
    : `The owner's key takes ${sum} from the vault to ${short(l.to)} in ${left(l)}. Not the owner? Say no now.`;
}

/** For the frame around every screen, of all vaults: until the coins are gone
 * or stopped, also after the wait. Empty when nothing is leaving. */
export function leaving(v: View): string {
  const all = v.safes.filter((s) => s.alarm && s.leaving).sort((a, b) => (a.leaving?.readyMs ?? 0) - (b.leaving?.readyMs ?? 0)), s = all[0];
  return s?.leaving ? alarmLine(s, s.leaving) + (all.length > 1 ? ` Coins are leaving ${all.length} vaults.` : "") : "";
}

export function safe(ctx: Ctx): Screen {
  const whole = h("span"), part = h("span", { class: "part" }), body = h("div"), bad = problem(), back = h("p", { class: "under" }), poor = h("p", { class: "problem" });
  bad.el.classList.add("free");
  let last = "?";
  const pick = h("select", { "aria-label": "Vault", onchange: () => { last = "?"; self.update?.(ctx.view()); } });
  /** The one the buttons speak of: the chosen one, else the first; those
   * with an alarm come first. */
  const chosen = (): SafeView | null => { const all = ctx.view().safes; return all.find((s) => s.id === pick.value) ?? all[0] ?? null; };
  const form = (title: string, lead: Node[], who: [string, string] | null, verb: string, act: (a: string, w: string) => Act, sums = true): void =>
    dialog(title, (close) => {
      const oops = problem(), sum = amountField("Amount"), to = who ? field(who[0], { placeholder: "bhr1…", class: "address-in" }, who[1]) : null;
      const go = button("Review", "primary", async () => {
        const d = await call("prepare", { act: act(sum.input.value, to?.input.value ?? "") });
        close(); review(d, verb);
      }, oops);
      const f = h("div", null, ...lead, sums ? sum.el : null, to?.el ?? null, oops.el, h("div", { class: "actions" }, go));
      onEnter(f, () => go);
      return [f];
    });
  const fresh = button("Two keys, no pocket", "quiet", () => form("A plain vault with two keys", [
    h("p", null, "The coins stay yours. From now on they leave only after a day, and you can say no until then."),
    h("p", { class: "note" }, "Keep the recovery words away from this device. Nobody can take everything at once with one key, but each key can block the vault."),
    h("p", { class: "note" }, "Put a little BHRAM into the recovery wallet too. Without it that wallet cannot pay the small fee for saying no.")], ["Recovery address", "A second wallet with its own 24 words, kept somewhere else. It cannot be changed later."], "Put in", (a, w) => ({ do: "safein", vault: "", amount: a, recovery: w })));
  const begin = button("Start your vault", "primary", () => startSafe(() => ctx.go("safe"))), early = h("p", { class: "note" }, "A vault starts as soon as some coins are here.");
  const follow = button("I am somebody's heir", "quiet", () => dialog("The vault you are the heir of", (close) => {
    const oops = problem(), at = field("Address of the vault", { placeholder: "bhrv1…", class: "address-in" }, "The owner has it. It starts with bhrv1.");
    const go = button("Watch it", "primary", async () => { await call("safe_follow", { address: at.input.value }); close(); say("BHRAM watches this vault now"); }, oops);
    onEnter(at.el, () => go);
    return [h("p", null, "The network does not tell you by itself that somebody named you."), at.el, oops.el, h("div", { class: "actions" }, go)];
  }));
  const doorText = h("div"), poorOther = h("div", { class: "notice" }, h("p", { class: "problem free" }, "The recovery wallet has no coins for fees. In need it could neither say no nor fetch anything."),
    button("Send it some", "plain", async () => { const s = chosen(); if (s) review(await call("prepare", { act: { do: "safefeed", vault: s.id } }), "Send"); }, bad));
  const sign = button("Sign with this key", "quiet", () => takeOver());

  const step = (s: SafeView, m: SafeStep, label: string): HTMLButtonElement =>
    ask(label, () => ({ do: "safemove", vault: s.id, step: m, to: "" }), label, bad);
  /** The recovery wallet gets it: never without asking about that wallet. */
  const rescue = (s: SafeView): HTMLButtonElement => button("Send everything to the recovery wallet", "danger", () => dialog("Send everything to the recovery wallet", (close) => {
    const oops = problem(), sure = h("input", { type: "checkbox", id: "still-mine" });
    const go = button("Review", "danger", async () => {
      if (!sure.checked) throw new Error("Tick the box if this is true.");
      const d = await call("prepare", { act: { do: "safemove", vault: s.id, step: "rescue", to: "" } });
      close(); review(d, "Send everything");
    }, oops);
    return [h("p", { class: "lead" }, "Do you still have the recovery wallet, and only you?"),
      h("p", null, "If its words were stolen or lost, do not do this: the coins would be gone. Say no instead."), addressBlock(s.recovery),
      h("div", { class: "tick" }, sure, h("label", { for: "still-mine" }, "I can open that wallet, and nobody else can.")), oops.el, h("div", { class: "actions" }, go, button("Cancel", "quiet", close))];
  }));
  /** Everything to any address, with both keys. */
  const agree = (s: SafeView): HTMLButtonElement => button("Move with both keys", "plain", () => dialog("Move with both keys", (close) => {
    const oops = problem(), to = field("To", { placeholder: "bhr1…", class: "address-in" }, "Everything in the vault goes there after 24 hours.");
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: { do: "safemove", vault: s.id, step: "agree", to: to.input.value } });
      close();
      review(d, "Sign", async (paid) => { if (paid.jointUntilMs !== null) await handOver(paid.id); else say("Waiting for approval"); });
    }, oops);
    onEnter(to.el, () => go);
    return [h("p", null, "One key alone cannot do this. It is the way to a new vault, and out of a dispute."), to.el, oops.el, h("div", { class: "actions" }, go)];
  }));

  const actions = (s: SafeView): (HTMLElement | null)[] => {
    const can = (m: SafeMove): boolean => s.can.includes(m), l = s.leaving;
    return [
      can("takeback") ? step(s, "takeback", l?.shut ? "Take it back" : l?.askedHere ? "Keep them in" : "No, keep them in") : null,
      can("refusefetch") ? step(s, "refusefetch", "No, this was not me") : null,
      can("refuse") ? step(s, "refuse", s.stage === "quiet" ? "The owner's key is stolen: close it" : "No, this was not the owner") : null,
      can("finish") ? step(s, "finish", l?.shut ? "Let it go" : l?.toMe ? "Take them now" : "Let them go") : null,
      can("putin") ? button("Put coins in", s.stage === "quiet" ? "primary" : "plain", () => form("Put coins in", [h("p", null, "They join the coins in the vault.")], null, "Put in", (a) => ({ do: "safein", vault: s.id, amount: a, recovery: "" }))) : null,
      can("ask") ? button("Take coins out", "plain", () => form("Take coins out", [h("p", null, "They arrive after 24 hours. You can say no at any time before.")], ["To", "Leave empty for your own balance."], "Start the day", (a, w) => ({ do: "safeout", vault: s.id, amount: a, to: w }))) : null,
      can("fetch") ? step(s, "fetch", "I lost my main wallet") : null,
      can("agree") ? agree(s) : null,
      // Never as the answer to a fetch: it would give that key everything now.
      can("rescue") && s.stage !== "recovery" ? rescue(s) : null,
    ];
  };
  const wheel = door(), heir = heirPart();
  const self: Screen = {
    leave: wheel.stop,
    el: h("section", { class: "wide", "aria-label": "Vault" },
      head("Vault", "For savings. They leave only after 24 hours, and until then you can say no, even if a thief has this computer.", "safe"),
      ...(ctx.view().ready.safe ? [h("div", { class: "hero vault" }, h("div", null, h("h2", { class: "small" }, "In the vault"), pick, h("p", { class: "balance" }, whole, part, h("span", { class: "unit" }, "BHRAM")), back, poor,
        body, poorOther, early, bad.el, h("div", { class: "actions" }, begin, sign, follow, fresh)), wheel.el), doorText, heir.el] : [unconnected()]),
      h("h2", null, "How it protects you"), terms(
        ["Two keys", "This wallet and a recovery wallet that you keep somewhere else. No single key can take everything at once."],
        ["The wait", "It helps only if you look: once a day here, once a week for the recovery key. BHRAM warns you on both whenever coins are leaving."],
        ["Main wallet lost", "The recovery wallet fetches everything. That takes 7 days, so that you can say no if it was not you."],
        ["One key stolen", "Say no. After that only both keys together move the coins, so the thief gets nothing. If you have both, move them to a new vault."],
        ["What it cannot do", "If both keys are stolen, or both are lost, nothing helps. Nor if one is lost and the other stolen."])),
    update(v) {
      const names = v.safes.map((x) => `${amount(x.amount)} BHRAM${x.isOwner ? "" : x.isRecovery ? ", as recovery" : ", as heir"}, ${x.leaving ? "leaving" : x.stage === "quiet" ? "at rest" : x.stage === "closed" ? "closed" : "in dispute"} (${short(x.id)})`), at = pick.value;
      if (names.join("|") !== pick.dataset["is"]) {
        pick.dataset["is"] = names.join("|");
        put(pick, ...v.safes.map((x, i) => h("option", { value: x.id }, names[i] ?? "")));
        if (v.safes.some((x) => x.id === at)) pick.value = at;
      }
      show(pick, v.safes.length > 1);
      const s = chosen(), b = s ? split(s.amount) : null, l = s?.leaving ?? null;
      wheel.set(s); heir.set(s);
      text(whole, b ? b.whole : "0"); text(part, b?.part ? `.${b.part}` : "");
      text(back, !s ? "" : `${s.isOwner ? `Recovery wallet ${short(s.recovery)}` : s.isRecovery ? `You hold the recovery key. The owner is ${short(s.owner)}` : `You are the heir. The owner is ${short(s.owner)}`}${s.inherited ? `. Through the wallet ${short(s.inherited)} that you recovered` : ""}`);
      const broke = s !== null && s.stage !== "closed" && v.balance?.spendable === "0";
      text(poor, broke ? "This wallet has no BHRAM to spend, so it could not pay the small fee for saying no. Send it a little." : ""); show(poor, broke);
      const none = !v.safes.some((x) => x.isOwner && x.stage !== "closed"), soon = v.pocket === null || v.pocket.first === "0";
      show(fresh, none); show(begin, none && v.ready.pocket && !soon); show(early, none && v.ready.pocket && soon);
      show(poorOther, s?.isOwner === true && s.recoveryEmpty && s.stage !== "closed");
      const door = s?.isOwner && s.id === v.pocket?.vault ? v.pocket.address : null;
      if (doorText.dataset["is"] !== (door ?? "")) {
        doorText.dataset["is"] = door ?? "";
        put(doorText, door ? h("div", null, h("h2", null, "Its own address"), h("p", { class: "quiet" }, "Give this one to people who pay you: their coins go straight into the vault."), addressBlock(door), h("div", { class: "actions" }, button("Copy", "plain", () => copy(door, "Address copied")))) : null);
      }
      const key = JSON.stringify([s, Math.floor(Date.now() / 60_000)]);
      if (key === last) return;
      last = key;
      put(body, ...(!s ? [] : [
        l ? h("p", { class: s.alarm ? "problem" : "lead" }, alarmLine(s, l)) : null,
        l && !(s.stage === "recovery" && s.isOwner) ? h("div", null, h("h3", null, "They go to"), addressBlock(l.to)) : null,
        l ? h("p", { class: "under" }, `${fullDate(l.readyMs)}${l.askedHere ? ". Asked for on this device" : ". Not asked for on this device"}`) : null,
        s.stage === "dispute" ? h("p", { class: "lead" }, "The two keys disagree. The coins are safe, but only both keys together can move them.") : null,
        s.stage === "closed" ? h("p", { class: "quiet" }, "The network knows this vault no more: it has paid everything out.") : null,
        h("div", { class: "actions" }, ...actions(s))]).filter((x) => x !== null));
    },
  };
  return self;
}
