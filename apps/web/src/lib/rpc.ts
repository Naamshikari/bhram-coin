// Talking to a node, and never believing its answers have the right shape.
// Field names follow docs/V2.md. Every value is checked; what is missing or
// wrong becomes null and is shown as "not reported".
import { isMicro, type Micro } from "./format.ts";

export class NodeError extends Error {
  readonly code: string;
  /** True when the node gave a clear answer; false when we heard nothing usable. */
  readonly answered: boolean;
  constructor(code: string, message: string, answered: boolean) { super(message); this.code = code; this.answered = answered; }
}

export interface Status { network: string; version: string | null; height: number | null; headHash: string | null; headTimeMs: number | null; peers: number | null; validators: number | null; approvalsNeeded: number | null; syncing: boolean | null; epoch: number | null }
export interface Supply { cap: Micro | null; minted: Micro | null; burned: Micro | null; circulating: Micro | null; staked: Micro | null; bonded: Micro | null; insurance: Micro | null }
export interface Validator { address: string; bond: Micro | null; active: boolean | null }
export interface TxSummary { hash: string; kind: string; amount: Micro | null; fee: Micro | null; state: "pending" | "final" | "refused" | "unknown"; height: number | null; timeMs: number | null; from: string | null; to: string | null; reason: string | null }
export interface BlockView { height: number; hash: string; prevHash: string | null; timeMs: number | null; proposer: string | null; votes: number | null; txs: TxSummary[] }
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
export function readTx(v: unknown): TxSummary | null {
  const o = obj(v), h = hash(o["hash"]);
  if (!h) return null;
  const kind = text(o["kind"], 40), state = o["state"];
  return { hash: h, kind: kind && KINDS.includes(kind) ? kind : "other", amount: money(o["amount"]), fee: money(o["fee"]),
    state: state === "pending" || state === "final" || state === "refused" ? state : "unknown",
    height: int(o["height"]), timeMs: int(o["time_ms"]), from: addr(o["from"]), to: addr(o["to"]), reason: text(o["reason"], 300) };
}
const txs = (v: unknown, max = 500): TxSummary[] => list(v, max).map(readTx).filter((t): t is TxSummary => t !== null);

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

  async #ask(path: string, body?: string): Promise<Obj> {
    let res: Response, raw: string;
    try {
      res = await fetch(this.url + path, {
        method: body === undefined ? "GET" : "POST", cache: "no-store", credentials: "omit", redirect: "error", referrerPolicy: "no-referrer",
        signal: AbortSignal.timeout(this.#timeout),
        ...(body === undefined ? {} : { body, headers: { "content-type": "application/json" } }),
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
    return { network, version: text(o["version"], 40), height: int(o["height"]), headHash: hash(o["head_hash"]), headTimeMs: int(o["head_time_ms"]), peers: int(o["peers"]),
      validators: int(o["validators"]), approvalsNeeded: int(o["quorum"]), syncing: yes(o["syncing"]), epoch: int(o["epoch"]) };
  }
  async supply(): Promise<Supply> {
    const o = await this.#ask("/v1/supply");
    return { cap: money(o["cap"]), minted: money(o["minted"]), burned: money(o["burned"]), circulating: money(o["circulating"]), staked: money(o["staked"]), bonded: money(o["bonded"]), insurance: money(o["insurance"]) };
  }
  async validators(): Promise<Validator[]> {
    const o = await this.#ask("/v1/validators");
    return list(o["validators"], 100).map(obj).flatMap((v) => { const a = addr(v["address"]); return a ? [{ address: a, bond: money(v["bond"]), active: yes(v["active"]) }] : []; });
  }
  async block(height: number): Promise<BlockView> {
    const o = await this.#ask(`/v1/block/${height}`), h = hash(o["hash"]), n = int(o["height"]);
    if (!h || n === null) throw new NodeError("UNREADABLE", "The node's answer about this block makes no sense.", false);
    return { height: n, hash: h, prevHash: hash(o["prev_hash"]), timeMs: int(o["time_ms"]), proposer: addr(o["proposer"]), votes: int(o["votes"]), txs: txs(o["txs"], 5000) };
  }
  async tx(id: string): Promise<TxSummary> {
    if (!hash(id)) throw new NodeError("BAD_HASH", "That is not a payment number.", true);
    const t = readTx(await this.#ask(`/v1/tx/${id}`));
    if (!t || t.hash !== id) throw new NodeError("UNREADABLE", "The node answered about a different payment.", false);
    return t;
  }
  async history(address: string, before: string | null, limit = 25): Promise<Page<TxSummary>> {
    if (!isAddress(address)) throw new NodeError("BAD_ADDRESS", "That is not a BHRAM address.", true);
    const o = await this.#ask(`/v1/address/${address}/history?limit=${limit}${before ? `&before=${encodeURIComponent(before)}` : ""}`);
    return { items: txs(o["items"], limit), next: text(o["next"], 100) };
  }
  /** Same bytes, same answer: safe to repeat. */
  async submit(rawHex: string): Promise<TxSummary> {
    const t = readTx(await this.#ask("/v1/tx", JSON.stringify({ raw: rawHex })));
    if (!t) throw new NodeError("UNREADABLE", "The node's answer makes no sense.", false);
    return t;
  }
}
