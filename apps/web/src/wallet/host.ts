// The browser side of the wallet: small encrypted records in IndexedDB and the
// connection to the chosen node.
import type { Expect, Host, Slot } from "./engine.ts";
import { nodeUrl } from "../lib/rpc.ts";

const DB = "bhram-wallet", STORE = "files";
function db(): Promise<IDBDatabase> {
  return new Promise((ok, no) => {
    const r = indexedDB.open(DB, 1);
    r.onupgradeneeded = () => r.result.createObjectStore(STORE);
    r.onsuccess = () => ok(r.result);
    r.onerror = () => no(new Error("This browser does not let the page save anything. Private windows often do this."));
  });
}
const same = (a: Uint8Array, b: Uint8Array): boolean => a.length === b.length && a.every((x, i) => x === b[i]);

const MAX_ANSWER = 16_000_000;
type Reply = { status: number; body: Uint8Array };
export type Told = { status: number; text: string } | null;
/** What the page may ask the node for by itself: public facts, nothing sent. */
const LOOK = /^\/v1\/(status|supply|epoch|peers|validators|events\?after=\d{1,16}&wait=\d{1,2}|block\/\d{1,12}|tx\/[0-9a-f]{64})$/;

// The one way out of this worker. Taken here before `closeOthers`.
const net = self.fetch.bind(self);
/** After the wallet program is loaded nothing in this worker needs the network
 * except `BrowserHost`, so every other way to it is removed. It limits what a
 * faulty part could do; it does not help against a changed page. */
export function closeOthers(): void {
  const no = (): never => { throw new Error("The wallet talks only to the node you chose."); };
  for (const [name, value] of [["fetch", no], ["XMLHttpRequest", undefined], ["WebSocket", undefined], ["EventSource", undefined], ["WebTransport", undefined], ["importScripts", undefined], ["Worker", undefined]] as const)
    if (name in self) Object.defineProperty(self, name, { value, writable: false, configurable: false });
}

export class BrowserHost implements Host {
  node: string | null = null;
  setNode(url: string | null): void { this.node = url === null ? null : nodeUrl(url); }
  now(): number { return Date.now(); }

  async load(slot: Slot): Promise<Uint8Array | null> {
    const d = await db();
    try {
      return await new Promise((ok, no) => {
        const r = d.transaction(STORE).objectStore(STORE).get(slot);
        r.onsuccess = () => ok(r.result instanceof Uint8Array ? r.result : null);
        r.onerror = () => no(new Error("The saved wallet could not be read."));
      });
    } finally { d.close(); }
  }
  /** One transaction reads, compares and writes, so two tabs cannot both win. */
  async swap(slot: Slot, expect: Expect, bytes: Uint8Array, digest: (b: Uint8Array) => Uint8Array): Promise<"done" | "conflict"> {
    const d = await db();
    try {
      return await new Promise((ok, no) => {
        const t = d.transaction(STORE, "readwrite", { durability: "strict" }), s = t.objectStore(STORE), r = s.get(slot);
        let out: "done" | "conflict" = "conflict";
        r.onsuccess = () => {
          const now = r.result instanceof Uint8Array ? r.result : null;
          const fits = expect.kind === "anything" || (expect.kind === "nothing" ? now === null : now !== null && same(digest(now), expect.digest));
          if (fits) { s.put(bytes, slot); out = "done"; }
        };
        t.oncomplete = () => ok(out);
        t.onabort = t.onerror = () => no(new Error(t.error?.name === "QuotaExceededError" ? "This browser has no space left to save the wallet." : "The browser could not save the wallet."));
      });
    } finally { d.close(); }
  }
  async erase(): Promise<void> {
    await new Promise<void>((ok, no) => { const r = indexedDB.deleteDatabase(DB); r.onsuccess = () => ok(); r.onerror = r.onblocked = () => no(new Error("Close other tabs with this wallet first.")); });
  }

  #ask(path: string, body?: string): Promise<Reply | null> { return this.node === null ? Promise.resolve(null) : ask(this.node, path, body); }
  get(path: string): Promise<Reply | null> { return this.#ask(path); }
  post(path: string, json: string): Promise<Reply | null> { return this.#ask(path, json); }

  async look(path: string): Promise<Told> { return LOOK.test(path) ? told(await this.#ask(path)) : null; }
  /** Before a node is used. A public node lets every site read, but takes
   * payments only from sites its owner named, so both are tried. */
  async tryNode(text: string): Promise<{ url: string; status: Told; pays: boolean }> {
    const url = nodeUrl(text), status = told(await ask(url, "/v1/status"));
    return { url, status, pays: status !== null && (await ask(url, "/v1/fee", "{}")) !== null };
  }
}
const told = (r: Reply | null): Told => (r ? { status: r.status, text: new TextDecoder().decode(r.body) } : null);
async function ask(node: string, path: string, body?: string): Promise<Reply | null> {
  try {
    const res = await net(node + path, { method: body === undefined ? "GET" : "POST", cache: "no-store", credentials: "omit", redirect: "error", referrerPolicy: "no-referrer", signal: AbortSignal.timeout(20_000),
      ...(body === undefined ? {} : { body, headers: { "content-type": "application/json" } }) });
    const bytes = new Uint8Array(await res.arrayBuffer());
    return bytes.length > MAX_ANSWER ? null : { status: res.status, body: bytes };
  } catch { return null; }
}
