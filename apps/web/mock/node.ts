// A stand-in for a BHRAM node, for tests and screenshots only. It speaks the
// /v1 interface from docs/V2.md with made-up data. Never shipped.
import { createHash } from "node:crypto";
import type { IncomingMessage, ServerResponse } from "node:http";

const COIN = 1_000_000n;
const ALPHABET = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const sha = (s: string): string => createHash("sha256").update(s).digest("hex");
export const mockAddress = (seed: string): string => "bhr1" + [...Buffer.from(sha(seed) + sha(seed + "x"), "hex")].slice(0, 58).map((b) => ALPHABET[b % 32]).join("");

interface Tx { hash: string; kind: string; amount: string; fee: string; state: string; height: number | null; time_ms: number | null; from: string | null; to: string | null; reason?: string }
interface Block { height: number; hash: string; prev_hash: string; time_ms: number; proposer: string; votes: number; txs: Tx[] }
export type Fault = "none" | "drop-reply" | "drop-request" | "unavailable" | "refuse";

export class MockNode {
  blocks: Block[] = [];
  pool: Tx[] = [];
  seen = new Map<string, Tx>();
  posts: string[] = [];
  balances = new Map<string, bigint>();
  staked = new Map<string, bigint>();
  minted = 12_480_000n * COIN;
  burned = 1_204n * COIN + 500_000n;
  fault: Fault = "none";
  validators = Array.from({ length: 7 }, (_, i) => mockAddress(`validator-${i}`));
  constructor(now = Date.now()) {
    const people = Array.from({ length: 6 }, (_, i) => mockAddress(`person-${i}`));
    let prev = "0".repeat(64);
    for (let height = 0; height < 60; height++) {
      const time_ms = now - (60 - height) * 47_000;
      const n = height === 0 ? 0 : [1, 0, 2, 1, 0, 3, 0, 1][height % 8]!;
      const txs = Array.from({ length: n }, (_, k): Tx => {
        const hash = sha(`tx-${height}-${k}`), kind = ["transfer", "transfer", "faucet", "stake"][(height + k) % 4]!;
        const t: Tx = { hash, kind, amount: String(BigInt((height * 7919 + k * 131) % 900 + 1) * COIN / 4n), fee: "1000", state: "final", height, time_ms, from: kind === "faucet" ? null : people[(height + k) % 6]!, to: people[(height * 3 + k + 1) % 6]! };
        this.seen.set(hash, t);
        return t;
      });
      const hash = sha(`block-${height}`);
      this.blocks.push({ height, hash, prev_hash: prev, time_ms, proposer: this.validators[height % 7]!, votes: height === 0 ? 0 : 5 + (height % 3), txs });
      prev = hash;
    }
  }
  /** Put waiting payments into a new block. */
  mine(): void {
    if (!this.pool.length) return;
    const last = this.blocks.at(-1)!, height = last.height + 1, time_ms = Date.now();
    const txs = this.pool.splice(0).map((t) => {
      Object.assign(t, { state: "final", height, time_ms });
      const a = BigInt(t.amount), fee = BigInt(t.fee), add = (m: Map<string, bigint>, k: string | null, v: bigint): void => { if (k) m.set(k, (m.get(k) ?? 0n) + v); };
      if (t.kind === "stake") { add(this.balances, t.from, -a - fee); add(this.staked, t.from, a); }
      else if (t.kind === "unstake") { add(this.balances, t.from, a - fee); add(this.staked, t.from, -a); }
      else { add(this.balances, t.from, -a - fee); add(this.balances, t.to, a); }
      return t;
    });
    this.blocks.push({ height, hash: sha(`block-${height}-${time_ms}`), prev_hash: last.hash, time_ms, proposer: this.validators[height % 7]!, votes: 6, txs });
  }
  accept(raw: string): { status: number; body: unknown } {
    this.posts.push(raw);
    const hash = sha(raw), known = this.seen.get(hash);
    if (known) return { status: 200, body: known };
    let p: Record<string, string>;
    try { p = JSON.parse(Buffer.from(raw, "hex").toString("utf8")) as Record<string, string>; } catch { return { status: 400, body: { error: { code: "BAD_TX", message: "This is not a payment." } } }; }
    const t: Tx = { hash, kind: p["kind"]!, amount: p["amount"]!, fee: p["fee"]!, state: "pending", height: null, time_ms: Date.now(), from: p["from"] ?? null, to: p["to"] ?? null };
    this.seen.set(hash, t); this.pool.push(t);
    return { status: 200, body: t };
  }
  answer(method: string, url: URL, body: string): { status: number; body: unknown } {
    const p = url.pathname, bad = (status: number, code: string, message: string) => ({ status, body: { error: { code, message } } });
    const head = this.blocks.at(-1)!;
    if (method === "POST" && p === "/v1/tx") {
      if (this.fault === "refuse") return bad(422, "NOTE_SPENT", "This money was already spent.");
      return this.accept(String((JSON.parse(body) as { raw: unknown }).raw));
    }
    if (p === "/v1/fee") return { status: 200, body: { fee: "1000" } };
    if (p === "/v1/status") return { status: 200, body: { network: "bhram-testnet-4", version: "0.2.0", height: head.height, head_hash: head.hash, head_time_ms: head.time_ms, peers: 9, validators: 7, quorum: 5, syncing: false, epoch: 3 } };
    if (p === "/v1/supply") return { status: 200, body: { cap: String(369_000_000n * COIN), minted: String(this.minted), burned: String(this.burned), circulating: String(this.minted - this.burned), staked: String(2_100_000n * COIN), bonded: String(70_000n * COIN), insurance: String(240n * COIN) } };
    if (p === "/v1/validators") return { status: 200, body: { validators: this.validators.map((address, i) => ({ address, bond: String(10_000n * COIN), active: i !== 6 })) } };
    let m = /^\/v1\/block\/(\d+)$/.exec(p);
    if (m) { const b = this.blocks[Number(m[1])]; return b ? { status: 200, body: b } : bad(404, "NO_BLOCK", "There is no such block yet."); }
    m = /^\/v1\/tx\/([0-9a-f]{64})$/.exec(p);
    if (m) { const t = this.seen.get(m[1]!); return t ? { status: 200, body: t } : bad(404, "UNKNOWN_TX", "No such payment."); }
    m = /^\/v1\/address\/(\w+)\/(history|notes)$/.exec(p);
    if (m) {
      const a = m[1]!;
      if (m[2] === "notes") return { status: 200, body: { address: a, balance: String(this.balances.get(a) ?? 0n), staked: String(this.staked.get(a) ?? 0n) } };
      const all = [...this.seen.values()].filter((t) => t.from === a || t.to === a).sort((x, y) => (y.time_ms ?? 0) - (x.time_ms ?? 0));
      const limit = Number(url.searchParams.get("limit") ?? 25), at = Number(url.searchParams.get("before") ?? 0);
      return { status: 200, body: { items: all.slice(at, at + limit), next: at + limit < all.length ? String(at + limit) : null } };
    }
    return bad(404, "NOT_FOUND", "Not found.");
  }
  async handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
    let body = "";
    for await (const c of req) body += String(c);
    const cors = { "access-control-allow-origin": "*", "access-control-allow-headers": "content-type" };
    if (req.method === "OPTIONS") { res.writeHead(204, cors).end(); return; }
    const submit = req.method === "POST";
    if (submit && this.fault === "drop-request") { req.socket.destroy(); return; }
    if (submit && this.fault === "unavailable") { res.writeHead(503, { ...cors, "content-type": "application/json" }).end('{"error":{"code":"BUSY","message":"busy"}}'); return; }
    const out = this.answer(req.method ?? "GET", new URL(req.url ?? "/", "http://x"), body);
    if (submit && this.fault === "drop-reply") { req.socket.destroy(); return; }
    res.writeHead(out.status, { ...cors, "content-type": "application/json", "cache-control": "no-store" }).end(JSON.stringify(out.body));
  }
}
