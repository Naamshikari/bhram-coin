// A stand-in for a BHRAM node, for tests and screenshots only. It speaks the
// /v1 interface from docs/V2.md with made-up data. Never shipped.
import { createHash } from "node:crypto";
import type { IncomingMessage, ServerResponse } from "node:http";

const COIN = 1_000_000n;
const ALPHABET = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const sha = (s: string): string => createHash("sha256").update(s).digest("hex");
export const mockAddress = (seed: string): string => "bhr1" + [...Buffer.from(sha(seed) + sha(seed + "x"), "hex")].slice(0, 59).map((b) => ALPHABET[b % 32]).join("");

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
  /** As a node on this computer: tells every step (`/v1/events`). A public one does not. */
  local = false;
  events: Record<string, unknown>[] = [];
  /** A public node takes payments only from sites its owner named. */
  closed = false;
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
    const last = this.blocks.at(-1)!, height = last.height + 1, time_ms = Date.now(), block = sha(`block-${height}-${time_ms}`), mine = this.pool.map((t) => t.hash);
    const see = (e: Record<string, unknown>): void => { if (this.local) this.events.push({ seq: this.events.length + 1, ms: Date.now(), ...e }); }, voters = this.validators.slice(0, 6).map((v) => sha(v)), weight = String(10_000n * COIN);
    see({ kind: "proposed", height, round: 0, proposer: voters[height % 6], block, txs: mine });
    for (const step of ["prevote", "precommit"]) for (const validator of voters) see({ kind: "vote", height, round: 0, step, validator, weight, block });
    see({ kind: "quorum", height, round: 0, step: "precommit", weight: String(50_000n * COIN), needed: String(40_001n * COIN), total: String(60_000n * COIN) });
    const txs = this.pool.splice(0).map((t) => {
      Object.assign(t, { state: "final", height, time_ms });
      const a = BigInt(t.amount), fee = BigInt(t.fee), add = (m: Map<string, bigint>, k: string | null, v: bigint): void => { if (k) m.set(k, (m.get(k) ?? 0n) + v); };
      if (t.kind === "stake") { add(this.balances, t.from, -a - fee); add(this.staked, t.from, a); }
      else if (t.kind === "unstake") { add(this.balances, t.from, a - fee); add(this.staked, t.from, -a); }
      else if (t.kind === "lock_up" || t.kind === "private_in") add(this.balances, t.from, -a - fee);
      else if (t.kind === "release") add(this.balances, t.from, a - fee);
      else if (t.kind === "private_out") add(this.balances, t.from, a);
      else if (t.kind !== "private_send") { add(this.balances, t.from, -a - fee); add(this.balances, t.to, a); }
      return t;
    });
    this.blocks.push({ height, hash: block, prev_hash: last.hash, time_ms, proposer: this.validators[height % 7]!, votes: 6, txs });
    see({ kind: "final", height, round: 0, block, txs: mine, took_ms: 900 });
  }
  accept(raw: string): { status: number; body: unknown } {
    this.posts.push(raw);
    const hash = sha(raw), known = this.seen.get(hash);
    if (known) return { status: 200, body: known };
    let p: Record<string, string>;
    try { p = JSON.parse(Buffer.from(raw, "hex").toString("utf8")) as Record<string, string>; } catch { return { status: 400, body: { error: { code: "BAD_TX", message: "This is not a payment." } } }; }
    const t: Tx = { hash, kind: p["kind"]!, amount: p["amount"]!, fee: p["fee"]!, state: "pending", height: null, time_ms: Date.now(), from: p["from"] ?? null, to: p["to"] ?? null };
    this.seen.set(hash, t); this.pool.push(t);
    if (this.local) this.events.push({ seq: this.events.length + 1, ms: Date.now(), kind: "tx_handed", tx: hash, peers: 5, quiet: false }, { seq: this.events.length + 2, ms: Date.now() + 1, kind: "tx_seen_back", tx: hash });
    return { status: 200, body: t };
  }
  answer(method: string, url: URL, body: string): { status: number; body: unknown } {
    const p = url.pathname, bad = (status: number, code: string, message: string) => ({ status, body: { error: { code, message } } });
    const head = this.blocks.at(-1)!;
    const summary = (t: Tx) => ({ hash: t.hash, kind: t.kind, fee: t.fee, amount_out: t.amount });
    const full = (t: Tx) => ({ ...summary(t), state: t.state, reason: null, height: t.height, time_ms: t.time_ms, raw: "",
      inputs: t.from ? [{ id: sha(t.hash + "i"), owner: t.from, value: String(BigInt(t.amount) + BigInt(t.fee) + COIN), lock: null }] : [],
      outputs: [{ id: sha(t.hash + "o"), owner: t.to ?? "", value: t.amount, lock: null }, ...(t.from ? [{ id: sha(t.hash + "c"), owner: t.from, value: String(COIN), lock: null }] : [])] });
    if (method === "POST" && p === "/v1/tx") {
      if (this.fault === "refuse") return bad(400, "BAD_REQUEST", "This money was already spent.");
      const r = this.accept(String((JSON.parse(body) as { raw: unknown }).raw));
      if (r.status !== 200) return r;
      const t = r.body as Tx;
      return { status: 200, body: { hash: t.hash, state: t.state, reason: null, height: t.height } };
    }
    if (p === "/v1/fee") return { status: 200, body: { fee: "1000" } };
    if (p === "/v1/status") return { status: 200, body: { network: "bhram-testnet-4", genesis: sha("g"), version: "0.2.0", health: "ok", message: "Up to date.", height: head.height, block: head.hash, block_time_ms: head.time_ms, state_root: sha("s"), epoch: 3, peers: 9, claimed_height: head.height, first_block: 0, pending_txs: this.pool.length, validator: null, private_pool_stopped: null, lock_notice: null } };
    if (p === "/v1/supply") return { status: 200, body: { height: head.height, cap: String(369_000_000n * COIN), issued: String(this.minted), burned: String(this.burned), remaining: String(369_000_000n * COIN - this.minted), in_notes: String(this.minted - this.burned - 2_170_240n * COIN), in_bonds: String(70_000n * COIN), in_stakes: String(2_100_000n * COIN), in_private_pool: "0", in_offline: "0", in_zones: "0", in_programs: "0", in_islands: "0", insurance: String(240n * COIN), fees: "0", balanced: true } };
    if (p === "/v1/epoch") return { status: 200, body: { height: head.height, epoch: 3, ends_ms: head.time_ms + 3_600_000, length_ms: 86_400_000, stakes: 42, staked: String(2_100_000n * COIN) } };
    if (p === "/v1/peers") return { status: 200, body: { count: 9, peers: this.local ? Array.from({ length: 9 }, (_, i) => ({ id: sha(`peer-${i}`), inbound: false, address: null, connected_secs: 60, height: head.height, rtt_ms: 20 })) : [], me: null } };
    if (p === "/v1/events" && this.local) { const after = Number(url.searchParams.get("after")); return { status: 200, body: { next: this.events.length, gap: false, events: this.events.slice(after) } }; }
    if (p === "/v1/validators") return { status: 200, body: { height: head.height, total_weight: String(60_000n * COIN), quorum: String(40_001n * COIN), validators: this.validators.map((owner, i) => ({ id: sha(owner), key: "", owner, bond: String(10_000n * COIN), weight: i === 6 ? "0" : String(10_000n * COIN), banned: false })) } };
    let m = /^\/v1\/block\/(\d+)$/.exec(p);
    if (m) { const b = this.blocks[Number(m[1])]; return b ? { status: 200, body: { height: b.height, hash: b.hash, parent: b.prev_hash, time_ms: b.time_ms, proposer: sha(b.proposer), state_root: sha("s"), txs: b.txs.map(summary), signers: this.validators.slice(0, b.votes).map((v) => sha(v)), round: 0 } } : bad(404, "NO_BLOCK", "There is no such block yet."); }
    m = /^\/v1\/tx\/([0-9a-f]{64})$/.exec(p);
    if (m) { const t = this.seen.get(m[1]!); return t ? { status: 200, body: full(t) } : bad(404, "UNKNOWN_TX", "No such payment."); }
    m = /^\/v1\/address\/(\w+)\/(history|notes)$/.exec(p);
    if (m) {
      const a = m[1]!;
      // The demo wallet reads totals and details here; a real node returns notes.
      if (m[2] === "notes") return { status: 200, body: { address: a, height: head.height, notes: [], next: null, demo: { balance: String(this.balances.get(a) ?? 0n), staked: String(this.staked.get(a) ?? 0n), txs: [...this.seen.values()].filter((t) => t.from === a || t.to === a).sort((x, y) => (y.time_ms ?? 0) - (x.time_ms ?? 0)) } } };
      const all = [...this.seen.values()].filter((t) => t.state === "final" && (t.from === a || t.to === a)).sort((x, y) => (y.time_ms ?? 0) - (x.time_ms ?? 0));
      const limit = Number(url.searchParams.get("limit") ?? 50), at = Number((url.searchParams.get("before") ?? "0-0").split("-")[1]);
      const items = all.slice(at, at + limit).map((t) => ({ kind: "tx", id: t.hash, height: t.height, time_ms: t.time_ms, received: t.to === a ? t.amount : "0", spent: t.from === a ? String(BigInt(t.amount) + BigInt(t.fee)) : "0" }));
      return { status: 200, body: { address: a, height: head.height, items, next: at + limit < all.length ? `0-${at + limit}` : null } };
    }
    return bad(404, "NOT_FOUND", "Not found.");
  }
  async handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
    let body = "";
    for await (const c of req) body += String(c);
    const cors = { "access-control-allow-origin": "*", "access-control-allow-headers": "content-type" };
    if (req.method === "OPTIONS") { res.writeHead(204, cors).end(); return; }
    const submit = req.method === "POST" && req.url === "/v1/tx";
    if (req.method === "POST" && this.closed) { req.socket.destroy(); return; }
    if (submit && this.fault === "drop-request") { req.socket.destroy(); return; }
    if (submit && this.fault === "unavailable") { res.writeHead(503, { ...cors, "content-type": "application/json" }).end('{"error":{"code":"BUSY","message":"busy"}}'); return; }
    const ask = new URL(req.url ?? "/", "http://x");
    // Keeps the question open until something happens, as the node does.
    if (this.local && ask.pathname === "/v1/events") for (let n = Number(ask.searchParams.get("wait")) * 20; n > 0 && this.events.length <= Number(ask.searchParams.get("after")); n--) await new Promise((ok) => setTimeout(ok, 50));
    const out = this.answer(req.method ?? "GET", new URL(req.url ?? "/", "http://x"), body);
    if (submit && this.fault === "drop-reply") { req.socket.destroy(); return; }
    res.writeHead(out.status, { ...cors, "content-type": "application/json", "cache-control": "no-store" }).end(JSON.stringify(out.body));
  }
}
