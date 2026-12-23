// Writing and trying programs in BHRAM Script. The compiler and the network
// run the same Rust code, so what it accepts here the network accepts too.
import { h, ownScript, put, uid } from "../lib/dom.ts";
import { amount, count, type Micro } from "../lib/format.ts";
import type { Job, ProgramAsk } from "./programs-worker.ts";
import workerUrl from "./programs-worker.ts?worker&url";

interface Part { name: string; params: { name: string; type: string }[]; cost: string; fee: Micro }
type Fault = { ok: false; error: { line?: number; col?: number; message: string; help?: string | null; text?: string } };
type Checked = Fault | { ok: true; name: string; hash: string; bytes: number; /** Hex: what the network stores. */ package?: string; publish_fee: Micro; claims: string[]; can_change: boolean; create: Part; actions: Part[] };
type Tested = Fault | { ok: true; tests: { name: string; failed: null | { line: number; why: string }; trace: string[] }[] };
type Formatted = Fault | { ok: true; source: string };

const LIMIT_MS = 20_000, KEEP = "bhram-program";
let worker: Worker | null = null, n = 0;
/** One question to the compiler. If it takes too long, it is ended. */
function ask<T>(job: ProgramAsk["job"], source = ""): Promise<T> {
  const w = worker ??= new Worker(ownScript(workerUrl), { type: "module" }), id = ++n;
  return new Promise((ok, no) => {
    const over = (e: Error): void => { clearTimeout(timer); w.removeEventListener("message", hear); no(e); };
    const timer = setTimeout(() => { w.terminate(); if (worker === w) worker = null; over(new Error("This took longer than 20 seconds and was stopped.")); }, LIMIT_MS);
    const hear = (e: MessageEvent<{ id: number; value?: T; error?: string }>): void => {
      if (e.data.id !== id) return;
      if (e.data.error !== undefined) { if (worker === w) worker = null; w.terminate(); over(new Error(e.data.error)); return; }
      clearTimeout(timer); w.removeEventListener("message", hear); ok(e.data.value as T);
    };
    w.addEventListener("message", hear);
    w.postMessage({ id, job, source } satisfies ProgramAsk);
  });
}
const names: Record<string, string> = { escrow: "Escrow", savings: "Vault: savings with a day to say no", safe: "Guarded vault: the same with a third key", subscription: "Subscription", loyalty: "Loyalty points", auction: "Auction", vault: "Shared vault", pool: "Exchange pool", lending: "Lending", clearing: "Clearing debts in a circle", flip: "Coin flip" };

/** `publish` gets a sound contract as hex, for the wallet to put on the network. */
export function playground(box: HTMLElement, publish: (hex: string) => Promise<void>): void {
  const id = uid(), area = h("textarea", { id, class: "code", rows: "24", spellcheck: "false", autocapitalize: "off", autocomplete: "off", wrap: "off" }), pick = h("select", { id: `${id}-t` });
  const out = h("div", { class: "answer", role: "status" }), say = (t: string, bad = false): void => put(out, h("p", { class: bad ? "msg note-bad" : "msg" }, t));
  let templates: { name: string; source: string }[] = [];
  const fault = (f: Fault): void => {
    // `text` already holds the message, the line and the advice.
    put(out, h("h2", null, f.error.line ? `Look at line ${f.error.line}` : "This does not work"), f.error.text ? h("pre", null, f.error.text) : h("p", { class: "note-bad" }, [f.error.message, f.error.help].filter(Boolean).join(". ")));
    if (!f.error.line) return;
    // Puts the cursor where the fault is.
    const lines = area.value.split("\n"), at = lines.slice(0, f.error.line - 1).reduce((t, l) => t + l.length + 1, 0) + (f.error.col ?? 1) - 1;
    area.setSelectionRange(at, at + 1);
  };
  const part = (a: Part): HTMLElement => h("div", null, h("dt", null, `${a.name}(${a.params.map((p) => `${p.name}: ${p.type}`).join(", ")})`), h("dd", null, `Fee from ${amount(a.fee)}`));
  const SHOW: { [J in Job]: (r: never) => void } = {
    check: (r: Checked) => r.ok ? put(out, h("h2", null, `${r.name} is sound`),
      h("dl", { class: "pairs" }, part(r.create), ...r.actions.map(part), h("div", null, h("dt", null, "Publishing"), h("dd", null, `${amount(r.publish_fee)} for ${count(r.bytes)} bytes`)), h("div", null, h("dt", null, "Its number"), h("dd", null, h("code", null, r.hash)))),
      h("h3", null, "The network refuses any call that breaks one of these"), r.claims.length ? h("ul", { class: "claims" }, ...r.claims.map((c) => h("li", null, h("code", null, c)))) : h("p", null, "It promises nothing. Add ensures and invariant lines."),
      h("p", { class: "hint" }, r.can_change ? "Its code can change, after a public waiting time." : "Its code can never change."),
      r.package ? h("div", { class: "acts after" }, h("button", { type: "button", class: "btn line", onclick: (e: Event) => { const b = e.currentTarget as HTMLButtonElement, hex = r.package!; b.disabled = true; publish(hex).catch((x: unknown) => say(x instanceof Error ? x.message : String(x), true)).finally(() => { b.disabled = false; }); } }, "Publish or start it")) : null) : fault(r),
    test: (r: Tested) => r.ok ? put(out, r.tests.length ? h("h2", null, r.tests.every((t) => !t.failed) ? `All ${r.tests.length} tests pass` : `${r.tests.filter((t) => t.failed).length} of ${r.tests.length} tests fail`) : h("p", null, "This contract has no tests. Add a test block."),
      ...r.tests.map((t) => h("details", { open: t.failed !== null }, h("summary", null, h("span", { class: t.failed ? "note-bad" : null }, t.failed ? "Fails: " : "Passes: "), t.name), t.failed ? h("p", { class: "note-bad" }, `Line ${t.failed.line}: ${t.failed.why}`) : null, h("pre", null, t.trace.join("\n"))))) : fault(r),
    format: (r: Formatted) => { if (r.ok) { area.value = r.source; keep(); say("Formatted."); } else fault(r); },
  };
  const keep = (): void => { try { localStorage.setItem(KEEP, area.value); } catch { /* a private window: the text lives as long as the page */ } };
  const buttons = (Object.entries({ check: "Check", test: "Run tests", format: "Format" }) as [Job, string][]).map(([job, label], i) => h("button", { type: "button", class: i === 0 ? "btn" : "btn line", onclick: async () => {
    for (const b of buttons) b.disabled = true;
    say("Working…");
    try { SHOW[job](await ask<never>(job, area.value)); } catch (e) { say(e instanceof Error ? e.message : String(e), true); }
    for (const b of buttons) b.disabled = false;
  } }, label));
  area.addEventListener("input", keep);
  // Tab leaves the field for keyboard users, as everywhere; two spaces come with the space bar.
  pick.addEventListener("change", () => { const t = templates[pick.selectedIndex - 1]; if (t) { area.value = t.source; keep(); void buttons[0]!.click(); } });
  put(box, h("div", { class: "field" }, h("label", { for: `${id}-t` }, "Start from"), pick), h("div", { class: "field" }, h("label", { for: id }, "Contract"), area), h("div", { class: "acts" }, ...buttons), out);
  say("Loading the compiler…");
  void ask<{ name: string; source: string }[]>("templates").then((all) => {
    templates = all;
    put(pick, h("option", null, "My own"), ...all.map((t) => h("option", null, names[t.name] ?? t.name)));
    let mine: string | null = null; try { mine = localStorage.getItem(KEEP); } catch { /* see above */ }
    if (mine) { area.value = mine; say(""); } else { pick.selectedIndex = 1; area.value = all[0]?.source ?? ""; buttons[0]!.click(); }
  }).catch((e: unknown) => say(e instanceof Error ? e.message : String(e), true));
}
