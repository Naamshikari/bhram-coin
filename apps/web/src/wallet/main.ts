// The web wallet: start, keep up with the node, lock. Thin: every decision
// comes from the Rust wallet in the worker.
import { watchUpdates } from "../site/site.ts";
import { saveNode, startNode } from "../lib/chosen-node.ts";
import { h, type Child } from "../lib/dom.ts";
import { count, short, when } from "../lib/format.ts";
import { call } from "./client.ts";
import { programs } from "./contracts.ts";
import { enter, locked, whenOpen } from "./entry.ts";
import { WalletError, type Info } from "./engine.ts";
import { live } from "./live.ts";
import { nodes } from "./nodes.ts";
import { review } from "./pay.ts";
import { SCREENS, whenLocked } from "./screens.ts";
import { app, now, words, type Route } from "./state.ts";
import { alarms, lede, narrow, press, refreshed, says, screen } from "./ui.ts";
import { leaving, safe } from "./vault.ts";

const ALL: Partial<Record<Route, () => void>> = { ...SCREENS, safe, programs, node: nodes };
app.go = (r) => { now.route = r; ALL[r]?.(); };
app.refresh = refresh;
whenLocked(locked);
whenOpen(() => { now.synced = false; app.go("home"); void navigator.storage?.persist?.().catch(() => false); live.use(now.node); void refresh(); touch(); });

/** What a person has to act on in time, on every screen. A takeover comes first: it means the words themselves are known. */
alarms.draw = (): Child[] => {
  const t = now.info?.taken_over, out = says(), lock = now.status?.lock, coins = leaving(), all: Child[] = [];
  if (t?.state === "in_force") all.push(h("p", { class: "warn stopper", role: "alert" }, h("strong", null, "This wallet has a new owner. "), `Its rights passed to ${short(t.new_owner ?? "")}. The keys here open nothing any more.`));
  if (t?.state === "waiting") all.push(h("div", { class: "warn stopper", role: "alert" }, h("p", null, h("strong", null, "Someone is taking this wallet over. "), `On ${when(t.at_ms)} everything in it passes to ${short(t.new_owner ?? "")}. If this is not you, stop it now, then move your coins to a new wallet: whoever did this has your 24 words.`),
    press("Stop it", "btn", () => review({ do: "cancel_recovery" }), out), out.el));
  if (lock) all.push(h("div", { class: "warn stopper", role: "alert" }, h("p", null, h("strong", null, lock.at === null ? "The network's emergency lock may come. " : lock.at > Date.now() ? `The network's emergency lock begins on ${new Date(lock.at).toLocaleString()}. ` : "The network's emergency lock is in force. "),
    lock.at !== null && lock.at <= Date.now() ? "Only backup keys count now." : "Received offline and island payments that are not claimed by then are lost. This page cannot claim them: open the phone or desktop app that received them, online, now.")));
  if (coins && now.route !== "safe") all.push(h("div", { class: "warn stopper", role: "alert" }, h("p", null, coins), press("Open vault", "btn", () => app.go("safe"))));
  return all;
};
/** Whether something new has to interrupt what the person is looking at. */
const alarmKey = (i: Info | null): string => [i?.taken_over && i.taken_over.state !== "none" ? i.taken_over.state : "", ...now.vaults.filter((v) => v.alarm).map((v) => `${v.vault}${v.leaving?.ready_ms ?? ""}`)].join();

// ---- keeping up ----

let busy = false;
async function refresh(): Promise<void> {
  if (busy || !now.info) return;
  busy = true;
  try {
    if (now.node !== null) {
      try {
        const r = await call("sync"); now.synced = true;
        now.nodeSays = [`Up to block ${count(r.height)}, through ${now.node.replace(/^https?:\/\//, "")}`, r.private_error ? `Shielded coins could not be refreshed: ${r.private_error}` : "", r.recovery_error ? `Nobody could say whether a recovery is running: ${r.recovery_error}` : "", r.program_error ? `Contracts and vaults could not be refreshed: ${r.program_error}` : ""].filter(Boolean).join(". ");
      } catch (e) { if (e instanceof WalletError && e.code === "LOCKED") return; now.nodeSays = `${words(e)} ${now.synced ? "What you see may be old." : ""}`.trim(); }
      await call("resend", false);
      now.status = await live.client?.status().catch(() => null) ?? now.status;
    }
    const before = alarmKey(now.info);
    const [info, balance, payments, facts, positions, locks, taking, vaults, contracts, assets] = await Promise.all([call("info"), call("balance"), call("payments"), call("history", 0, 500), call("positions"), call("locks"), call("recoveries"), call("vaults"), call("contracts"), call("assets")]);
    if (!now.info) return; // locked meanwhile
    Object.assign(now, { info, balance, payments, facts, positions, locks, taking, vaults, contracts, assets });
    const after = alarmKey(info);
    if (after !== before && after.replace(/,/g, "")) app.go("home"); else refreshed();
  } catch (e) { if (!(e instanceof WalletError && e.code === "LOCKED")) { now.nodeSays = `The wallet could not be read: ${words(e)}`; refreshed(); } }
  finally { busy = false; }
}
setInterval(() => { if (!document.hidden) void refresh(); }, 4000);

let last = Date.now();
const touch = (): void => { last = Date.now(); };
for (const e of ["pointerdown", "keydown"]) addEventListener(e, touch, { passive: true });
const lockIfIdle = (): void => { if (now.info && Date.now() - last > 600_000) void call("lock").then(locked); };
setInterval(lockIfIdle, 15_000);
document.addEventListener("visibilitychange", () => { if (!document.hidden) { lockIfIdle(); void refresh(); } });

function bar(text: string, button: string, act: () => void): void {
  document.querySelector(".update")?.remove();
  document.body.append(h("div", { class: "update", role: "status" }, h("span", null, text), h("button", { type: "button", class: "quiet", onclick: act }, button)));
}
/** The stored copy never pretends to be current: ask the host, and say so. */
async function sayIfOld(): Promise<void> {
  const sw = navigator.serviceWorker?.controller;
  if (!sw) return;
  const mine = await new Promise<string>((ok) => { const c = new MessageChannel(); c.port1.onmessage = (e: MessageEvent<string>) => ok(e.data); sw.postMessage("which-version", [c.port2]); });
  try {
    const host = (await (await fetch("/version.json", { cache: "no-store" })).json()) as { build?: unknown };
    if (typeof host.build === "string" && host.build !== mine && !document.querySelector(".update")) bar("This wallet page is older than the one on the site.", "Reload", () => location.reload());
  } catch { bar("You are offline. This is the stored copy of the wallet page.", "Hide", () => document.querySelector(".update")?.remove()); }
}

void (async () => {
  if (!("indexedDB" in window) || !("Worker" in window)) { narrow(h("h1", null, "Web wallet"), lede("This browser is too old for the wallet. Update it, or use the desktop app.")); return; }
  screen(h("p", { class: "wait", role: "status" }, "Starting the wallet…"));
  try {
    if (!await call("ready")) { narrow(h("h1", null, "Web wallet"), lede("This copy of the site was built without the wallet program. Use the desktop app."), h("a", { class: "btn", href: "/run/" }, "Get the app")); return; }
    try { now.node = startNode(); if (now.node) await call("set_node", now.node); } catch { now.node = null; saveNode(null); }
    ({ faucet: now.faucet } = await call("features"));
    // The worker answers one after the other; whether the node takes payments can wait.
    const p = await call("presence");
    if (p === "none") enter(); else locked();
    if (now.node) void call("try_node", now.node).then((t) => { if (t.status) now.pays = t.pays; }, () => undefined);
  } catch (e) { narrow(h("h1", null, "The wallet could not start"), lede(words(e))); }
  void watchUpdates((apply) => bar("A new version of the wallet is ready.", "Update now", () => { if (now.payments.some((p) => p.sends === 0 && p.state === "pending")) return; apply(); }));
  void sayIfOld();
})();
