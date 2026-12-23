// DEMO ONLY. A stand-in for the Rust wallet, used in tests and screenshots
// while crates/bhram-wallet-wasm is being built. It has no real keys and
// no real signatures. Production builds do not contain this file: a test
// checks that.
import qrcode from "qrcode-generator";
import { isMicro } from "../lib/format.ts";
import { isAddress } from "../lib/rpc.ts";
import { WalletError, type Action, type Balance, type Engine, type Host, type ImportReport, type Info, type Payment, type Position, type Preview, type Request, type TxFact } from "./engine.ts";

export const DEMO_MARK = "bhram-demo-engine";
const LIST = "anchor basket candle desert engine forest garden harbor island jacket kernel lantern marble needle orange pencil quarry ribbon saddle timber velvet window yellow zebra copper meadow silver tunnel".split(" ");
const enc = new TextEncoder(), dec = new TextDecoder();
const hex = (b: ArrayBuffer | Uint8Array): string => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
const sha = async (s: string): Promise<Uint8Array> => new Uint8Array(await crypto.subtle.digest("SHA-256", enc.encode(s)));
const digest = (b: Uint8Array): Uint8Array => { let h = 2166136261; for (const x of b) h = Math.imul(h ^ x, 16777619) >>> 0; return new Uint8Array(new Uint32Array([h, b.length]).buffer); };
const FEE = 1000n;

interface Saved { words: string; password: string; address: string; created_ms: number; backed_up: boolean; payments: Payment[] }

export async function demoEngine(host: Host): Promise<Engine> {
  let s: Saved | null = null, disk: Uint8Array | null = null;
  let chain = { available: 0n, staked: 0n, height: 0, ms: 0, history: [] as TxFact[] };
  const drafts = new Map<string, Preview>();
  const need = (): Saved => { if (!s) throw new WalletError("LOCKED", "The wallet is locked."); return s; };
  const save = async (): Promise<void> => {
    const bytes = enc.encode(DEMO_MARK + JSON.stringify(need()));
    if (await host.swap("wallet", disk ? { kind: "digest", digest: digest(disk) } : { kind: "nothing" }, bytes, digest) === "conflict") throw new WalletError("CHANGED_ELSEWHERE", "The wallet file was changed by another window. Nothing was overwritten.");
    disk = bytes;
  };
  const read = (b: Uint8Array): Saved => { const t = dec.decode(b); if (!t.startsWith(DEMO_MARK)) throw new WalletError("BAD_FILE", "This file is not a BHRAM wallet, or it is damaged."); return JSON.parse(t.slice(DEMO_MARK.length)) as Saved; };
  const checkNew = (p: string): void => { if (p.length < 8) throw new WalletError("PASSWORD_TOO_SHORT", "The password must have at least 8 characters."); };
  const start = async (words: string, password: string, backed_up: boolean): Promise<Info> => {
    checkNew(password);
    if (await host.load("wallet")) throw new WalletError("WALLET_EXISTS", "A wallet already exists on this device. It was not replaced.");
    const a = [...await sha(words), ...await sha(words + "x")].slice(0, 59).map((b) => "qpzry9x8gf2tvdw0s3jn54khce6mua7l"[b % 32]).join("");
    s = { words, password, address: `bhr1${a}`, created_ms: host.now(), backed_up, payments: [] }; disk = null;
    await save();
    return info();
  };
  const info = (): Info => { const w = need(); return { address: w.address, private_address: `bhrp1${w.address.slice(4)}`, taken_over: null, network: "bhram-testnet-4", created_ms: w.created_ms, backed_up: w.backed_up, synced_height: chain.height, synced_ms: chain.ms }; };
  const ask = async (path: string): Promise<Record<string, unknown>> => {
    const r = await host.get(path);
    if (!r) throw new WalletError("OFFLINE", "Could not reach the node.");
    if (r.status !== 200) throw new WalletError("NODE", "The node could not answer.");
    return JSON.parse(dec.decode(r.body)) as Record<string, unknown>;
  };
  const check = (p: string): void => { if (need().password !== p) throw new WalletError("WRONG_PASSWORD", "Wrong password."); };
  const amountOf = (a: Action): bigint => ("amount" in a ? BigInt(a.amount) : a.do === "unstake" ? chain.staked : a.do === "release" ? BigInt(engine.locks().find((l) => l.id === a.note)?.value ?? "0") : 0n);
  /** What an action takes from the public balance. */
  const costs = (a: Action): bigint => (a.do === "unstake" ? FEE : ["release", "private_send", "private_out", "faucet"].includes(a.do) ? 0n : amountOf(a) + FEE);
  const sumOf = (kinds: Action["do"][], states: string[]): bigint => need().payments.filter((p) => kinds.includes(p.action.do) && states.includes(p.state)).reduce((t, p) => t + amountOf(p.action) + (p.action.do === "private_in" ? 0n : FEE), 0n);
  const hidden = (): bigint => sumOf(["private_in"], ["final"]) - sumOf(["private_send", "private_out"], ["final", "pending"]);
  const reserved = (): bigint => need().payments.filter((p) => p.state === "pending").reduce((t, p) => t + costs(p.action), 0n);
  const send = async (p: Payment): Promise<void> => {
    p.sends++;
    const r = await host.post("/v1/tx", JSON.stringify({ raw: p.raw }));
    if (r && r.status !== 200) { const e = (JSON.parse(dec.decode(r.body)) as { error?: { message?: string } }).error; p.node_said = e?.message ?? "no reason given"; }
    else if (r) delete p.node_said;
    await save();
  };
  const none = (): never => { throw new WalletError("NOT_ALLOWED", "Not possible: the demo has no contracts."); };
  const blank = (d: Pick<Preview, "draft" | "action" | "fee" | "change">): Payment => ({ id: "", draft: d.draft, action: d.action, inputs: [], input_total: "0", change: d.change, fee: d.fee, raw: "", created_ms: host.now(), private: d.action.do.startsWith("private_"), base_height: chain.height, valid_until: chain.height + 1000, state: "pending", sends: 0, last_send_ms: 0 });
  const engine: Engine = {
    async presence() { return s ? "open" : (await host.load("wallet")) ? "locked" : "none"; },
    create: (password) => start(Array.from(crypto.getRandomValues(new Uint8Array(24)), (b) => LIST[b % LIST.length]!).join(" "), password, false),
    async restore(password, words) {
      const list = words.trim().toLowerCase().split(/\s+/).filter(Boolean);
      if (list.length !== 24) throw new WalletError("BAD_WORDS", `These recovery words are not valid: ${list.length} words given, 24 needed`);
      const wrong = list.findIndex((w) => !LIST.includes(w));
      if (wrong >= 0) throw new WalletError("BAD_WORDS", `These recovery words are not valid: word ${wrong + 1} is not in the word list`);
      return start(list.join(" "), password, true);
    },
    async open(password) {
      const b = await host.load("wallet");
      if (!b) throw new WalletError("NO_WALLET", "There is no wallet on this device yet.");
      const w = read(b);
      if (w.password !== password) throw new WalletError("WRONG_PASSWORD", "Wrong password.");
      s = w; disk = b;
      return info();
    },
    lock() { s = null; drafts.clear(); },
    info,
    async reveal(p) { check(p); return need().words; },
    async confirm_backup(answers) {
      const list = need().words.split(" ");
      for (const [n, w] of answers) if (list[n - 1] !== w.trim().toLowerCase()) throw new WalletError("BAD_WORDS", `Word ${n} is not right.`);
      need().backed_up = true; await save();
    },
    async change_password(old, next) { checkNew(next); check(old); need().password = next; await save(); },
    balance(): Balance { const r = reserved(), z = "0"; return { available: String(chain.available > r ? chain.available - r : 0n), pending: String(r), staked: String(chain.staked), bonded: z, unbonding: z, locked: z, private: String(hidden()), recovered: z, passed_on: z, reported: z }; },
    payments: () => need().payments.slice().reverse(),
    history: (skip, limit) => chain.history.slice(skip, skip + limit),
    positions: (): Position[] => (chain.staked > 0n ? [{ id: "a".repeat(64), kind: "stake", amount: String(chain.staked) }] : []),
    locks: () => { const w = need(), gone = new Set(w.payments.filter((p) => p.state !== "refused").map((p) => (p.action.do === "release" ? p.action.note : "")));
      return w.payments.flatMap((p) => (p.action.do === "lock_up" && p.action.template.template === "allowance" && p.state === "final" && !gone.has(p.id) ? [{ id: p.id, value: p.action.amount, mine: true, proven: true, lock: { ...p.action.template, from: w.address, available_now: p.action.template.limit, next_period_ms: (p.time_ms ?? 0) + p.action.template.period_ms, expires_at_ms: null, payees: [] } }] : [])); },
    async watch() { /* the demo has one wallet */ },
    resync: () => engine.sync(),
    // No contracts in the demo: their screens are tried with the real core.
    vaults: () => [], contracts: () => [], assets: () => [],
    async vault_rules() { return false; },
    async prepare_vault() { return none(); }, joint_text: () => none(), async joint_view() { return none(); }, async joint_sign() { return none(); }, async joint_send() { return none(); }, to_parts: () => none(),
    async contract() { return none(); }, async package() { return none(); }, read_package: () => none(), parse_units: () => none(),
    recoveries: () => [],
    async adopt() { /* the demo has one wallet */ },
    async prepare_recovery() { throw new WalletError("NOT_ALLOWED", "Not possible: the demo has no recovery."); },
    async restore_shares() { throw new WalletError("BAD_SHARES", "These recovery shares do not work: the demo has none."); },
    async reveal_shares(p) { check(p); return ["first demo part", "second demo part", "third demo part"]; },
    async sync() {
      const me = need().address, st = await ask("/v1/status"), n = (await ask(`/v1/address/${me}/notes`))["demo"] as Record<string, unknown>;
      const items = (n["txs"] as Record<string, unknown>[]).filter((t) => t["state"] === "final");
      chain = { available: BigInt(String(n["balance"])), staked: BigInt(String(n["staked"])), height: Number(st["height"]), ms: host.now(),
        history: items.map((t) => { const out = t["from"] === me, amount = String(t["amount"]), other = String(out ? t["to"] : t["from"]);
          return { id: String(t["hash"]), height: Number(t["height"]), time_ms: Number(t["time_ms"]), kind: String(t["kind"]), received: out ? "0" : amount, sent: out ? String(BigInt(amount) + BigInt(String(t["fee"]))) : "0", fee: String(t["fee"]), spent: [], private_received: "0", private_sent: "0", with: other === "null" ? [] : [other] }; }) };
      let changed = false;
      for (const p of need().payments) { const f = chain.history.find((x) => x.id === p.id); if (f && p.state !== "final") { Object.assign(p, { state: "final", height: f.height, time_ms: f.time_ms }); delete p.node_said; changed = true; } }
      if (changed) await save();
      return { height: chain.height, new_transactions: 0, finished: [], resent: 0, private_error: null, offline_error: null, island_error: null, program_error: null, taken_over: null, recovery_error: null };
    },
    async resend() { const open = need().payments.filter((p) => p.state === "pending"); for (const p of open) await send(p); return open.length; },
    async prepare(action) {
      const to = action.do === "lock_up" ? ("to" in action.template ? action.template.to : null) : "to" in action ? action.to : null;
      if (to !== undefined && to !== null && !isAddress(to) && !engine.valid_private_address(to)) throw new WalletError("BAD_ADDRESS", "Not a valid address: check it for a missing or wrong letter.");
      const amount = amountOf(action), secret = action.do === "private_send" || action.do === "private_out";
      const need1 = secret ? amount + FEE : costs(action), free = secret ? hidden() : BigInt(engine.balance().available), brings = action.do === "release" || action.do === "private_out";
      if (amount <= 0n && action.do !== "cancel") throw new WalletError("BAD_AMOUNT", "Not a valid amount: must be more than zero.");
      if (need1 > free) throw new WalletError("INSUFFICIENT", `Not enough money: ${Number(free) / 1e6} available, ${Number(need1) / 1e6} needed including the fee.`);
      const same = action.do === "send" ? need().payments.find((p) => p.state === "pending" && p.action.do === "send" && p.action.to === action.to && p.action.amount === action.amount) : undefined;
      const p: Preview = { draft: hex(crypto.getRandomValues(new Uint8Array(16))), action, amount: String(amount), fee: String(FEE), total: String(need1), receives: String(brings ? amount - (action.do === "release" ? FEE : 0n) : 0n), change: String(free - need1), notes_used: 1, same_as_pending: same?.id ?? null };
      drafts.set(p.draft, p);
      return p;
    },
    async confirm(draft) {
      const d = drafts.get(draft);
      if (!d) throw new WalletError("STALE_DRAFT", "This preview is no longer valid: make a new one.");
      drafts.delete(draft);
      const a = d.action, me = need().address;
      const raw = hex(enc.encode(JSON.stringify({ kind: a.do === "send" ? "transfer" : a.do, amount: d.amount, fee: d.fee, from: me, to: a.do === "send" ? a.to : me, n: draft })));
      const p: Payment = { ...blank(d), id: hex(await sha(raw)), raw };
      need().payments.push(p); await save(); await send(p);
      return { ...p };
    },
    max_sendable() { const f = BigInt(engine.balance().available); return String(f > FEE ? f - FEE : 0n); },
    async export_backup(p, backup) { check(p); checkNew(backup); return enc.encode(DEMO_MARK + JSON.stringify({ ...need(), password: backup })); },
    async import_backup(file, backup, next): Promise<ImportReport> {
      const w = read(file);
      if (w.password !== backup) throw new WalletError("WRONG_PASSWORD", "Wrong password.");
      if (s) { if (s.address !== w.address) throw new WalletError("NOT_ALLOWED", "Not possible: this backup belongs to another wallet."); return { address: w.address, created_ms: w.created_ms, recovery_secret: false, new_on_this_device: false, payments_added: 0, payments_already_here: w.payments.length, unfinished_payments: 0, history_entries: 0 }; }
      await start(w.words, next, true); need().payments = w.payments; await save();
      return { address: w.address, created_ms: w.created_ms, recovery_secret: false, new_on_this_device: true, payments_added: w.payments.length, payments_already_here: 0, unfinished_payments: w.payments.filter((p) => p.state === "pending").length, history_entries: 0 };
    },
    max_private() { const f = hidden(); return String(f > FEE ? f - FEE : 0n); },
    valid_address: (t) => isAddress(t),
    valid_private_address: (t) => /^bhrp1/.test(t) && isAddress(t.replace(/^bhrp1/, "bhr1")),
    parse_amount(t) {
      const m = /^(\d{1,9})(?:\.(\d{1,6}))?$/.exec(t.trim().replaceAll(",", ""));
      if (!m) throw new WalletError("BAD_AMOUNT", "Not a valid amount: use digits and at most 6 decimals.");
      return (m[1]! + (m[2] ?? "").padEnd(6, "0")).replace(/^0+(?=\d)/, "");
    },
    write_request(r) { return `bhram:${r.to}${r.amount ? `?amount=${r.amount}` : ""}`; },
    read_request(t): Request {
      const m = /^bhram:(bhr1[a-z0-9]+)(?:\?amount=(\d+))?$/i.exec(t.trim());
      if (!m || !isAddress(m[1])) throw new WalletError("BAD_REQUEST", "Not a valid payment request: it cannot be read.");
      return { to: m[1], amount: isMicro(m[2]) ? m[2] : null, note: null };
    },
    qr(t) { const q = qrcode(0, "M"); q.addData(t); q.make(); const size = q.getModuleCount(); let dark = ""; for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) dark += q.isDark(y, x) ? "1" : "0"; return { size, dark }; },
    async faucet() {
      const me = need().address, n = hex(crypto.getRandomValues(new Uint8Array(8)));
      const raw = hex(enc.encode(JSON.stringify({ kind: "faucet", amount: "100000000", fee: "0", to: me, n })));
      const r = await host.post("/v1/tx", JSON.stringify({ raw }));
      if (!r) throw new WalletError("OFFLINE", "Could not reach the node.");
      return { ...blank({ draft: "", action: { do: "faucet", amount: "100000000" }, fee: "0", change: "0" }), id: hex(await sha(raw)), sends: 1 };
    },
  };
  return engine;
}
