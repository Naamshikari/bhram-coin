// What really happened to a payment or to the network, one entry at a time.
// The window draws only these. If the app sends none, nothing is drawn for
// them: no entry is ever made up here.
import type { SlipStep } from "./coming.ts";

export type Step = { ms: number } & (
  | SlipStep
  | { what: "proving" | "proved" }
  | { what: "signed" }
  /** quiet: first through one computer only. */
  | { what: "handed"; peers: number; quiet: boolean }
  /** It came back from someone else, so it is known everywhere. */
  | { what: "open" }
  | { what: "included"; height: number; round: number; proposer: string; validators?: Voter[]; needed?: number }
  /** stage 1: accepts the block. 2: signs it for good. Missing: there is only one, as for a slip. */
  | { what: "vote"; who: string; weight: number; mine: boolean; stage?: 1 | 2 }
  | { what: "passed"; weight: number; needed: number; total: number }
  | { what: "again"; round: number }
  | { what: "final"; height?: number; tookMs: number; signers?: Voter[] }
  | { what: "refused"; reason: string });
export interface Voter { who: string; weight: number }

export type Pulse = { ms: number } & (
  | { what: "joined" | "left"; peer: string }
  | { what: "block"; height: number; txs: number; signers: string[]; total: number; /** Missing: this computer did not see it begin. */ tookMs: number | null });

/** A build that cannot tell simply never answers. */
function follow<T>(command: string, args: object, event: string, pick: (payload: unknown) => T | null, fn: (x: T) => void): () => void {
  const t = window.__TAURI__;
  let on = true, early: T[] | null = [], off: (() => void) | null = null;
  if (!t) return () => undefined;
  void t.event.listen(event, (e) => {
    const x = pick(e.payload);
    if (!on || x === null) return;
    if (early) early.push(x); else fn(x);
  }).then((stop) => { if (on) off = stop; else stop(); }).catch(() => undefined);
  void t.core.invoke(command, args).then((r) => r as T[], () => [] as T[]).then((first) => {
    const known = new Set(first.map((x) => JSON.stringify(x)));
    const rest = (early ?? []).filter((x) => !known.has(JSON.stringify(x)));
    early = null;
    if (on) [...first, ...rest].forEach(fn);
  });
  return () => { on = false; off?.(); };
}

export const steps = (payment: string, fn: (s: Step) => void): (() => void) =>
  follow<Step>("live_steps", { payment }, "step", (p) => { const x = p as { payment: string; step: Step }; return x.payment === payment ? x.step : null; }, fn);
export const pulses = (fn: (p: Pulse) => void): (() => void) => follow<Pulse>("live_pulse", {}, "pulse", (p) => p as Pulse, fn);

export const calm = (): boolean => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Runs `fn` at most every `ms` while the window can be seen. */
export function ticker(ms: number, fn: () => void): () => void {
  const t = window.setInterval(() => { if (!document.hidden) fn(); }, ms);
  return () => window.clearInterval(t);
}
