// Pieces shared by the wallet's screens.
import { byId, h, put, svg, uid, type Child } from "../lib/dom.ts";
import { groups } from "../lib/format.ts";
import { emblem, medal, metals } from "./emblem.ts";
import { app, now, words, type Route } from "./state.ts";

const root = byId("wallet");
let redraw: (() => void) | null = null, leave: (() => void)[] = [];
/** Refreshes the visible numbers, never a form. */
export function onRefresh(draw: () => void): void { redraw = draw; draw(); }
export const refreshed = (): void => redraw?.();
/** Runs when the screen is left: a clock, a picture that listens. Call it after `page` or `screen`. */
export function onLeave(stop: () => void): void { leave.push(stop); }

/** Show a screen and move the reader to its heading. */
export function screen(...kids: Child[]): void {
  leave.forEach((f) => f()); leave = []; redraw = null;
  put(root, __DEMO__ ? h("p", { class: "demo-line" }, "Demo with made-up coins. This is not a real wallet.") : null, metals(), h("div", { class: "w" }, ...kids));
  const title = root.querySelector("h1");
  if (title) { title.tabIndex = -1; title.focus({ preventScroll: true }); }
  scrollTo(0, 0);
}
export const narrow = (...kids: Child[]): void => screen(h("div", { class: "narrow" }, ...kids));

export const NAV: [Route, string, string][] = [
  ["home", "Core", "Your balance and what happened last."], ["send", "Send", "Pay an address or a payment link."], ["receive", "Receive", "Your address and its code."], ["history", "Ledger", "Every payment of this wallet."],
  ["private", "Shielded", "Pay without showing who, whom or how much."], ["offline", "Offline", "Not in a browser. Why, and what to use."], ["zones", "Zones", "Smaller networks. Not in a browser."],
  ["budgets", "Limits", "Let a program or a person spend up to a limit."], ["safe", "Vault", "Savings that leave only after a day."], ["programs", "Contracts", "Coins that follow rules."],
  ["earn", "Staking", "Lock coins. Earning needs the desktop app."], ["node", "Nodes", "Which computer this wallet asks."], ["settings", "Settings", "Lock, backup, recovery, password."],
];
const GROUPS = new Set<Route>(["private", "budgets", "earn"]), PHONE = new Set<Route>(["home", "send", "receive", "history"]);
/** Set by main.ts: what a person has to act on, on every screen. */
export const alarms: { draw: () => Child[] } = { draw: () => [] };

/** A page of the open wallet: the same thirteen parts as the desktop app. */
export function page(part: Route, title: string, lead: string, ...kids: Child[]): void {
  const item = (r: Route, n: string): HTMLElement => h("button", { type: "button", class: [GROUPS.has(r) ? "gap-top" : "", PHONE.has(r) ? "" : r === "more" ? "only-phone" : "only-wide"].filter(Boolean).join(" "), "aria-current": r === now.route ? "page" : null, onclick: () => app.go(r) }, emblem(r === "more" ? "settings" : r), h("span", null, n));
  screen(h("div", { class: "purse" },
    h("nav", { class: "tabs", "aria-label": "Wallet" }, ...NAV.map(([r, n]) => item(r, n)), item("more", "More")),
    h("div", { class: "part" }, ...alarms.draw(), part === "home" ? h("h1", { class: "sr" }, title) : h("header", { class: "head" }, medal(part === "more" ? "settings" : part), h("div", null, h("h1", null, title), lead ? h("p", null, lead) : null)), ...kids)));
}

export interface Field { row: HTMLElement; input: HTMLInputElement | HTMLTextAreaElement; bad(text: string): void }
export function field(label: string, props: Record<string, unknown> = {}, hint: Child = null, multi = false): Field {
  const id = uid(), note = h("p", { class: "hint", id: `${id}-n` }, hint), wrong = h("p", { class: "hint note-bad", role: "alert", id: `${id}-w` });
  const seen = hint ? `${id}-n ${id}-w` : `${id}-w`;
  const input = multi ? h("textarea", { id, rows: "4", "aria-describedby": seen, ...props }) : h("input", { id, "aria-describedby": seen, ...props });
  input.addEventListener("input", () => { wrong.textContent = ""; input.removeAttribute("aria-invalid"); });
  return { input, row: h("div", { class: "field" }, h("label", { for: id }, label), input, hint ? note : null, wrong), bad(t) { wrong.textContent = t; input.setAttribute("aria-invalid", "true"); input.focus(); } };
}
const TYPED = { autocomplete: "off", autocapitalize: "none", spellcheck: "false" };
export const typed = (label: string, hint: Child = null, more: Record<string, unknown> = {}, multi = false): Field => field(label, { ...TYPED, ...more }, hint, multi);
export const address = (label: string, hint: Child = null, value = ""): Field => typed(label, hint, { placeholder: "bhr1…", value });
export const money = (label: string, hint: Child = null): Field => field(label, { inputmode: "decimal", autocomplete: "off", placeholder: "0" }, hint);
export const NEW = { type: "password", autocomplete: "new-password" }, OLD = { type: "password", autocomplete: "current-password" };

/** A form that can be sent once at a time and says why it did not work. */
export function form(button: string, fields: Child[], go: () => Promise<void>, blame: Field | null, extra: Child = null, busyText = "Working…"): HTMLFormElement {
  const b = h("button", { class: "btn" }, button), msg = h("p", { class: "msg", role: "alert" });
  return h("form", { class: "stack", novalidate: true, onsubmit: (e: Event) => {
    e.preventDefault();
    if (b.disabled) return;
    b.disabled = true; b.textContent = busyText; msg.textContent = ""; delete msg.dataset["kind"];
    void go().catch((err: unknown) => { if (blame) blame.bad(words(err)); else { msg.textContent = words(err); msg.dataset["kind"] = "bad"; } })
      .finally(() => { b.disabled = false; b.textContent = button; });
  } }, ...fields, h("div", { class: "acts" }, b, extra), msg);
}
/** Room for the answer to a button that stands alone. */
export function says(): { el: HTMLElement; say(text: string): void; bad(e: unknown): void } {
  const el = h("p", { class: "msg", role: "status" });
  return { el, say(t) { el.textContent = t; delete el.dataset["kind"]; }, bad(e) { el.textContent = words(e); el.dataset["kind"] = "bad"; } };
}
export const press = (label: string, kind: "btn" | "btn line" | "quiet", run: () => Promise<void> | void, out?: { say(t: string): void; bad(e: unknown): void }): HTMLButtonElement => {
  const b = h("button", { type: "button", class: kind, onclick: () => {
    out?.say("");
    const r = run();
    if (!(r instanceof Promise)) return;
    b.disabled = true;
    r.catch((e: unknown) => out?.bad(e)).finally(() => { b.disabled = false; });
  } }, label);
  return b;
};
export const back = (to: () => void, label = "Back"): HTMLElement => h("button", { type: "button", class: "quiet back", onclick: to }, label);
export const lede = (t: string): HTMLElement => h("p", { class: "lede" }, t);
export const addr = (a: string): HTMLElement => h("p", { class: "addr", "aria-label": a }, ...(a.length > 200 ? [`${a.slice(0, 16)} … ${a.slice(-12)}`] : groups(a)).map((g) => h("span", { "aria-hidden": "true" }, g)));
export const pairs = (...rows: ([string, Child] | null)[]): HTMLElement => h("dl", { class: "pairs" }, ...rows.filter((r): r is [string, Child] => r !== null && Boolean(r[1])).map(([k, v]) => h("div", null, h("dt", null, k), h("dd", null, v))));
/** Terms and what they mean, for the promises and limits of a part. */
export const terms = (...rows: [string, string][]): HTMLElement => h("dl", { class: "facts terms" }, ...rows.map(([t, p]) => h("div", null, h("dt", null, t), h("dd", null, p))));
export const section = (title: string, ...kids: Child[]): HTMLElement => h("section", null, h("h2", null, title), ...kids);
export const rows = (items: Child[], none: string): HTMLElement => (items.length ? h("ul", { class: "rows" }, ...items.map((i) => h("li", null, i))) : h("p", { class: "empty" }, none));
export const row = (title: Child, sum: Child, under: Child, act: Child): HTMLElement => h("div", { class: "row" }, h("b", null, title), h("span", { class: "n" }, sum), h("span", null, under), h("span", { class: "r" }, act));

export function qrPicture(q: { size: number; dark: string }, label: string): SVGElement {
  let d = "";
  for (let i = 0; i < q.dark.length; i++) if (q.dark[i] === "1") d += `M${i % q.size} ${Math.floor(i / q.size)}h1v1h-1z`;
  return svg("svg", { viewBox: `0 0 ${q.size} ${q.size}`, role: "img", "aria-label": label, "shape-rendering": "crispEdges" }, svg("path", { d, fill: "#000" }));
}
export async function copy(what: string, text: string, out: { say(t: string): void }): Promise<void> {
  try { await navigator.clipboard.writeText(text); out.say(`${what} copied.`); } catch { out.say("This browser did not allow copying. Select the text and copy it by hand."); }
}
