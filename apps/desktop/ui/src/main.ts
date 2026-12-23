import { type Settings, type View, call, onView } from "./api.ts";
import { h, icon, put, show, text } from "./dom.ts";
import { emblem, metals } from "./emblem.ts";
import { nodeLine } from "./format.ts";
import { type Ctx, type Route, type Screen, button } from "./ui.ts";
import { earn, validator } from "./screens/earn.ts";
import { history } from "./screens/history.ts";
import { budgets } from "./screens/budgets.ts";
import { home } from "./screens/home.ts";
import { island } from "./screens/island.ts";
import { join } from "./screens/join.ts";
import { node } from "./screens/node.ts";
import { offline } from "./screens/offline.ts";
import { hidden } from "./screens/private.ts";
import { programs } from "./screens/programs.ts";
import { receive } from "./screens/receive.ts";
import { alarm, recovery } from "./screens/recovery.ts";
import { heirSign } from "./screens/pocket.ts";
import { rulesSign } from "./screens/rules.ts";
import { leaving, safe } from "./screens/safe.ts";
import { send } from "./screens/send.ts";
import { settings as settingsScreen } from "./screens/settings.ts";
import { unlock, welcome } from "./screens/start.ts";
import { zones } from "./screens/zones.ts";
import { bondSign, lockSign } from "./warnings.ts";

const NAV: [Route, string][] = [
  ["home", "Core"], ["send", "Send"], ["receive", "Receive"], ["history", "Ledger"],
  ["private", "Shielded"], ["offline", "Offline"], ["zones", "Zones"],
  ["budgets", "Limits"], ["safe", "Vault"], ["programs", "Contracts"],
  ["earn", "Staking"], ["node", "Nodes"], ["settings", "Settings"],
];
/** The first of each group. */
const GROUPS = new Set<Route>(["private", "budgets", "earn"]);
/** Pages that belong to another entry of the list. */
const UNDER: Partial<Record<Route, Route>> = { validator: "earn", island: "offline", recovery: "settings" };
const SCREENS: Record<Route, (c: Ctx) => Screen> = {
  home, send, receive, history, private: hidden, offline, island, zones, budgets, safe, programs,
  earn, validator, node, recovery, settings: settingsScreen,
};

/** The first of these that has something to say is seen on every screen. A
 * takeover comes first: it means the words themselves are known. */
const ALARMS: [(v: View) => string, string, Route][] = [
  [alarm, "Open recovery", "recovery"], [lockSign, "Open offline", "offline"],
  [leaving, "Open vault", "safe"], [heirSign, "Open vault", "safe"], [rulesSign, "See the rules", "node"], [bondSign, "Open validator", "validator"],
];

const app = document.getElementById("app") as HTMLElement;
let view: View;
let settings: Settings;
let route: Route = "home";
let screen: Screen | null = null;
let shell: { main: HTMLElement; line: HTMLElement; nav: Map<Route, HTMLButtonElement>; foot: HTMLElement; alarm: HTMLElement; alarmText: HTMLElement } | null = null;

const ctx: Ctx = {
  view: () => view,
  settings: () => settings,
  setSettings(s) { settings = s; },
  go,
  async reload(typed) { view = await call("view", {}); route = "home"; render(typed); },
};

function swap(next: Screen, into: HTMLElement): void {
  screen?.leave?.();
  screen = next;
  put(into, next.el);
  next.update?.(view);
}

function go(to: Route): void {
  if (!shell) return;
  route = to;
  document.querySelectorAll("dialog").forEach((d) => d.close());
  swap(SCREENS[to](ctx), shell.main);
  shell.main.scrollTop = 0;
  const current = UNDER[to] ?? to;
  shell.nav.forEach((b, r) => (r === current ? b.setAttribute("aria-current", "page") : b.removeAttribute("aria-current")));
  // Screens that start with a form put the cursor there themselves.
  if (to !== "send") shell.main.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
}

/** Joining comes between the wallet and everything that needs a network. */
const joining = (v: View): boolean => v.wallet.state === "open" && v.node.phase === "nonet";

function render(typed?: string): void {
  if (view.wallet.state !== "open") {
    shell = null;
    swap(view.wallet.state === "none" ? welcome(ctx) : unlock(ctx), app);
    return;
  }
  if (joining(view)) {
    shell = null;
    swap(join(ctx, typed), app);
    return;
  }
  const nav = new Map<Route, HTMLButtonElement>();
  const items = NAV.map(([r, label]) => {
    const b = h("button", { type: "button", "aria-label": label, title: label, onclick: () => go(r) }, emblem(r), h("span", null, label));
    nav.set(r, b);
    return h("li", { class: GROUPS.has(r) ? "gap" : "" }, b);
  });
  const line = h("span");
  const foot = h("button", { type: "button", class: "side-status", onclick: () => go("node") },
    h("span", { class: "dot", "aria-hidden": "true" }), line);
  const lockButton = h("button", { type: "button", class: "side-lock", "aria-label": "Lock", title: "Lock", onclick: () => void lock() },
    icon("lock"), h("span", null, "Lock"));
  const main = h("main", { tabindex: "-1" });
  const alarmText = h("p"), alarmBox = h("div", { class: "alarm", role: "alert" }, alarmText,
    ...ALARMS.map(([, label, to]) => button(label, "plain", () => go(to))));
  put(app, h("div", { class: "shell" },
    h("nav", { "aria-label": "Main" },
      h("div", { class: "brand" }, h("img", { src: "mark.svg", alt: "" }), h("span", null, "BHRAM")),
      h("ul", null, ...items),
      h("div", { class: "side-foot" }, foot, lockButton)),
    alarmBox, main));
  shell = { main, line, nav, foot, alarm: alarmBox, alarmText };
  go(route);
  status();
}

function status(): void {
  if (!shell) return;
  text(shell.line, nodeLine(view.node));
  const said = ALARMS.map(([what]) => what(view)), at = said.findIndex((t) => t !== "");
  text(shell.alarmText, said[at] ?? "");
  show(shell.alarm, at >= 0);
  shell.alarm.querySelectorAll("button").forEach((b, i) => show(b, i === at));
  shell.foot.dataset["phase"] = view.node.phase;
}

async function lock(): Promise<void> {
  // Gone from the screen first; the app may still be waiting for a node.
  document.querySelectorAll("dialog").forEach((d) => d.close());
  view = { ...view, wallet: { ...view.wallet, state: "locked", address: null }, balance: null, payments: [] };
  render();
  await call("wallet_lock", {});
  await ctx.reload();
}

document.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || !shell || document.querySelector("dialog[open]")) return;
  const n = Number(e.key);
  if (n >= 1 && n <= 9) { e.preventDefault(); go((NAV[n - 1] as [Route, string])[0]); }
  else if (e.key.toLowerCase() === "l") { e.preventDefault(); void lock(); }
});

let told = 0;
for (const e of ["pointerdown", "keydown", "wheel"])
  document.addEventListener(e, () => {
    if (!shell || Date.now() - told < 20_000) return;
    told = Date.now();
    void call("touch", {}).catch(() => undefined);
  }, { passive: true, capture: true });

async function start(): Promise<void> {
  document.body.append(metals());
  [view, settings] = await Promise.all([call("view", {}), call("settings", {})]);
  onView((v) => {
    const changed = v.wallet.state !== view.wallet.state && v.wallet.state !== "open";
    view = v;
    if (changed) { document.querySelectorAll("dialog").forEach((d) => d.close()); render(); return; }
    screen?.update?.(v);
    status();
  });
  render();
}

start().catch((e: unknown) => {
  const box = h("div", { class: "start" }, h("main", { class: "start-body" },
    h("h1", null, "BHRAM could not start."), h("p", { class: "problem", role: "alert" }, e instanceof Error ? e.message : String(e))));
  put(app, box);
  show(box, true);
});
