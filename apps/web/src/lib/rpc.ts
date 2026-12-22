// Talking to a node, and never believing its answers have the right shape.
// Field names are those of crates/bhram-rpc. Every value is checked; what is missing or
// wrong becomes null and is shown as "not reported".
import { isMicro, type Micro } from "./format.ts";

export class NodeError extends Error {
  readonly code: string;
  /** True when the node gave a clear answer; false when we heard nothing usable. */
  readonly answered: boolean;
  constructor(code: string, message: string, answered: boolean) { super(message); this.code = code; this.answered = answered; }
}

export interface Status { network: string; genesis: string | null; version: string | null; height: number | null; blockTimeMs: number | null; peers: number | null; epoch: number | null; health: string | null; message: string | null }
export interface Supply { cap: Micro | null; issued: Micro | null; burned: Micro | null; staked: Micro | null; bonded: Micro | null; insurance: Micro | null; balanced: boolean | null }
export interface Validator { id: string; owner: string | null; bond: Micro | null; voting: boolean | null; banned: boolean | null }
export type TxState = "pending" | "final" | "refused" | "unknown";
export interface TxSummary { hash: string; kind: string; amount: Micro | null; fee: Micro | null }
export interface Coin { owner: string | null; value: Micro | null; locked: boolean }
export interface TxView extends TxSummary { state: TxState; reason: string | null; height: number | null; timeMs: number | null; inputs: Coin[]; outputs: Coin[] }
export interface BlockView { height: number; hash: string; parent: string | null; timeMs: number | null; proposer: string | null; signers: number | null; txs: TxSummary[] }
export interface HistoryItem { kind: "tx" | "vote_reward" | "duty_reward"; id: string; height: number | null; timeMs: number | null; received: Micro; spent: Micro }
export interface Page<T> { items: T[]; next: string | null }

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Obj) : {});
const list = (v: unknown, max: number): unknown[] => (Array.isArray(v) ? v.slice(0, max) : []);
const text = (v: unknown, max = 200): string | null => (typeof v === "string" && v.length > 0 && v.length <= max ? v.replace(/[\u0000-\u001f\u007f\u200b-\u200f\u202a-\u202e\u2066-\u2069]/g, "") : null);
const int = (v: unknown): number | null => (typeof v === "number" && Number.isSafeInteger(v) && v >= 0 ? v : null);
const money = (v: unknown): Micro | null => (isMicro(v) ? v : null);
const hash = (v: unknown): string | null => (typeof v === "string" && /^[0-9a-f]{64}$/.test(v) ? v : null);
export const isAddress = (v: unknown): v is string => typeof v === "string" && /^bhr1[02-9ac-hj-np-z]{20,100}$/.test(v);
const addr = (v: unknown): string | null => (isAddress(v) ? v : null);
const yes = (v: unknown): boolean | null => (typeof v === "boolean" ? v : null);

const KINDS = ["transfer", "faucet", "bond", "unbond", "withdraw", "rotate_key", "evidence", "duty_answer", "stake", "unstake"];
const kind = (v: unknown): string => { const k = text(v, 40); return k !== null && KINDS.includes(k) ? k : "other"; };
const each = <T>(v: unknown, max: number, f: (o: Obj) => T | null): T[] => list(v, max).map((x) => f(obj(x))).filter((x): x is T => x !== null);
const readSummary = (o: Obj): TxSummary | null => { const h = hash(o["hash"]); return h ? { hash: h, kind: kind(o["kind"]), amount: money(o["amount_out"]), fee: money(o["fee"]) } : null; };
const readCoin = (o: Obj): Coin => ({ owner: addr(o["owner"]), value: money(o["value"]), locked: o["lock"] !== null && o["lock"] !== undefined });
export function readTx(v: unknown): TxView | null {
  const o = obj(v), h = hash(o["hash"]), state = o["state"];
  if (!h) return null;
  return { hash: h, kind: kind(o["kind"]), amount: money(o["amount_out"]), fee: money(o["fee"]),
    state: state === "pending" || state === "final" || state === "refused" ? state : "unknown", reason: text(o["reason"], 300),
    height: int(o["height"]), timeMs: int(o["time_ms"]), inputs: each(o["inputs"], 200, readCoin), outputs: each(o["outputs"], 200, readCoin) };
}

/** https anywhere, plain http only on this computer. */
export function nodeUrl(input: string): string {
  const raw = input.trim();
  if (!raw) throw new NodeError("BAD_NODE_ADDRESS", "Enter the address of a node.", false);
  let u: URL;
  try { u = new URL(/^[a-z]+:\/\//i.test(raw) ? raw : `https://${raw}`); }
  catch { throw new NodeError("BAD_NODE_ADDRESS", "That is not a web address.", false); }
  const local = u.hostname === "127.0.0.1" || u.hostname === "localhost";
  if (u.protocol !== "https:" && !(u.protocol === "http:" && local))
    throw new NodeError("BAD_NODE_ADDRESS", "Use an address that starts with https. Plain http works only for a node on this computer.", false);
  if (u.username || u.password || u.search || u.hash) throw new NodeError("BAD_NODE_ADDRESS", "Enter only the node's address, without a name, password or question mark.", false);
  return u.origin + u.pathname.replace(/\/+$/, "");
}

const MAX_ANSWER = 4_000_000;
async function bounded(res: Response): Promise<string> {
  const reader = res.body?.getReader();
  if (!reader) return res.text();
  const parts: Uint8Array<ArrayBuffer>[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > MAX_ANSWER) { void reader.cancel(); throw new NodeError("TOO_LARGE", "The node sent far too much data.", false); }
    parts.push(value);
  }
  return new Blob(parts).text();
}

export class NodeClient {
  readonly url: string;
  readonly #timeout: number;
  constructor(url: string, timeoutMs = 10_000) { this.url = nodeUrl(url); this.#timeout = timeoutMs; }

  async #ask(path: string): Promise<Obj> {
    let res: Response, raw: string;
    try {
      res = await fetch(this.url + path, {
        cache: "no-store", credentials: "omit", redirect: "error", referrerPolicy: "no-referrer",
        signal: AbortSignal.timeout(this.#timeout),
      });
      raw = await bounded(res);
    } catch (e) {
      if (e instanceof NodeError) throw e;
      throw new NodeError("NO_ANSWER", "The node does not answer.", false);
    }
    let data: Obj;
    try { data = obj(JSON.parse(raw)); } catch { throw new NodeError("UNREADABLE", "This address answers, but not like a BHRAM node.", false); }
    if (!res.ok || data["error"] !== undefined) {
      const err = obj(data["error"]), code = text(err["code"], 60);
      // Only a 4xx with a code is a decision. The rest leaves us not knowing.
      const decided = res.status >= 400 && res.status < 500 && res.status !== 408 && res.status !== 425 && res.status !== 429 && code !== null;
      throw new NodeError(code ?? `HTTP_${res.status}`, text(err["message"], 300) ?? "The node could not answer that.", decided);
    }
    return data;
  }

  async status(): Promise<Status> {
    const o = await this.#ask("/v1/status"), network = text(o["network"], 40);
    if (!network) throw new NodeError("UNREADABLE", "This address answers, but not like a BHRAM node.", false);
    return { network, genesis: hash(o["genesis"]), version: text(o["version"], 40), height: int(o["height"]), blockTimeMs: int(o["block_time_ms"]), peers: int(o["peers"]), epoch: int(o["epoch"]), health: text(o["health"], 20), message: text(o["message"], 300) };
  }
  async supply(): Promise<Supply> {
    const o = await this.#ask("/v1/supply");
    return { cap: money(o["cap"]), issued: money(o["issued"]), burned: money(o["burned"]), staked: money(o["in_stakes"]), bonded: money(o["in_bonds"]), insurance: money(o["insurance"]), balanced: yes(o["balanced"]) };
  }
  async validators(): Promise<Validator[]> {
    return each((await this.#ask("/v1/validators"))["validators"], 1000, (o) => {
      const id = hash(o["id"]) ?? text(o["id"], 100), weight = money(o["weight"]);
      return id ? { id, owner: addr(o["owner"]), bond: money(o["bond"]), voting: weight === null ? null : weight !== "0", banned: yes(o["banned"]) } : null;
    });
  }
  async block(height: number): Promise<BlockView> {
    const o = await this.#ask(`/v1/block/${height}`), h = hash(o["hash"]), n = int(o["height"]);
    if (!h || n !== height) throw new NodeError("UNREADABLE", "The node answered about a different block.", false);
    return { height: n, hash: h, parent: hash(o["parent"]), timeMs: int(o["time_ms"]), proposer: text(o["proposer"], 100), signers: Array.isArray(o["signers"]) ? o["signers"].length : null, txs: each(o["txs"], 5000, readSummary) };
  }
  async tx(id: string): Promise<TxView> {
    if (!hash(id)) throw new NodeError("BAD_HASH", "That is not a payment number.", true);
    const t = readTx(await this.#ask(`/v1/tx/${id}`));
    if (!t || t.hash !== id) throw new NodeError("UNREADABLE", "The node answered about a different payment.", false);
    return t;
  }
  async history(address: string, before: string | null, limit = 25): Promise<Page<HistoryItem>> {
    if (!isAddress(address)) throw new NodeError("BAD_ADDRESS", "That is not a BHRAM address.", true);
    const o = await this.#ask(`/v1/address/${address}/history?limit=${limit}${before ? `&before=${encodeURIComponent(before)}` : ""}`);
    return { next: text(o["next"], 60), items: each(o["items"], limit, (i) => {
      const id = hash(i["id"]), k = i["kind"];
      return id && (k === "tx" || k === "vote_reward" || k === "duty_reward") ? { kind: k, id, height: int(i["height"]), timeMs: int(i["time_ms"]), received: money(i["received"]) ?? "0", spent: money(i["spent"]) ?? "0" } : null;
    }) };
  }
}
