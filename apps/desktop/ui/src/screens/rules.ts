// New rules by vote, parts of the network that stand still, their traps, and
// the question before an update. Nothing here changes a rule or installs a
// program without the person's yes. Shares are drawn from the bonds as the
// chain has them; nothing is estimated.
import { type Part, type StopView, type UpdateView, type View, call } from "../api.ts";
import type { RuleChange } from "../coming.ts";
import { h, put, show, text } from "../dom.ts";
import { amount, count, fullDate, short, span } from "../format.ts";
import { type Ctx, button, dialog, field, meter, onEnter, problem, say } from "../ui.ts";

export const PART: Record<Part, string> = { private: "Shielded", offline: "Offline", zones: "Zones", contracts: "Contracts", island: "Islands" };
const WHY: Record<StopView["why"], string> = {
  trap: "Somebody proved that it can be broken, and the network stopped it in the same block.",
  failed: "Its own work failed at the start of a block.",
  count: "Its books did not match the coins it holds.",
  itself: "It stopped itself.",
};
const why = (s: StopView): string => (s.part === "private" && s.why === "itself" ? "Its two independent checks disagreed about a proof." : WHY[s.why]);
/** `room` is told only by a network where coins may still leave. */
const out = (s: StopView): string => s.room === undefined ? "Nothing goes in or out for now, on any computer. What you hold there is not spent."
  : `Nothing goes in. Coins can still leave: ${amount(s.room)} BHRAM more today, for everybody together.`;

/** On Core: what stands still, in a sentence each. */
export function stopped(go: () => void): { el: HTMLElement; set(v: View): void } {
  const el = h("div");
  let last = "";
  return { el, set(v) {
    const key = JSON.stringify(v.stops);
    if (key === last) return;
    last = key;
    put(el, ...v.stops.map((s) => h("div", { class: "notice", role: "status" }, h("p", null, h("strong", null, `${PART[s.part]} is stopped. `), `${why(s)} ${out(s)} Everything else goes on.`), button("See more", "plain", go))));
  } };
}

/** On Nodes: every part, its trap, and why it stands still. */
export function partsPart(): { el: HTMLElement; set(v: View): void } {
  const list = h("ul", { class: "locks" }), prize = h("p", { class: "quiet" }), el = h("div", null, h("h2", null, "Parts of the network"), prize, list);
  let last = "";
  return { el, set(v) {
    const t = v.rules?.traps, key = JSON.stringify([v.stops, t]);
    show(el, v.stops.length > 0 || (t?.parts.length ?? 0) > 0);
    if (key === last) return;
    last = key;
    text(prize, t?.parts.length ? `Each part holds a trap that nobody should be able to open. Whoever proves that one can be opened is paid ${amount(t.prize)} BHRAM, and that part stops in the same block. Nobody has to decide it.` : "");
    show(prize, prize.textContent !== "");
    const runs = (t?.parts ?? []).filter((p) => !v.stops.some((s) => s.part === p));
    put(list, ...v.stops.map((s) => h("li", null, h("div", null, h("strong", null, PART[s.part]), h("p", { class: "bad" }, `${s.why === "trap" ? "Trap opened. " : ""}${why(s)}`), h("p", null, out(s))), h("span", { class: "sum" }, h("small", null, `Stopped at block ${count(s.height)}`)))),
      ...runs.map((p) => h("li", null, h("div", null, h("strong", null, PART[p])), h("span", { class: "sum" }, h("small", null, "Running, trap closed")))));
  } };
}

/** For every screen: a day is set and this program cannot follow. */
export function rulesSign(v: View): string {
  const c = v.rules?.changes.filter((x) => x.fromMs !== null && !x.known).sort((a, b) => (a.fromMs ?? 0) - (b.fromMs ?? 0))[0];
  return c?.fromMs ? `The network takes new rules on ${fullDate(c.fromMs)}, and this version of BHRAM does not know them. Install a version that does before then. Your coins stay yours either way.` : "";
}

const part = (n: string, all: string): number => Number(n) / (Number(all) || 1);
const percent = (n: string, all: string): string => `${(part(n, all) * 100).toFixed(1)}%`;
const titleOf = (c: RuleChange): string => `${c.repair ? "Repair of" : "New rules for"} ${c.parts.map((p) => PART[p.part]).join(", ")}`;
const step = (p: RuleChange["parts"][number]): string => `${PART[p.part]}: ${p.from === null ? `new, version ${p.to}` : p.from === p.to ? `other settings, version ${p.to}` : `version ${p.from} becomes ${p.to}`}${p.open ? "" : ", closed for new money"}`;

/** How far it is, in the order it happens. */
function where(c: RuleChange, now = Date.now()): string {
  if (c.fromMs !== null) return c.fromMs > now ? `Decided. It comes on ${fullDate(c.fromMs)}, if bonds with more than two thirds are ready then.` : "Its day has come. It waits until bonds with more than two thirds are ready.";
  if (c.sinceMs !== null) return `More than two thirds want it since ${fullDate(c.sinceMs)}. If that lasts ${span(c.supportMs)}, it gets a day ${span(c.noticeMs)} later.`;
  return `Published on ${fullDate(c.publishedMs)}. Nothing happens unless more than two thirds want it for ${span(c.supportMs)}.`;
}

function ballot(c: RuleChange, want: "wants" | "ready" | "none"): void {
  const title = want === "none" ? "Take my vote back" : want === "ready" ? "Say that this computer is ready" : "Vote for these rules";
  dialog(title, (close) => {
    const bad = problem(), pw = field("Password", { type: "password", autocomplete: "current-password" });
    const go = button(want === "none" ? "Take it back" : want === "ready" ? "I am ready" : "Vote", "primary", async () => {
      await call("rules_vote", { password: pw.input.value, change: want === "none" ? "" : c.id, ready: want === "ready" });
      close(); say(want === "none" ? "Your vote is taken back." : "Your vote is sent.");
    }, bad, "Sending");
    const f = h("div", null, h("p", { class: "lead" }, titleOf(c)), h("ul", null, ...c.parts.map((p) => h("li", null, step(p)))),
      h("p", { class: want === "none" ? "quiet" : c.text ? "quiet" : "problem free" }, want === "none" ? "You can vote again in a later round." : c.text ?? "Nobody has shown this node the description. Do not vote for what you cannot read."),
      want === "ready" ? h("p", { class: "note" }, "On its day this computer follows the new rules by itself. If the network stands still after the change, it goes back to the old rules by itself.") : null,
      h("p", { class: "note" }, "One vote a round. It never touches anybody's coins: no rule can name a person or a coin."), pw.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(f, () => go);
    return [f];
  });
}

/** `full`: with votes, on Nodes. Otherwise what it means here, on Settings. */
export function rulesPart(ctx: Ctx, full: boolean): { el: HTMLElement; set(v: View): void } {
  const list = h("div"), trial = h("p", { class: "note" });
  const el = h("div", null, full ? h("h2", null, "New rules") : null, full ? h("p", { class: "quiet" }, "Anybody can propose rules. Validators vote with their bonds, and nobody else decides. No vote can touch a coin, its owner or the limit of all coins.") : null, list, trial);
  let last = "";
  return { el, set(v) {
    const r = v.rules, key = JSON.stringify([r, v.update.configured, Math.floor(Date.now() / 60_000)]);
    show(el, v.ready.rules && r != null && (full || r.changes.length > 0));
    if (key === last || !r) return;
    last = key;
    const name = (id: string): string => { const c = r.changes.find((x) => x.id === id); return c ? titleOf(c) : `The rules ${short(id)}`; };
    text(trial, full && r.trial ? `${name(r.trial.change)} came last. If the network stands still before ${fullDate(r.trial.endsMs)}, it goes back to the rules before.` : ""); show(trial, trial.textContent !== "");
    put(list, ...(r.changes.length ? r.changes.map((c) => {
      const here = c.known ? "This version of BHRAM knows them." : "This version of BHRAM does not know them. Without an update it stops on that day, and your coins stay as they are.";
      if (!full) return h("div", { class: "row" }, h("div", null, h("strong", null, c.fromMs === null ? `${titleOf(c)}, not decided` : `${titleOf(c)}, from ${fullDate(c.fromMs)}`), h("p", { class: "hint" }, here)), button("Read it", "plain", () => ctx.go("node")));
      const may = r.voter && r.againMs === null;
      return h("article", { class: "change" }, h("h3", null, titleOf(c)), h("p", { class: "said" }, c.text ?? "Nobody has shown this node the description."),
        h("p", null, c.parts.map(step).join(". ") + "."),
        meter(part(c.wants, c.all), `${percent(c.wants, c.all)} of the bonds want it`, 2 / 3), h("p", null, `${percent(c.wants, c.all)} of the bonds want it, ${percent(c.ready, c.all)} are ready. More than 66.7% decide.`),
        h("p", null, where(c)), h("p", { class: c.known || c.fromMs === null ? "note" : "problem free" }, here),
        c.mine === "none" ? null : h("p", { class: "note" }, c.mine === "ready" ? "You voted for it and said that this computer is ready." : "You voted for it."),
        r.voter && r.againMs !== null ? h("p", { class: "note" }, `You can vote again from ${fullDate(r.againMs)}.`) : null,
        h("div", { class: "actions" }, may && c.mine === "none" ? button("Vote for it", "plain", () => ballot(c, "wants")) : null,
          may && c.known && c.mine !== "ready" ? button("This computer is ready", "plain", () => ballot(c, "ready")) : null,
          may && c.mine !== "none" ? button("Take my vote back", "quiet", () => ballot(c, "none")) : null,
          !c.known ? button("Look for an update", "plain", () => ctx.go("settings")) : null, button("Copy its number", "quiet", async () => { await navigator.clipboard.writeText(c.id); say("Number copied"); })));
    }) : [h("p", { class: "quiet" }, "Nobody has proposed any.")]));
  } };
}

/** Never installed without this yes. */
export function askInstall(u: UpdateView, v: View): void {
  dialog("Install this update?", (close) => {
    const bad = problem(), sign = rulesSign(v);
    return [h("p", { class: "lead" }, `Version ${u.available ?? ""}`), h("h3", null, "What the publisher says about it"),
      h("p", { class: "quiet", style: "white-space:pre-line" }, u.notes?.trim() || "Nothing. You can say no and ask."),
      ...(sign ? [h("p", { class: "note warn" }, sign)] : []),
      h("p", { class: "note" }, "BHRAM checks the publisher's signature, closes and starts again. Your wallet and your coins stay as they are."), bad.el,
      h("div", { class: "actions" }, button("Install and restart", "primary", async () => { await call("update_install", {}); }, bad, "Installing"), button("Not now", "quiet", close))];
  });
}
