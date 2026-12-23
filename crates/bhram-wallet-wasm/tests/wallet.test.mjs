// The built package in Node, with storage and network made here.
// Run: node --test tests/*.test.mjs
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { openWallet, word_list } from "../js/index.js";

const G = "07".repeat(32), PW = "tulip arcade 58 mill";
const wasm = await readFile(new URL("../pkg/bhram_wallet_wasm_bg.wasm", import.meta.url));
const same = (a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)) === 0;

class Page {
  files = new Map(); time = 1_800_000_000_000; answer = () => null; failSave = false;
  now() { return this.time; }
  async load(s) { return this.files.get(s) ?? null; }
  async swap(s, expect, bytes, digest) {
    if (this.failSave) throw new Error("disk full");
    const now = this.files.get(s);
    const fits = expect.kind === "anything" || (expect.kind === "nothing" ? !now : !!now && same(digest(now), expect.digest));
    if (!fits) return "conflict";
    this.files.set(s, Uint8Array.from(bytes));
    return "done";
  }
  async get(path) { return this.answer(path); }
  async post(path, json) { return this.answer(path, json); }
}
const open = (p) => openWallet(p, G, wasm);
const code = (c) => (e) => { assert.equal(e.code, c, e.message); assert.ok(e instanceof Error && e.message.length > 5); return true; };

test("create, lock, open, words, backup, restore", async () => {
  const p = new Page(), w = await open(p);
  assert.equal(await w.presence(), "none");
  await assert.rejects(w.create("short"), code("PASSWORD_TOO_SHORT"));
  const i = await w.create(PW);
  assert.match(i.address, /^bhr1/);
  assert.equal(i.backed_up, false);
  await assert.rejects(w.create(PW), code("WALLET_EXISTS"));
  assert.deepEqual(w.balance(), { available: "0", private: "0", pending: "0", staked: "0", bonded: "0", unbonding: "0", locked: "0",
    recovered: "0", passed_on: "0", reported: "0" });
  await assert.rejects(w.reveal("wrong one"), code("WRONG_PASSWORD"));
  const words = await w.reveal(PW), l = words.split(" ");
  assert.equal(l.length, 24);
  assert.ok(l.every((x) => word_list().includes(x)));
  await w.confirm_backup([[1, l[0]], [9, l[8]], [24, l[23]]]);
  assert.equal(w.info().backed_up, true);
  for (const f of p.files.values()) assert.ok(!Buffer.from(f).includes(l.slice(0, 3).join(" ")));
  const shares = await w.reveal_shares(PW, 2, 3);
  assert.equal(shares.length, 3);
  const file = await w.export_backup(PW, "walnut ferry 77 loft");
  w.lock();
  assert.throws(() => w.balance(), code("LOCKED"));
  assert.equal(await w.presence(), "locked");
  // Another page over the same storage.
  const again = await open(p);
  assert.equal((await again.open(PW)).address, i.address);

  const q = await open(new Page());
  assert.equal((await q.restore(PW, words)).address, i.address);
  const s = await open(new Page());
  assert.equal((await s.restore_shares(PW, [shares[2], shares[0]])).address, i.address);
  const b = await open(new Page());
  await assert.rejects(b.import_backup(file, "not this one", PW), code("WRONG_PASSWORD"));
  const r = await b.import_backup(file, "walnut ferry 77 loft", PW);
  assert.equal(r.address, i.address);
  assert.equal(r.new_on_this_device, true);
});

test("texts", async () => {
  const w = await open(new Page()), to = (await w.create(PW)).address;
  assert.equal(w.parse_amount("12.5"), "12500000");
  assert.throws(() => w.parse_amount("1,5"), code("BAD_AMOUNT"));
  const t = w.write_request({ to, amount: "12500000", note: "चाय & more" });
  assert.deepEqual(w.read_request(t), { to, amount: "12500000", note: "चाय & more" });
  assert.throws(() => w.read_request(t.replace("12.5", "13.5")), code("BAD_REQUEST"));
  const q = w.qr(t);
  assert.equal(q.dark.length, q.size ** 2);
  assert.match(q.dark, /^1111111/);
});

test("vaults and texts for a second device", async () => {
  const w = await open(new Page()), me = (await w.create(PW)).address;
  assert.deepEqual(w.vaults(), []);
  const vault = "11".repeat(32);
  await assert.rejects(w.prepare_vault({ act: "refuse", vault }), code("NOT_ALLOWED"));
  await assert.rejects(w.prepare_vault({ act: "start", amount: "5000000", recovery: me }), code("NOT_ALLOWED"));
  await assert.rejects(w.prepare_vault({ act: "ask", vault, amount: "1", more: 1 }), code("BAD_REQUEST"));
  assert.throws(() => w.joint_text(vault), code("UNKNOWN_PAYMENT"));
  for (const t of ["", "BHRAM-JOINT:", "BHRAM-JOINT:ABC", "x".repeat(600_000)]) await assert.rejects(w.joint_view(t), code("BAD_REQUEST"));
  const text = "BHRAM-JOINT:" + "ABCDEFG2".repeat(300), parts = w.to_parts(text);
  assert.ok(parts.length > 1 && parts.every((p) => w.qr(p).size > 20));
  assert.deepEqual(w.from_parts(parts.slice(1)), { have: parts.length - 1, of: parts.length, text: null });
  assert.equal(w.from_parts(parts.reverse()).text, text);
  assert.throws(() => w.from_parts(["hello"]), code("BAD_REQUEST"));
});

test("nothing the page or a node can send breaks it", async () => {
  const p = new Page(), w = await open(p);
  await w.create(PW);
  const body = (x) => ({ status: 200, body: new TextEncoder().encode(x) });
  const answers = [null, undefined, 5, "x", {}, { status: 200 }, { status: NaN, body: new Uint8Array() }, { status: 200, body: "text" },
    body(""), body("null"), body("[]"), body("{}"), body("[".repeat(100_000)), body('{"genesis":"' + G + '","height":18446744073709551615,"block_time_ms":0}'),
    body('{"genesis":"' + G + '","height":-1,"block_time_ms":0}'), body('{"genesis":"00","height":1,"block_time_ms":0}')];
  for (const a of answers) {
    p.answer = () => a;
    await assert.rejects(w.sync(), (e) => { assert.ok(["OFFLINE", "BAD_NODE", "WRONG_NETWORK"].includes(e.code), `${JSON.stringify(a)?.slice(0, 80)}: ${e.code}`); return true; });
  }
  p.answer = () => { throw new Error("no"); };
  await assert.rejects(w.sync(), code("OFFLINE"));
  const loop = {}; loop.loop = loop;
  for (const a of [null, undefined, 1, "send", [], {}, loop, { do: "send" }, { do: "send", to: "x", amount: 5 }, { do: "send", to: "x", amount: "-5" },
    { do: "send", to: "x", amount: "99999999999999999999999" }, { do: "send", to: "x", amount: "1", extra: 1 }, { do: "x".repeat(1_000_000) }]) {
    await assert.rejects(w.prepare(a), (e) => typeof e.code === "string" && e.code !== "INTERNAL");
  }
  await assert.rejects(w.confirm("nonsense"), code("STALE_DRAFT"));
  assert.throws(() => w.shared_view("bhram-shared:zz"), (e) => typeof e.code === "string");
  await assert.rejects(w.import_backup(new Uint8Array(1000), "aaaaaaaa", "aaaaaaaa"), code("BAD_FILE"));
  assert.equal(w.balance().available, "0", "still alive after all that");
});

test("a page that cannot save is told so, and calls in a row all finish", async () => {
  const p = new Page(), w = await open(p);
  p.failSave = true;
  await assert.rejects(w.create(PW), code("STORAGE"));
  p.failSave = false;
  await w.create(PW);
  const all = await Promise.allSettled([w.sync(), w.presence(), w.sync(), w.reveal(PW)]);
  assert.deepEqual(all.map((x) => x.status), ["rejected", "fulfilled", "rejected", "fulfilled"]);
  // Lock in the middle of a refresh.
  let go; p.answer = () => new Promise((ok) => { go = () => ok(null); });
  const s = w.sync();
  await new Promise((ok) => setTimeout(ok, 5));
  assert.throws(() => w.balance(), code("BUSY"));
  w.lock();
  go();
  await assert.rejects(s, code("OFFLINE"));
  assert.throws(() => w.balance(), code("LOCKED"));
});

test("island: a till without internet, and who may be a keeper", async () => {
  const p = new Page(), w = await open(p);
  await w.create(PW);
  assert.deepEqual(await w.island_sales(), []);
  await assert.rejects(w.island_sell("5"), code("BAD_AMOUNT"));
  const s = await w.island_sell("10000000");
  assert.equal(s.state, "open");
  assert.equal(s.send.length, 1);
  const asked = await w.island_look(s.send[0]);
  assert.deepEqual([asked.amount, asked.digits], ["10000000", s.digits]);
  await assert.rejects(w.island_pay(s.send[0]), code("NOT_ALLOWED"));
  await assert.rejects(w.island_receive(new Uint8Array(9)), code("NOT_ALLOWED"));
  await assert.rejects(w.island_round(s.id), code("NOT_ALLOWED"));
  w.lock();
  await w.open(PW);
  assert.deepEqual((await w.island_sales()).map((x) => x.id), [s.id]);
  // A page alone has no counter that a restore does not touch.
  await assert.rejects(w.island_keeper_key(false), code("NOT_ALLOWED"));
  assert.equal(await w.island_keeper(), null);

  let count = 0;
  const q = new Page();
  q.mark = async () => count;
  q.set_mark = async (n) => { count = n; return "done"; };
  const k = await open(q);
  await k.create(PW);
  const key = await k.island_keeper_key(false);
  assert.match(key, /^bhr1/);
  assert.equal(await k.island_keeper_key(false), key);
  const v = await k.island_keeper();
  assert.deepEqual([v.key, v.island, v.office], [key, null, null]);
  // The counter went on without this file: it is an older copy.
  count = 1;
  k.lock();
  await k.open(PW);
  await assert.rejects(k.island_keeper(), code("NOT_ALLOWED"));
});
