// The list of payments, shared by Home and History, and its detail view.
import { type Act, type CallView, type Payment, type Preview, call } from "../api.ts";
import { h, icon, put } from "../dom.ts";
import { seal } from "../engrave.ts";
import { amount, count, fullDate, groups, incoming, paymentTitle, short, split, when } from "../format.ts";
import { type Problem, button, copy, dialog, problem, say } from "../ui.ts";
import { handOver } from "./joint.ts";
import { gate } from "./pocket.ts";

const STATE: Record<Payment["state"], string> = {
  draft: "Not sent yet", pending: "Waiting for approval", final: "Final", refused: "Refused",
};

export function row(p: Payment): HTMLElement {
  const sign = incoming(p) ? "+" : "";
  const who = p.other ? short(p.other) : "";
  const sub = p.state === "final" ? when(p.timeMs) : STATE[p.state];
  return h("li", null, h("button", { type: "button", class: `pay ${p.state}`, onclick: () => details(p) },
    h("span", { class: "mark", "aria-hidden": "true" }, p.other ? seal(p.other, true) : icon(OWN[p.kind] ?? "coin")),
    h("span", { class: "what" }, h("strong", null, paymentTitle(p)), h("span", null, who)),
    h("span", { class: "when" }, sub),
    figure(p.amount, sign)));
}
/** What stands where the other side's seal would, when there is no other side. */
const OWN: Partial<Record<Payment["kind"], string>> = {
  reward: "sun", staked: "pillar", unstaked: "pillar", bonded: "pillar", unbonded: "pillar", locked: "lock",
  hidden: "private", senthidden: "private", gothidden: "private", revealed: "private", deposit: "offline", note: "offline",
};

/** An amount that lines up with the others at its decimal point. */
export function figure(micro: string, sign = ""): HTMLElement {
  const { whole, part } = split(micro);
  return h("span", { class: "sum aligned" }, h("span", null, `${sign}${whole}`), h("span", { class: "part" }, part ? `.${part}` : ""));
}

/** Re-draws only when something changed, so focus is not lost each tick. */
export function list(empty: HTMLElement): { el: HTMLElement; set(items: Payment[]): void } {
  const el = h("div");
  let last = "";
  return {
    el,
    set(items) {
      const key = JSON.stringify(items);
      if (key === last) return;
      last = key;
      const focused = el.contains(document.activeElement)
        ? [...el.querySelectorAll("button")].indexOf(document.activeElement as HTMLButtonElement) : -1;
      put(el, items.length ? h("ul", { class: "pays" }, ...items.map(row)) : empty);
      if (focused >= 0) el.querySelectorAll("button")[focused]?.focus();
    },
  };
}

export function addressBlock(address: string): HTMLElement {
  // Read as one address by a screen reader, seen as groups of four.
  return h("p", { class: "address", "aria-label": address },
    ...groups(address).map((g) => h("span", { "aria-hidden": "true" }, g)));
}

function details(p: Payment): void {
  const bad = problem();
  dialog(paymentTitle(p), (close) => [
    h("p", { class: "big" }, `${incoming(p) ? "+" : ""}${amount(p.amount)}`, h("span", null, " BHRAM")),
    ...(p.reason ? [h("p", { class: p.state === "refused" ? "problem" : "note" }, p.reason)] : []),
    ...(p.other ? [h("h3", null, incoming(p) ? "From" : "To"), addressBlock(p.other)] : []),
    h("dl", { class: "facts" },
      line("State", STATE[p.state]),
      p.timeMs === null ? null : line("Time", fullDate(p.timeMs)),
      p.fee === "0" ? null : line("Fee", `${amount(p.fee)} BHRAM`),
      p.height === null ? null : line("Block", count(p.height))),
    p.state === "pending" && outgoing.has(p.kind)
      ? h("p", { class: "note" }, "BHRAM keeps asking until there is an answer. If it takes too long you can take the coins back; only one of the two can happen.") : h("span"),
    bad.el,
    p.jointUntilMs !== null ? h("p", { class: "note" }, `Not sent: another wallet has to sign it before ${fullDate(p.jointUntilMs)}. Until then its coins are set aside.`) : h("span"),
    h("div", { class: "actions" }, p.jointUntilMs !== null ? button("Show it for the other device", "primary", async () => { close(); await handOver(p.id); }, bad) : null, button("Copy payment number", "plain", () => copy(p.id, "Payment number copied")),
      p.state === "pending" && (outgoing.has(p.kind) || p.jointUntilMs !== null)
        ? button("Take coins back", "quiet", async () => {
          const d = await call("prepare", { act: { do: "cancel", payment: p.id } });
          close();
          review("Take coins back", d, "Take back", "This sends the same coins to yourself. If the first payment is approved before this, it stands.");
        }, bad) : null),
  ]);
}
const outgoing = new Set<Payment["kind"]>(["sent", "staked", "bonded", "locked", "hidden", "senthidden", "revealed"]);

const line = (k: string, v: string): HTMLElement => h("div", null, h("dt", null, k), h("dd", null, v));

/** What a contract would do to this wallet at worst. */
function effects(c: CallView): Node[] {
  const side = (gives: boolean, title: string): Node[] => {
    const list = c.changes.filter((x) => x.gives === gives);
    return list.length ? [h("h3", null, title), h("ul", { class: "plain" }, ...list.map((x) => h("li", null, h("span", { title: x.asset ?? "" }, x.symbol || short(x.asset ?? "")), h("span", { class: "sum" }, x.amount))))] : [];
  };
  return [...side(true, "You give at most"), ...side(false, "You get at least"),
    ...(c.changes.length ? [h("p", { class: "hint" }, "The network refuses it if it would turn out worse than this.")] : []),
    ...(c.signsInside ? [h("p", { class: "note" }, "This contract sees your signature and may act in your name, within its rules, for this one use.")] : [])];
}

/** Second step of every action that is not a plain payment: the exact cost. */
export function review(title: string, d: Preview, verb: string, note?: string): void {
  const bad = problem();
  dialog(title, (close) => {
    const last = gate(d, verb, "Signing", async () => {
      await call("confirm", { draft: d.draft });
      close(); say("Waiting for approval");
    }, bad, close);
    return [
    ...(d.amount === "0" ? [] : [h("p", { class: "big" }, amount(d.amount), h("span", null, " BHRAM"))]),
    ...(note ? [h("p", null, note)] : []),
    ...(d.call ? effects(d.call) : []),
    h("dl", { class: "facts" }, line("Fee", `${amount(d.fee)} BHRAM`), line("Left to spend after", `${amount(d.left)} BHRAM`)),
    last.el, bad.el,
    h("div", { class: "actions" }, last.button, button("Cancel", "quiet", close))];
  });
}

/** Ask for the exact cost, then show it. Used by one-click actions. */
export const ask = (label: string, act: () => Act, verb: string, note: string, bad: Problem): HTMLButtonElement =>
  button(label, "plain", async () => review(label, await call("prepare", { act: act() }), verb, note), bad);
