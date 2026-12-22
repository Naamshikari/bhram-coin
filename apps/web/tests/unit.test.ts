import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { amount } from "../src/lib/format.ts";
import { fold, PAST } from "../src/lib/fold.ts";
import { isAddress, NodeClient, NodeError, nodeUrl, readTx } from "../src/lib/rpc.ts";
import { openRows } from "../scripts/gate.ts";
import { downloadsHtml, parseRelease } from "../src/site/release.ts";
import { CSP_HEADER } from "../scripts/csp.ts";
import { mockAddress } from "../mock/node.ts";

const root = join(import.meta.dirname, "..");
const read = (f: string): string => readFileSync(join(root, f), "utf8");
const walk = (d: string): string[] => readdirSync(join(root, d), { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(`${d}/${e.name}`) : [`${d}/${e.name}`]));

test("amounts are exact at every size", () => {
  assert.equal(amount("0"), "0");
  assert.equal(amount("1"), "0.000001");
  assert.equal(amount("1500000"), "1.5");
  assert.equal(amount("369000000000000"), "369,000,000");
  assert.equal(amount("18446744073709551615"), "18,446,744,073,709.551615");
  for (const bad of ["-1", "1.5", "1e9", "", "abc", null, "1".repeat(30)]) assert.equal(amount(bad as string), "unknown");
});

test("only https, or this computer, can be a node", () => {
  assert.equal(nodeUrl("node.example"), "https://node.example");
  assert.equal(nodeUrl(" https://node.example/x/ "), "https://node.example/x");
  assert.equal(nodeUrl("http://127.0.0.1:8645"), "http://127.0.0.1:8645");
  for (const bad of ["", "http://node.example", "javascript:alert(1)", "https://user:pw@node.example", "https://a.example/?x=1", "ftp://a.example", "http://127.0.0.1.evil.example"])
    assert.throws(() => nodeUrl(bad), NodeError, bad);
});

test("a node's answer is checked field by field", async (t) => {
  const answer = (status: number, body: string): void => { t.mock.method(globalThis, "fetch", async () => new Response(body, { status })); };
  const c = new NodeClient("https://node.example");
  answer(200, JSON.stringify({ network: "bhram-testnet-4", height: -4, peers: "9", epoch: 1.5, block_time_ms: 5 }));
  assert.deepEqual({ ...(await c.status()) }, { network: "bhram-testnet-4", genesis: null, version: null, height: null, blockTimeMs: 5, peers: null, epoch: null, health: null, message: null });
  answer(200, "<html>"); await assert.rejects(c.status(), (e: NodeError) => e.code === "UNREADABLE" && !e.answered);
  answer(503, '{"error":{"code":"BUSY","message":"x"}}'); await assert.rejects(c.supply(), (e: NodeError) => !e.answered, "a 503 decides nothing");
  answer(404, '{"error":{"code":"NOT_FOUND","message":"x"}}'); await assert.rejects(c.block(9), (e: NodeError) => e.answered);
  answer(200, JSON.stringify({ hash: "b".repeat(64), height: 8 })); await assert.rejects(c.block(9), /different block/);
  answer(200, JSON.stringify({ hash: "b".repeat(64) })); await assert.rejects(c.tx("a".repeat(64)), /different payment/);
});

test("text from a node loses control and direction characters", () => {
  const t = readTx({ hash: "a".repeat(64), kind: "transfer", state: "refused", reason: "no\u202Egnp.exe\u0000\n", amount_out: "12", inputs: [{ owner: "<img>", value: "x" }], outputs: [{ owner: mockAddress("x"), value: "5", lock: null }] });
  assert.equal(t?.reason, "nognp.exe");
  assert.deepEqual(t?.inputs, [{ owner: null, value: null, locked: false }]);
  assert.ok(isAddress(t?.outputs[0]?.owner));
  assert.equal(readTx({ hash: "nope" }), null);
  assert.equal(readTx({ hash: "a".repeat(64), kind: "__proto__" })?.kind, "other");
});

test("the fields read here exist in the node's generated types", (t) => {
  const file = process.env["BHRAM_RPC_TYPES"] ?? join(root, "../../crates/bhram-rpc/ts/index.ts");
  if (!existsSync(file)) { t.skip("crates/bhram-rpc is not merged into this branch yet"); return; }
  const types = readFileSync(file, "utf8"), used = [...read("src/lib/rpc.ts").matchAll(/\bo\["(\w+)"\]|\bi\["(\w+)"\]/g)].map((m) => m[1] ?? m[2]!);
  assert.ok(used.length > 25);
  for (const f of new Set(used)) assert.match(types, new RegExp(`\\b${f}: `), f);
});

test("the folded strip: one panel per payment, all the same length, the proof never grows", () => {
  const proof = (n: number, turned: boolean): string => { const f = fold(n, turned), d = f.shapes.find((s) => s.at["class"] === "proof")!.at["d"]!, v = [...d.matchAll(/-?[\d.]+/g)].map(Number); return `${(v[2]! - v[0]!).toFixed(0)} ${(v[5]! - v[3]!).toFixed(0)}`; };
  for (const n of [PAST.least, 16, 33, PAST.most]) for (const turned of [false, true]) {
    const f = fold(n, turned), panels = f.shapes.filter((s) => s.at["class"] === "face" || s.at["class"] === "back");
    assert.equal(panels.length, n);
    assert.ok(!JSON.stringify(f).includes("NaN"));
    const [x0, y0, w, height] = f.box.split(" ").map(Number) as [number, number, number, number];
    for (const p of f.shapes) for (const m of (p.at["d"] ?? "").matchAll(/(-?[\d.]+) (-?[\d.]+)/g)) { assert.ok(Number(m[1]) >= x0 && Number(m[1]) <= x0 + w, `${n} ${m[0]}`); assert.ok(Number(m[2]) >= y0 && Number(m[2]) <= y0 + height, `${n} ${m[0]}`); }
    assert.equal(proof(n, turned), proof(PAST.least, turned));
  }
});

test("the site describes the finished product, and is not published before it is", () => {
  for (const f of ["index.html", "how/index.html", "run/index.html", "limits/index.html", "terms/index.html"]) assert.doesNotMatch(read(f), /not yet|being built|test net|test coin|\bdemo\b|coming soon|no value/i, f);
  assert.deepEqual(openRows("| # | Item | Where | Status | Proof |\n|---|---|---|---|---|\n| 1 | A | x | built | |\n| 2 | B | x | checked | t |\n| 3 | C | x | open | |"), ["1 A (built)", "3 C (open)"]);
  assert.throws(() => openRows("nothing"));
});

test("no claim to be first, best or unbeatable", () => {
  for (const f of ["index.html", "how/index.html", "run/index.html", "limits/index.html"]) assert.doesNotMatch(read(f), /world.s (first|best)|first in the world|no competitor|unbeatable|better than|revolution|next.gen/i, f);
});

test("release file: a missing file is listed as to come, broken stops the build", () => {
  const base = { version: null, date: null, source: null, network: { id: "bhram-testnet-4", open: false, publicNodes: [] }, files: [] };
  const empty = parseRelease(base);
  assert.equal(downloadsHtml(empty).split("Listed here with its checksum on release").length - 1, 3);
  const file = { platform: "linux", name: "bhram_0.2.0_amd64.deb", url: "https://dl.example/bhram.deb", bytes: 12345678, sha256: "a".repeat(64), what: "Debian package" };
  const one = downloadsHtml(parseRelease({ ...base, version: "0.2.0", files: [file] }));
  assert.equal(one.split("Listed here with its checksum on release").length - 1, 2);
  assert.ok(one.includes("a".repeat(64)) && one.includes("not signed"));
  for (const bad of [{ sha256: "" }, { url: "http://dl.example/x" }, { url: "javascript:1" }, { name: '"><script>' }, { bytes: 0 }, { platform: "beos" }])
    assert.throws(() => parseRelease({ ...base, version: "0.2.0", files: [{ ...file, ...bad }] }), Error, JSON.stringify(bad));
  assert.throws(() => parseRelease({ ...base, files: [file] }), /without a version/);
});

test("content policy allows no inline code and no third party", () => {
  assert.ok(!/unsafe-inline|(?<!wasm-)unsafe-eval|\*(?!["';\s]|$)/.test(CSP_HEADER.replace(/127\.0\.0\.1:\*|localhost:\*/g, "")));
  assert.match(CSP_HEADER, /default-src 'none'/);
  assert.match(CSP_HEADER, /script-src 'self' 'wasm-unsafe-eval'/);
  assert.match(CSP_HEADER, /require-trusted-types-for 'script'/);
});

test("no code path turns text into markup or code", () => {
  for (const f of [...walk("src"), ...walk("parts")].filter((x) => /\.(ts|html)$/.test(x)))
    assert.ok(!/innerHTML|outerHTML|insertAdjacentHTML|document\.write|DOMParser|\beval\(|new Function|srcdoc/.test(read(f)), f);
});

test("the words on the site stay true", () => {
  const pages = ["index.html", "how/index.html", "run/index.html", "limits/index.html", "terms/index.html", "network/index.html", "wallet/index.html", ...walk("parts"), ...walk("src")];
  const all = pages.map(read).join("\n");
  for (const bad of [/unhackable|100% safe|guaranteed|risk.?free|bank.?grade|military/i, /fully private|anonymous cash|untraceable/i, /quantum.?proof|quantum.?safe cash/i, /trusted by|as seen in|\d[\d,.]*\+? (users|customers)/i, /to the moon|invest now|buy bhram/i, /coming soon/i])
    assert.ok(!bad.test(all), String(bad));
  assert.match(read("limits/index.html"), /Nobody independent has checked/);
  assert.match(read("index.html"), /makes no promise about price or profit/);
  assert.match(read("src/wallet/main.ts"), /You trust the site that sends you this page/);
});
