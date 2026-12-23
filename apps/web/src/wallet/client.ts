import { ownScript } from "../lib/dom.ts";
import { WalletError, type Engine } from "./engine.ts";
import type { Told } from "./host.ts";
import type { Answer } from "./worker.ts";
import workerUrl from "./worker.ts?worker&url";

type Own = { ready(): boolean; set_node(url: string | null): void; try_node(text: string): { url: string; status: Told; pays: boolean }; look(path: string): Told; erase(): Promise<void>; features(): { faucet: boolean } };
type All = Required<Engine> & Own;
type Back<K extends keyof All> = Awaited<ReturnType<All[K]>>;

const worker = new Worker(ownScript(workerUrl), { type: "module" });
const waiting = new Map<number, { ok(v: unknown): void; no(e: Error): void }>();
let n = 0;
worker.addEventListener("message", (e: MessageEvent<Answer>) => {
  const w = waiting.get(e.data.id);
  waiting.delete(e.data.id);
  if (!w) return;
  if ("error" in e.data) w.no(new WalletError(e.data.error.code, e.data.error.message)); else w.ok(e.data.value);
});
worker.addEventListener("error", () => { for (const w of waiting.values()) w.no(new WalletError("INTERNAL", "The wallet program could not start on this page. Reload it.")); waiting.clear(); });

export function call<K extends keyof All>(cmd: K, ...args: Parameters<All[K]>): Promise<Back<K>> {
  return new Promise((ok, no) => { const id = ++n; waiting.set(id, { ok: ok as (v: unknown) => void, no }); worker.postMessage({ id, cmd, args }); });
}
