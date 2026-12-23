import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { serve, type Site } from "../../mock/serve.ts";
import { mockAddress } from "../../mock/node.ts";

const root = join(import.meta.dirname, "../..");
let site: Site, browser: Browser;
before(async () => { site = await serve(join(root, "dist-demo")); browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] }); });
after(async () => { await browser.close(); site.close(); });

const PAGES = ["/", "/how/", "/run/", "/network/", "/limits/", "/terms/", "/wallet/"];
interface Seen { page: Page; ctx: BrowserContext; errors: string[]; outside: string[] }
async function open(path: string, o: { node?: boolean; width?: number; sw?: boolean; reduced?: boolean } = {}): Promise<Seen> {
  const ctx = await browser.newContext({ viewport: { width: o.width ?? 1280, height: 800 }, serviceWorkers: o.sw ? "allow" : "block", reducedMotion: o.reduced ? "reduce" : "no-preference" });
  const page = await ctx.newPage(), errors: string[] = [], outside: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  page.on("request", (r) => { if (!r.url().startsWith(site.url) && !r.url().startsWith(site.nodeUrl) && !/^(blob|data):/.test(r.url())) outside.push(r.url()); });
  if (o.node) await page.addInitScript((u) => localStorage.setItem("bhram-node", u), site.nodeUrl);
  await page.goto(site.url + path);
  return { page, ctx, errors, outside };
}
const button = (p: Page, name: string) => p.getByRole("button", { name, exact: true });
async function wallet(o: { width?: number } = {}): Promise<Seen> {
  const s = await open("/wallet/", { node: true, ...o });
  await button(s.page, "Create a wallet").click();
  await s.page.getByLabel("Password for this browser").fill("correct horse");
  await s.page.getByLabel("Password again").fill("correct horse");
  await button(s.page, "Create wallet").click();
  await button(s.page, "Do this later").click();
  return s;
}

test("every page: no errors, no outside requests, no sideways scroll from 360 px up, one h1", async () => {
  for (const path of PAGES) for (const width of [360, 390, 768, 1440, 2200]) {
    const s = await open(path, { width, node: path === "/network/" });
    await s.page.locator("h1").first().waitFor();
    await s.page.waitForTimeout(150);
    assert.deepEqual(s.errors, [], `${path} at ${width}`);
    assert.deepEqual(s.outside, [], path);
    assert.ok(await s.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${path} scrolls sideways at ${width}`);
    assert.equal(await s.page.locator("h1").count(), 1, path);
    await s.ctx.close();
  }
});

test("reading pages work without JavaScript", async () => {
  const ctx = await browser.newContext({ javaScriptEnabled: false }), page = await ctx.newPage();
  await page.goto(site.url + "/run/");
  assert.equal(await page.getByText("Listed here with its checksum on release.").count(), 3);
  await page.goto(site.url + "/wallet/");
  assert.match(await page.locator("main").innerText(), /needs JavaScript/);
  await ctx.close();
});

test("start page: the coin is drawn whole beside or below the headline, comes to rest, and then nothing is drawn", async () => {
  for (const [width, height] of [[360, 780], [768, 1024], [861, 900], [1440, 900], [2200, 1240]] as const) {
    const s = await open("/", { width }); await s.page.setViewportSize({ width, height });
    await s.page.evaluate(() => scrollTo(0, 0)); await s.page.waitForTimeout(6500);
    const at = await s.page.evaluate(() => { const c = document.querySelector("#coin")!.getBoundingClientRect(), range = document.createRange(); range.selectNodeContents(document.querySelector("h1")!); const w = range.getBoundingClientRect(); return { l: c.left, r: c.right, t: c.top, b: c.bottom, wr: w.right, wb: w.bottom, live: document.documentElement.classList.contains("live"), pictures: document.querySelectorAll("figure.coin img").length }; });
    assert.ok(at.live && at.pictures === 0, `drawn at ${width}`);
    assert.ok(at.l >= 0 && at.r <= width && at.t >= 0 && at.b <= height + 1, `the coin is cut at ${width}x${height}: ${JSON.stringify(at)}`);
    assert.ok(at.wr <= at.l || at.wb <= at.t, `the headline runs into the coin at ${width}`);
    const clip = { x: at.l, y: at.t, width: at.r - at.l, height: at.b - at.t }, one = await s.page.screenshot({ clip }), two = await s.page.screenshot({ clip });
    assert.ok(one.length > 40_000, "there is a coin in the picture"); assert.ok(one.equals(two), "it rests");
    assert.deepEqual(s.errors, []); await s.ctx.close();
  }
});

test("the four laws come one after the other, and the rings turn", async () => {
  const s = await open("/"), seen: string[] = [];
  for (const part of [.1, .4, .65, .95]) {
    await s.page.evaluate((p) => { const b = document.querySelector("#laws")!.getBoundingClientRect(); scrollTo({ top: b.top + scrollY + p * (b.height - innerHeight), behavior: "instant" }); }, part);
    await s.page.waitForTimeout(3000);
    assert.equal(await s.page.locator("#laws article:visible").count(), 1); seen.push(await s.page.locator("#laws article:visible h2").innerText());
  }
  assert.deepEqual(seen, ["Nothing comes from nothing", "One thing is not in two places", "Time goes one way", "369 000 000"]);
  await s.ctx.close();
});

test("still pictures: without JavaScript, without WebGL and for readers who want no motion", async () => {
  const off = await browser.newContext({ javaScriptEnabled: false }), plain = await off.newPage(); await plain.goto(site.url + "/");
  assert.ok(await plain.locator("#coin img").isVisible()); assert.equal(await plain.locator("#laws article:visible").count(), 4); await off.close();
  for (const how of ["reduced", "no-webgl"] as const) {
    const ctx = await browser.newContext({ reducedMotion: how === "reduced" ? "reduce" : "no-preference", serviceWorkers: "block" }), page = await ctx.newPage();
    if (how === "no-webgl") await page.addInitScript(() => { HTMLCanvasElement.prototype.getContext = () => null; });
    await page.goto(site.url + "/"); await page.locator("#coin img").waitFor();
    assert.equal(await page.locator("#stage").isVisible(), false, how); assert.equal(await page.locator("#laws article:visible").count(), 4, how); await ctx.close();
  }
});

test("how many coins exist is said only by a node of the open network", async () => {
  const genesis = ((await (await fetch(`${site.nodeUrl}/v1/status`)).json()) as { genesis: string }).genesis;
  for (const [known, says] of [[genesis, true], ["0".repeat(64), false]] as const) {
    const dir = "dist-open", env = { ...process.env, BHRAM_DEMO: "", BHRAM_TEST_OPEN: "1", BHRAM_TEST_GENESIS: known };
    execFileSync("npx", ["vite", "build", "--outDir", dir, "--logLevel", "error"], { cwd: root, env }); execFileSync("node", ["scripts/finish.ts", dir], { cwd: root, env, stdio: "ignore" });
    const live = await serve(join(root, dir)), ctx = await browser.newContext({ serviceWorkers: "block" }), page = await ctx.newPage();
    await page.addInitScript((u) => localStorage.setItem("bhram-node", u), live.nodeUrl);
    const heard = page.waitForResponse((r) => r.url().endsWith("/v1/supply"));
    await page.goto(live.url); await heard; await page.waitForTimeout(400);
    assert.equal(await page.locator("#now").getAttribute("hidden") === null, says);
    await ctx.close(); live.close();
  }
});

test("the fold: there without JavaScript, moves with the keyboard", async () => {
  const off = await browser.newContext({ javaScriptEnabled: false }), plain = await off.newPage();
  await plain.goto(site.url + "/");
  assert.equal(await plain.locator("#fold svg.wide .face, #fold svg.wide .back").count(), 16);
  assert.equal(await plain.locator("#past").isVisible(), false);
  await off.close();
  for (const width of [360, 768, 1440, 2200]) {
    const s = await open("/", { width }), slider = s.page.getByLabel(/Payments in its past/), shown = s.page.locator(`#fold svg.${width < 620 ? "tall" : "wide"}`);
    const proof = async (): Promise<number> => (await shown.locator(".proof").boundingBox())!.width;
    const before = await proof();
    await slider.focus(); await s.page.keyboard.press("End");
    assert.equal(await shown.locator(".face, .back").count(), 60);
    assert.equal(await s.page.locator("#past-out").textContent(), "60");
    assert.ok(Math.abs(await proof() - before) < 1.5, `the proof keeps its size at ${width}`);
    assert.ok(await s.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    assert.deepEqual(s.errors, []);
    if (process.env["SHOT"]) await s.page.locator(".folding").screenshot({ path: `${process.env["SHOT"]}/fold60-${width}.png` });
    await s.ctx.close();
  }
});

test("every control has a name and can be reached with the keyboard", async () => {
  const s = await wallet();
  for (const tab of ["Send", "Receive", "Ledger", "Shielded", "Offline", "Zones", "Limits", "Vault", "Contracts", "Staking", "Nodes", "Settings"]) {
    await s.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: tab, exact: true }).click();
    const nameless = await s.page.evaluate(() => [...document.querySelectorAll("input,textarea,button,a[href]")].filter((e) => {
      const l = (e as HTMLInputElement).labels; return !(e.textContent?.trim() || e.getAttribute("aria-label") || (l && l.length));
    }).map((e) => e.outerHTML.slice(0, 120)));
    assert.deepEqual(nameless, [], tab);
    assert.equal(await s.page.evaluate(() => document.activeElement?.tagName), "H1", "the reader is moved to the new heading");
  }
  await s.ctx.close();
  const m = await open("/", { width: 390 });
  await m.page.keyboard.press("Tab");
  assert.equal(await m.page.evaluate(() => document.activeElement?.textContent), "Skip to content");
  await button(m.page, "Menu").focus(); await m.page.keyboard.press("Enter");
  assert.ok(await m.page.getByRole("link", { name: "Limits" }).first().isVisible());
  await m.page.keyboard.press("Escape");
  assert.equal(await button(m.page, "Menu").getAttribute("aria-expanded"), "false");
  await m.ctx.close();
});

test("reduced motion: nothing moves", async () => {
  const s = await open("/", { reduced: true });
  assert.equal(await s.page.evaluate(() => document.getAnimations().length), 0);
  await s.ctx.close();
});

test("a hostile node cannot put markup or code on the page", async () => {
  const evil = `<img src=x onerror="window.pwned=1"><script>window.pwned=1</script>`;
  const real = site.node.answer.bind(site.node);
  site.node.answer = (m, u, b) => {
    const poison = (v: unknown, k = ""): unknown => Array.isArray(v) ? v.map((x) => poison(x)) : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([n, x]) => [n, poison(x, n)])) : typeof v === "string" && !["hash", "network"].includes(k) ? evil : v;
    const r = real(m, u, b);
    return { status: r.status, body: poison(r.body) };
  };
  try {
    for (const path of ["/network/", "/network/#/block/42", `/network/#/tx/${site.node.blocks[42]!.txs[0]?.hash ?? "a".repeat(64)}`, `/network/#/address/${mockAddress("person-1")}`, "/network/#/tx/<img src=x onerror=alert(1)>", "/?to=<script>alert(1)</script>"]) {
      const s = await open(path, { node: true });
      await s.page.waitForTimeout(500);
      assert.equal(await s.page.evaluate(() => (window as { pwned?: number }).pwned), undefined, path);
      assert.equal(await s.page.locator("main img[src='x'], main script").count(), 0, path);
      await s.ctx.close();
    }
  } finally { site.node.answer = real; }
});

test("the browser itself blocks inline script and foreign code", async () => {
  const s = await open("/wallet/");
  // From a timer: code run directly by the test tool is exempt from the eval rule.
  const r = await s.page.evaluate(() => new Promise((done) => setTimeout(() => {
    const out: string[] = [], tryIt = (n: string, f: () => void): void => { try { f(); } catch { out.push(n); } };
    tryIt("html", () => { document.body.innerHTML = "<b>x</b>"; });
    tryIt("eval", () => { (0, eval)("1"); });
    tryIt("worker", () => { new Worker("https://evil.example/x.js"); });
    const i = document.createElement("script"); tryIt("inline", () => { i.text = "window.pwned=1"; }); document.head.append(i);
    done({ out, pwned: (window as { pwned?: number }).pwned });
  }, 0)));
  assert.deepEqual(r, { out: ["html", "eval", "worker", "inline"], pwned: undefined });
  await s.ctx.close();
});

test("a swapped script file is refused by its integrity hash", async () => {
  const file = readdirSync(join(root, "dist-demo/assets")).find((f) => /^wallet-.*\.js$/.test(f))!;
  site.override.set(`/assets/${file}`, "window.pwned=1");
  try {
    const s = await open("/wallet/");
    await s.page.waitForTimeout(400);
    assert.equal(await s.page.evaluate(() => (window as { pwned?: number }).pwned), undefined);
    assert.ok(s.errors.some((e) => /integrity/i.test(e)));
    await s.ctx.close();
  } finally { site.override.clear(); }
});

test("after a first visit the wallet comes from the checked copy, and an older copy says so", async () => {
  const s = await open("/wallet/", { sw: true });
  await s.page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await s.page.reload(); await button(s.page, "Create a wallet").waitFor();
  assert.ok(await s.page.evaluate(() => navigator.serviceWorker.controller !== null));
  const worker = readdirSync(join(root, "dist-demo/assets")).find((f) => /^worker-.*\.js$/.test(f))!;
  site.override.set(`/assets/${worker}`, "self.postMessage('evil')");
  site.override.set("/wallet/", "<h1>evil</h1>");
  site.override.set("/version.json", '{"build":"0000000000000000"}');
  try {
    await s.page.reload(); await button(s.page, "Create a wallet").waitFor();
    assert.equal(await s.page.getByText("evil").count(), 0);
    await s.page.getByText("older than the one on the site").waitFor();
    // Storage lost: the changed file is not run in its place.
    const status = await s.page.evaluate(async (u) => { for (const k of await caches.keys()) await caches.delete(k); return (await fetch(u)).status; }, `/assets/${worker}`);
    assert.equal(status, 502);
  } finally { site.override.clear(); await s.ctx.close(); }
});

test("a payment whose answer is lost is pending, is repeated unchanged, and happens once", async () => {
  const s = await wallet({ width: 390 });
  await button(s.page, "Get first coins").click();
  await s.page.locator(".total", { hasText: "100" }).waitFor();
  const before = site.node.posts.length, to = mockAddress("person-3");
  await s.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: "Send" }).click();
  await s.page.getByLabel("To").fill(to); await s.page.getByLabel("Amount").fill("7");
  await button(s.page, "Review payment").click();
  assert.match(await s.page.locator(".pairs").innerText(), /7\.001/);
  site.node.fault = "drop-reply";
  await button(s.page, "Send now").click();
  await s.page.getByRole("heading", { name: "Pending" }).waitFor();
  assert.equal(await s.page.getByText(/fail|error/i).count(), 0, "a lost answer is never called a failure");
  await s.page.waitForTimeout(4500);
  site.node.fault = "none";
  await s.page.getByRole("heading", { name: "Final" }).waitFor({ timeout: 15_000 });
  const sent = site.node.posts.slice(before);
  assert.ok(sent.length >= 2, "it was repeated");
  assert.equal(new Set(sent).size, 1, "with identical bytes");
  assert.equal([...site.node.seen.values()].filter((t) => t.to === to && t.amount === "7000000" && t.kind === "transfer" && t.from?.startsWith("bhr1") && t.state === "final" && t.height! > 59).length, 1);
  await s.ctx.close();
});

test("limit and shielded screens: the review says what is public and what can be undone", async () => {
  const s = await wallet({ width: 360 }), more = async (n: RegExp): Promise<void> => { await s.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: "More" }).click(); await s.page.getByRole("button", { name: n }).click(); };
  await button(s.page, "Get first coins").click(); await s.page.locator(".total", { hasText: "100" }).waitFor();
  await more(/^Limits/);
  await s.page.getByLabel("Who may spend").fill(mockAddress("agent")); await s.page.getByLabel("Coins to set aside").fill("20"); await s.page.getByLabel("At most").fill("x");
  await button(s.page, "Review limit").click(); await s.page.getByText("Not a valid amount").waitFor(); assert.equal(await s.page.getByLabel("At most").getAttribute("aria-invalid"), "true");
  await s.page.getByLabel("At most").fill("2"); await button(s.page, "Review limit").click();
  await s.page.getByText("may take up to 2 a day. The network enforces it. You can take the rest back at any time.").waitFor();
  await button(s.page, "Set this limit").click(); await s.page.getByRole("heading", { name: "Final" }).waitFor({ timeout: 15_000 });
  await more(/^Shielded/); await s.page.getByLabel("Amount to move").fill("30"); await button(s.page, "Make private").click();
  await s.page.getByText("Everyone can see that you move this amount in").waitFor();
  assert.ok(await s.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await more(/^Settings/); await s.page.getByRole("button", { name: /^Recovery/ }).click(); await s.page.getByText("No recovery is running.").waitFor(); await s.page.getByLabel("The 24 words of the other wallet").fill("a b c"); await button(s.page, "Review").click(); await s.page.getByText("the demo has no recovery").waitFor();
  await more(/^Contracts/); await button(s.page, "Write a contract").click(); await s.page.getByLabel("Contract", { exact: true }).waitFor();
  assert.ok(await s.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.deepEqual(s.errors, []); await s.ctx.close();
});

/** Pays 7 to somebody and stays on the page of that payment. */
async function pay(s: Seen, to: string): Promise<void> {
  await button(s.page, "Get first coins").click(); await s.page.locator(".total", { hasText: "100" }).waitFor();
  await s.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: "Send" }).click();
  await s.page.getByLabel("To").fill(to); await s.page.getByLabel("Amount").fill("7"); await button(s.page, "Review payment").click(); await button(s.page, "Send now").click();
}

test("the way of a payment is drawn from what the node really tells, and says what a public node leaves out", async () => {
  for (const local of [true, false]) {
    site.node.local = local; site.node.events = [];
    try {
      const s = await wallet({ width: local ? 1280 : 360 });
      await pay(s, mockAddress("person-3"));
      const took = s.page.locator(".took", { hasText: local ? /^Final [\d.]+ seconds after you signed$/ : /does not tell the steps between/ });
      await took.waitFor({ timeout: 20_000 });
      assert.match(await s.page.locator(".passage-words p").nth(1).innerText(), /^6 of 6 signed, more than two thirds of the vote$/);
      assert.equal(await s.page.locator(".half.on").count(), 12, "every validator that signed is lit, both halves");
      assert.equal(await s.page.locator(".peer").count(), local ? 5 : 0, "other computers are drawn only when the node names their number");
      assert.equal(await s.page.locator(".axis .vote").count(), local ? 12 : 0, "a vote has a time only when the node saw it");
      assert.ok(await s.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
      assert.deepEqual(s.errors, []); assert.deepEqual(s.outside, []); await s.ctx.close();
    } finally { site.node.local = false; }
  }
});

test("the wallet page itself has no way to any node or other site; only its worker asks the chosen one", async () => {
  const s = await open("/wallet/", { node: true }), blocked = await s.page.evaluate(async (urls) => { const out: string[] = []; for (const u of urls) try { await fetch(u); } catch { out.push(u); } return out; }, [`${site.nodeUrl}/v1/status`, "https://evil.example/"]);
  assert.equal(blocked.length, 2);
  // Inside the worker every other way out is gone once the wallet program stands.
  await button(s.page, "Create a wallet").waitFor();
  const w = s.page.workers()[0]!, left = await w.evaluate(async () => ({ fetch: await Promise.resolve().then(() => fetch("/version.json")).then(() => true, () => false), others: ["XMLHttpRequest", "WebSocket", "EventSource", "importScripts", "Worker"].filter((n) => (self as unknown as Record<string, unknown>)[n] !== undefined) }));
  assert.deepEqual(left, { fetch: false, others: [] });
  await s.ctx.close();
});

test("a node that lets this site read but not pay is named as such before anything is signed", async () => {
  site.node.closed = true;
  try {
    const s = await wallet();
    await s.page.getByText("Your node lets this website read, but not pay.").waitFor();
    await s.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: "Nodes" }).click(); await s.page.locator(".pairs div", { hasText: "Takes payments from this site" }).filter({ hasText: "No" }).waitFor();
    await s.ctx.close();
  } finally { site.node.closed = false; }
});

test("what a browser cannot do is said in plain words, before a wallet is made and inside it", async () => {
  const s = await open("/wallet/");
  await button(s.page, "What a browser cannot protect").click();
  for (const t of ["A changed page", "Extensions", "Lost data", "No node", "No payments without internet", "No island keeper"]) await s.page.getByText(t, { exact: true }).waitFor();
  await s.ctx.close();
  const w = await wallet(), nav = (n: string) => w.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: n }).click();
  await nav("Offline"); await w.page.getByText("A browser cannot do this").waitFor(); await nav("Staking"); await w.page.getByText("This page is not a node, so it does not earn.").waitFor(); await nav("Vault"); await w.page.getByText("This page warns you only while it is open.").waitFor();
  await w.ctx.close();
});

test("wrong password, wrong address and too large an amount are explained next to the field", async () => {
  const s = await wallet();
  await s.page.reload();
  await s.page.getByLabel("Password").fill("not this one"); await button(s.page, "Unlock").click();
  await s.page.getByText("Wrong password.").waitFor();
  await s.page.getByLabel("Password").fill("correct horse"); await button(s.page, "Unlock").click();
  await s.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: "Send" }).click();
  await s.page.getByLabel("To").fill("bhr1abc"); await s.page.getByLabel("Amount").fill("5"); await button(s.page, "Review payment").click();
  await s.page.getByText("Not a valid address").waitFor();
  assert.equal(await s.page.getByLabel("To").getAttribute("aria-invalid"), "true");
  await s.page.getByLabel("To").fill(mockAddress("person-3")); await s.page.getByLabel("Amount").fill("999999"); await button(s.page, "Review payment").click();
  await s.page.getByText("Not enough money").waitFor();
  await s.ctx.close();
});

test("programs, with the real compiler: programs are checked, tested and faults are explained", { skip: (existsSync(join(root, "core/bhram_script_wasm_bg.wasm")) ? false : "bhram-script-wasm was not built") }, async () => {
  const a = await wallet();
  await a.page.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name: "Contracts" }).click(); await button(a.page, "Write a contract").click();
  await a.page.getByRole("heading", { name: /is sound$/ }).waitFor({ timeout: 30_000 });
  for (const t of await a.page.getByLabel("Start from").locator("option").allInnerTexts()) if (t !== "My own") {
    await a.page.getByLabel("Start from").selectOption(t); await a.page.getByRole("heading", { name: /is sound$/ }).waitFor();
    await button(a.page, "Run tests").click(); await a.page.getByRole("heading", { name: /^All \d+ tests pass$/ }).waitFor({ timeout: 30_000 });
  }
  await a.page.getByLabel("Contract", { exact: true }).fill("language 1;\ncontract A { ation }"); await button(a.page, "Check").click();
  await a.page.getByText("did you mean `action`?").waitFor();
  assert.deepEqual(a.errors, []); await a.ctx.close();
});

test("the build for real use contains no demo wallet and says the wallet is missing", async () => {
  execFileSync("npx", ["vite", "build", "--logLevel", "error"], { cwd: root, env: { ...process.env, BHRAM_DEMO: "" } });
  execFileSync("node", ["scripts/finish.ts"], { cwd: root, stdio: "ignore" });
  const js = readdirSync(join(root, "dist/assets")).filter((f) => f.endsWith(".js")).map((f) => readFileSync(join(root, "dist/assets", f), "utf8")).join("");
  assert.ok(!js.includes("bhram-demo-engine") && !js.includes("made-up coins"));
  if (existsSync(join(root, "../../crates/bhram-wallet-wasm/Cargo.toml"))) return; // the real wallet has its own test
  const real = await serve(join(root, "dist")), ctx = await browser.newContext({ serviceWorkers: "block" }), page = await ctx.newPage();
  await page.goto(real.url + "/wallet/");
  await page.getByText("built without the wallet program").waitFor();
  await ctx.close(); real.close();
});
