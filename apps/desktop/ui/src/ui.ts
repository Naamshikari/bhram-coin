// Pieces shared by the screens.
import type { Settings, View } from "./api.ts";
import { h, icon, put, text, uid } from "./dom.ts";
import { medal } from "./emblem.ts";

export type Route =
  | "home" | "send" | "receive" | "history" | "earn" | "validator"
  | "private" | "offline" | "island" | "zones" | "budgets" | "safe" | "programs"
  | "node" | "recovery" | "settings";

export interface Ctx {
  view(): View;
  settings(): Settings;
  setSettings(s: Settings): void;
  go(route: Route): void;
  /** Re-read everything (after the wallet was opened, closed or made). The
   * password just typed saves asking again if a network is chosen next. */
  reload(typed?: string): Promise<void>;
}
export interface Screen { el: HTMLElement; update?: (v: View) => void; leave?: () => void }

const messageOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));

let sayTimer = 0;
/** A short confirmation at the bottom. It floats, so nothing moves. */
export function say(message: string): void {
  const el = document.getElementById("says");
  if (!el) return;
  text(el, message);
  el.classList.add("on");
  window.clearTimeout(sayTimer);
  sayTimer = window.setTimeout(() => el.classList.remove("on"), 3200);
}

export interface Problem { el: HTMLElement; set(m: string): void }
/** Room for a problem is reserved, so showing one never shifts the page. */
export function problem(): Problem {
  const el = h("p", { class: "problem", role: "alert" });
  return { el, set: (m) => text(el, m) };
}

/** A button that runs once at a time and reports its own failure. */
export function button(
  label: string, kind: "primary" | "plain" | "quiet" | "danger",
  run: () => Promise<void> | void, bad?: Problem, busyLabel = "One moment",
): HTMLButtonElement {
  const b = h("button", { type: "button", class: `btn ${kind}` }, label);
  b.addEventListener("click", () => {
    if (b.getAttribute("aria-busy") === "true") return;
    bad?.set("");
    const out = run();
    if (!(out instanceof Promise)) return;
    b.setAttribute("aria-busy", "true");
    const slow = window.setTimeout(() => text(b, busyLabel), 250);
    out.catch((e: unknown) => (bad ? bad.set(messageOf(e)) : say(messageOf(e))))
      .finally(() => { window.clearTimeout(slow); b.removeAttribute("aria-busy"); text(b, label); });
  });
  return b;
}

export interface Field { el: HTMLElement; input: HTMLInputElement }
export function field(label: string, props: Record<string, unknown> = {}, hint?: string): Field {
  const id = uid("f");
  const input = h("input", { id, autocomplete: "off", spellcheck: "false", ...props,
    ...(hint ? { "aria-describedby": `${id}-h` } : {}) });
  return { input, el: h("div", { class: "field" }, h("label", { for: id }, label), input,
    hint ? h("p", { class: "hint", id: `${id}-h` }, hint) : null) };
}

/** Amount entry. Rust reads the text; the window never does the sum. */
export function amountField(label: string, hint?: string): Field {
  const f = field(label, { inputmode: "decimal", placeholder: "0", class: "amount" }, hint);
  f.input.addEventListener("input", () => {
    const clean = f.input.value.replace(/[^\d.,]/g, "");
    if (clean !== f.input.value) f.input.value = clean;
  });
  const wrap = h("div", { class: "with-unit" });
  f.input.replaceWith(wrap);
  wrap.append(f.input, h("span", { "aria-hidden": "true" }, "BHRAM"));
  return f;
}

export function onEnter(el: HTMLElement, target: () => HTMLButtonElement): void {
  el.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && e.target instanceof HTMLInputElement) { e.preventDefault(); target().click(); }
  });
}

export function toggle(label: string, detail: string, on: boolean, change: (on: boolean) => Promise<void>): {
  el: HTMLElement; set(on: boolean): void;
} {
  const id = uid("t");
  const input = h("input", { type: "checkbox", role: "switch", id, "aria-describedby": `${id}-d` });
  input.checked = on;
  const bad = problem();
  input.addEventListener("change", () => {
    const want = input.checked;
    input.disabled = true; bad.set("");
    change(want)
      .catch((e: unknown) => { input.checked = !want; bad.set(messageOf(e)); })
      .finally(() => { input.disabled = false; input.focus(); });
  });
  return {
    el: h("div", { class: "row toggle" }, h("div", null, h("label", { for: id }, label),
      h("p", { class: "hint", id: `${id}-d` }, detail), bad.el), input),
    set: (v) => { if (!input.disabled) input.checked = v; },
  };
}

/** A share of something, 0 to 1. `mark`: where a red line stands. */
export function meter(share: number, label: string, mark?: number): HTMLElement {
  const at = (x: number): string => `${(Math.max(0, Math.min(1, x)) * 100).toFixed(1)}%`;
  return h("div", { class: "meter", role: "img", "aria-label": label }, h("i", { style: `width:${at(share)}` }), mark === undefined ? null : h("b", { style: `left:${at(mark)}` }));
}

/** Label and value pairs. */
export function facts(rows: [string, () => string][]): { el: HTMLElement; update(): void } {
  const cells = rows.map(([label, value]) => ({ value, dd: h("dd"), label }));
  const el = h("dl", { class: "facts" }, ...cells.map((c) => h("div", null, h("dt", null, c.label), c.dd)));
  return { el, update: () => cells.forEach((c) => text(c.dd, c.value())) };
}

export async function copy(value: string, said: string): Promise<void> {
  await navigator.clipboard.writeText(value);
  say(said);
}

/** Modal. Escape and the close button always work. */
export function dialog(title: string, build: (close: () => void) => Node[], onClose?: () => void): void {
  const id = uid("d");
  const d = h("dialog", { "aria-labelledby": id });
  const close = (): void => d.close();
  put(d, h("div", { class: "dialog-head" }, h("h2", { id }, title),
    h("button", { type: "button", class: "icon-btn", "aria-label": "Close", onclick: close }, icon("close"))),
  ...build(close));
  d.addEventListener("close", () => { d.remove(); onClose?.(); });
  document.body.append(d);
  d.showModal();
  // A long text begins at its first line, not at its button.
  d.querySelector<HTMLElement>("input, .btn.primary")?.focus({ preventScroll: true });
}

/** `part` puts the medal of that part of the app beside its name. */
export function head(title: string, lead?: string, part?: Route): HTMLElement {
  const words = [h("h1", { tabindex: "-1" }, title), lead ? h("p", null, lead) : null];
  return part ? h("header", { class: "head struck" }, medal(part), h("div", null, ...words)) : h("header", { class: "head" }, ...words);
}

/** Only in builds made while a part is still being connected. Such a build
 * cannot be packaged for release. */
export function unconnected(): HTMLElement {
  return h("div", { class: "notice", role: "status" }, h("p", null, "This part does not reach the network from this build."));
}

/** Terms and what they mean, for the promises and limits of a part. */
export function terms(...rows: [string, ...string[]][]): HTMLElement {
  return h("dl", { class: "terms" }, ...rows.map(([t, ...p]) => h("div", null, h("dt", null, t), h("dd", null, ...p.map((x) => h("p", null, x))))));
}

/** Two views of one subject. */
export function tabs(label: string, items: [Route, string][], at: Route, go: (r: Route) => void): HTMLElement {
  return h("div", { class: "tabs", role: "group", "aria-label": label }, ...items.map(([r, t]) =>
    h("button", { type: "button", ...(r === at ? { "aria-current": "page" } : {}), onclick: () => go(r) }, t)));
}
