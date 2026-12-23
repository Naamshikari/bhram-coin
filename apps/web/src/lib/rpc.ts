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

/** The emergency lock: `at` once it is decided, else how many asked for it. */
export interface LockNotice { at: number | null; votes: number; opened: number }
export interface Status { network: string; genesis: string | null; version: string | null; height: number | null; blockTimeMs: number | null; peers: number | null; epoch: number | null; health: string | null; message: string | null;
  waiting: number | null; firstBlock: number | null; poolStopped: boolean; lock: LockNotice | null }
/** Where every coin is. The parts add up to issued minus burned; the node says whether they do. */
export const PLACES = ["in_notes", "in_stakes", "in_bonds", "in_private_pool", "in_offline", "in_programs", "in_islands", "in_zones", "insurance", "fees"] as const;
export type Place = (typeof PLACES)[number];
export interface Supply { cap: Micro | null; issued: Micro | null; burned: Micro | null; places: Record<Place, Micro | null>; balanced: boolean | null }
export interface Epoch { epoch: number | null; endsMs: number | null; lengthMs: number | null; stakes: number | null }
export interface Validator { id: string; owner: string | null; bond: Micro | null; /** 0: bonded, not in the set that votes. */ weight: Micro | null; banned: boolean | null }
export interface Voting { total: Micro | null; needed: Micro | null; list: Validator[] }
export type TxState = "pending" | "final" | "refused" | "unknown";
export interface TxSummary { hash: string; kind: string; amount: Micro | null; fee: Micro | null }
export interface Coin { owner: string | null; value: Micro | null; locked: boolean }
export interface TxView extends TxSummary { state: TxState; reason: string | null; height: number | null; timeMs: number | null; inputs: Coin[]; outputs: Coin[] }
export interface BlockView { height: number; hash: string; parent: string | null; timeMs: number | null; proposer: string | null; round: number | null; signers: string[] | null; txs: TxSummary[] }
export interface HistoryItem { kind: "tx" | "vote_reward" | "duty_reward" | "module_payout"; id: string; height: number | null; timeMs: number | null; received: Micro; spent: Micro }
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

const KINDS = ["transfer", "faucet", "bond", "unbond", "withdraw", "rotate_key", "evidence", "duty_answer", "stake", "unstake", "recover", "cancel_recovery", "register_chain", "canary_claim", "emergency_vote", "backup_transfer", "chain_catch_up"];
/** A module names itself by number: the pool, offline cash, zones, contracts. */
const kind = (v: unknown): string => { const k = text(v, 40); return k !== null && (KINDS.includes(k) || /^module_\d{1,5}$/.test(k)) ? k : "other"; };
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

function readLock(v: unknown): LockNotice | null {
  if (v === null || v === undefined) return null;
  const o = obj(v);
  return { at: int(o["locks_at_ms"]), votes: each(o["asks"], 1000, (a) => int(a["votes"])).reduce((a, b) => a + b, 0), opened: list(o["opened"], 100).length };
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

/** How a question reaches the node. The wallet page has no network of its own
 * and asks through its worker. null: nothing came back. */
export type Way = (path: string) => Promise<{ status: number; text: string } | null>;
const direct = (url: string): Way => async (path) => {
  try {
    const res = await fetch(url + path, { cache: "no-store", credentials: "omit", redirect: "error", referrerPolicy: "no-referrer", signal: AbortSignal.timeout(10_000) });
    return { status: res.status, text: await bounded(res) };
  } catch (e) { if (e instanceof NodeError) throw e; return null; }
};

export class NodeClient {
  readonly url: string;
  readonly #way: Way;
  constructor(url: string, way?: Way) { this.url = nodeUrl(url); this.#way = way ?? direct(this.url); }

  async #ask(path: string): Promise<Obj> {
    const res = await this.#way(path);
    if (!res) throw new NodeError("NO_ANSWER", "The node does not answer.", false);
    const raw = res.text, ok = res.status >= 200 && res.status < 300;
    let data: Obj;
    try { data = obj(JSON.parse(raw)); } catch { throw new NodeError("UNREADABLE", "This address answers, but not like a BHRAM node.", false); }
    if (!ok || data["error"] !== undefined) {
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
    return { network, genesis: hash(o["genesis"]), version: text(o["version"], 40), height: int(o["height"]), blockTimeMs: int(o["block_time_ms"]), peers: int(o["peers"]), epoch: int(o["epoch"]), health: text(o["health"], 20), message: text(o["message"], 300),
      waiting: int(o["pending_txs"]), firstBlock: int(o["first_block"]), poolStopped: o["private_pool_stopped"] !== null && o["private_pool_stopped"] !== undefined, lock: readLock(o["lock_notice"]) };
  }
  async supply(): Promise<Supply> {
    const o = await this.#ask("/v1/supply");
    return { cap: money(o["cap"]), issued: money(o["issued"]), burned: money(o["burned"]), places: Object.fromEntries(PLACES.map((p) => [p, money(o[p])])) as Supply["places"], balanced: yes(o["balanced"]) };
  }
  async epoch(): Promise<Epoch> {
    const o = await this.#ask("/v1/epoch");
    return { epoch: int(o["epoch"]), endsMs: int(o["ends_ms"]), lengthMs: int(o["length_ms"]), stakes: int(o["stakes"]) };
  }
  /** Names only from a node on this computer; a public one gives the number. */
  async peers(): Promise<{ count: number | null; ids: string[] }> {
    const o = await this.#ask("/v1/peers");
    return { count: int(o["count"]), ids: each(o["peers"], 200, (p) => text(p["id"], 100)) };
  }
  async validators(): Promise<Voting> {
    const o = await this.#ask("/v1/validators");
    return { total: money(o["total_weight"]), needed: money(o["quorum"]), list: each(o["validators"], 1000, (i) => {
      const id = hash(i["id"]) ?? text(i["id"], 100);
      return id ? { id, owner: addr(i["owner"]), bond: money(i["bond"]), weight: money(i["weight"]), banned: yes(i["banned"]) } : null;
    }) };
  }
  async block(height: number): Promise<BlockView> {
    const o = await this.#ask(`/v1/block/${height}`), h = hash(o["hash"]), n = int(o["height"]);
    if (!h || n !== height) throw new NodeError("UNREADABLE", "The node answered about a different block.", false);
    return { height: n, hash: h, parent: hash(o["parent"]), timeMs: int(o["time_ms"]), proposer: text(o["proposer"], 100), round: int(o["round"]), signers: Array.isArray(o["signers"]) ? [...new Set(list(o["signers"], 1000).map((s) => text(s, 100)).filter((s) => s !== null))] : null, txs: each(o["txs"], 5000, readSummary) };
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
      return id && (k === "tx" || k === "vote_reward" || k === "duty_reward" || k === "module_payout") ? { kind: k, id, height: int(i["height"]), timeMs: int(i["time_ms"]), received: money(i["received"]) ?? "0", spent: money(i["spent"]) ?? "0" } : null;
    }) };
  }
}

/** One thing a node on this computer saw (`/v1/events`). Read field by field;
 * what does not fit is left out. */
export type NodeEvent = { ms: number } & (
  | { kind: "tx_handed"; tx: string; peers: number; quiet: boolean }
  | { kind: "tx_seen_back"; tx: string }
  | { kind: "proposed"; height: number; round: number; proposer: string; block: string; txs: string[] }
  | { kind: "vote"; height: number; round: number; last: boolean; validator: string; weight: number; block: string }
  | { kind: "quorum"; height: number; round: number; weight: number; needed: number; total: number }
  | { kind: "final"; height: number; txs: string[] }
  | { kind: "round_failed"; height: number; round: number });
export function readEvents(v: unknown): { next: number; gap: boolean; events: NodeEvent[] } | null {
  const o = obj(v), next = int(o["next"]);
  if (next === null) return null;
  const weigh = (x: unknown): number => Number(money(x) ?? "0"), ids = (x: unknown): string[] => list(x, 1000).filter((t): t is string => hash(t) !== null);
  return { next, gap: o["gap"] === true, events: each(o["events"], 5000, (e): NodeEvent | null => {
    const ms = int(e["ms"]), height = int(e["height"]), round = int(e["round"]) ?? 0, tx = hash(e["tx"]), block = hash(e["block"]);
    if (ms === null) return null;
    switch (e["kind"]) {
      case "tx_handed": return tx ? { ms, kind: "tx_handed", tx, peers: int(e["peers"]) ?? 0, quiet: e["quiet"] === true } : null;
      case "tx_seen_back": return tx ? { ms, kind: "tx_seen_back", tx } : null;
      case "proposed": return height !== null && block ? { ms, kind: "proposed", height, round, block, proposer: text(e["proposer"], 100) ?? "", txs: ids(e["txs"]) } : null;
      case "vote": { const who = text(e["validator"], 100); return height !== null && block && who ? { ms, kind: "vote", height, round, last: e["step"] === "precommit", validator: who, weight: weigh(e["weight"]), block } : null; }
      case "quorum": return height !== null && e["step"] === "precommit" ? { ms, kind: "quorum", height, round, weight: weigh(e["weight"]), needed: weigh(e["needed"]), total: weigh(e["total"]) } : null;
      case "final": return height !== null ? { ms, kind: "final", height, txs: ids(e["txs"]) } : null;
      case "round_failed": return height !== null ? { ms, kind: "round_failed", height, round } : null;
      default: return null;
    }
  }) };
}
