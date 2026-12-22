// The page with the real Rust wallet, paying through the real ledger.
// Needs scripts/core.sh and the devnet:
//   cargo build -j 1 --manifest-path devnet/Cargo.toml
//   BHRAM_DEVNET=<path to bhram-web-devnet> node --test tests/browser/real.test.ts
import assert from "node:assert/strict";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { serve, type Site } from "../../mock/serve.ts";

const root = join(import.meta.dirname, "../.."), bin = process.env["BHRAM_DEVNET"];
const skip = !bin ? "BHRAM_DEVNET is not set" : !existsSync(join(root, "core/bhram_wallet_bg.wasm")) ? "scripts/core.sh was not run" : false;
let site: Site, browser: Browser, dev: ChildProcess, node = "";
before(async () => {
  if (skip) return;
  dev = spawn(bin!, { stdio: ["ignore", "pipe", "inherit"] });
  const line = await new Promise<string>((ok, no) => { dev.stdout!.once("data", (b: Buffer) => ok(b.toString())); dev.once("error", no); dev.once("exit", () => no(new Error("devnet stopped"))); });
  const [genesis, port] = line.trim().split(" ");
  node = `http://127.0.0.1:${port}`;
  const env = { ...process.env, BHRAM_TEST_GENESIS: genesis!, BHRAM_DEMO: "" };
  execFileSync("npx", ["vite", "build", "--outDir", "dist-real", "--logLevel", "error"], { cwd: root, env });
  execFileSync("node", ["scripts/finish.ts", "dist-real"], { cwd: root, env });
  site = await serve(join(root, "dist-real")); browser = await chromium.launch();
});
after(async () => { await browser?.close(); site?.close(); dev?.kill(); });

const PASSWORD = "river lamp tuesday";
const button = (p: Page, name: string) => p.getByRole("button", { name, exact: true });
const tab = (p: Page, name: string) => p.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name }).click();
const total = (p: Page, text: string) => p.locator(".total", { hasText: text }).waitFor({ timeout: 40_000 });
/** Waits for a final payment; if it does not come, says what the page shows. */
const final = (p: Page): Promise<void> => p.getByRole("heading", { name: "Final" }).waitFor({ timeout: 60_000 }).catch(async () => { const shows = await p.locator("main").innerText(); await tab(p, "Wallet"); throw new Error(`not final: ${shows}\n${await p.locator(".say-node").innerText()}`); });
const devnet = async (path: string, body?: unknown): Promise<unknown> => (await fetch(node + path, body === undefined ? {} : { method: "POST", body: JSON.stringify(body) })).json();
async function open(): Promise<{ ctx: BrowserContext; page: Page; errors: string[] }> {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, serviceWorkers: "block", acceptDownloads: true }), page = await ctx.newPage(), errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => { if (m.type() === "error" && !/ERR_EMPTY_RESPONSE/.test(m.text())) { errors.push(m.text()); console.log(m.text()); } });
  page.on("worker", (w) => w.on("console", (m) => console.log("worker:", m.text())));
  await page.addInitScript((u) => localStorage.setItem("bhram-node", u), node);
  await page.goto(`${site.url}/wallet/`);
  return { ctx, page, errors };
}
async function create(): Promise<{ ctx: BrowserContext; page: Page; errors: string[]; words: string; address: string }> {
  const s = await open();
  await button(s.page, "Create a wallet").click();
  await s.page.getByLabel("Password for this browser").fill(PASSWORD); await s.page.getByLabel("Password again").fill(PASSWORD);
  await button(s.page, "Create wallet").click();
  await s.page.locator(".words li").first().waitFor({ timeout: 30_000 });
  const words = (await s.page.locator(".words li").evaluateAll((l) => l.map((x) => x.lastChild!.textContent))).join(" ");
  await button(s.page, "Do this later").click();
  await tab(s.page, "Receive");
  const address = (await s.page.locator(".give .addr").innerText()).replace(/\s/g, "");
  await tab(s.page, "Wallet");
  return { ...s, words, address };
}

test("real wallet: faucet, payment with lost answers, receive, restart, restore, backup", { skip }, async () => {
  const a = await create(), b = await create();
  assert.equal(a.words.split(" ").length, 24); assert.match(a.address, /^bhr1[a-z0-9]{59}$/); assert.notEqual(a.address, b.address);

  await button(a.page, "Get coins").click(); await total(a.page, "100");
  const before = ((await devnet("/test/posts")) as string[]).length;
  await tab(a.page, "Send"); await a.page.getByLabel("To").fill(b.address); await a.page.getByLabel("Amount").fill("7");
  await button(a.page, "Review payment").click();
  await a.page.locator(".pairs", { hasText: "7.001" }).waitFor();
  await devnet("/test/drop", { count: 2 });
  await button(a.page, "Send now").click();
  await a.page.getByRole("heading", { name: "Pending" }).waitFor();
  await final(a.page);
  const posts = ((await devnet("/test/posts")) as string[]).slice(before);
  assert.ok(posts.length >= 1); assert.equal(new Set(posts).size, 1, "every repeat had identical bytes");
  await total(b.page, "7");
  assert.equal(await devnet(`/test/notes/${a.address}`), "92999000"); assert.equal(await devnet(`/test/notes/${b.address}`), "7000000");

  // The change that came back is not shown as money sent.
  await tab(a.page, "Wallet"); await a.page.locator(".rows li", { hasText: "Sent" }).filter({ hasText: "−7" }).waitFor();
  await b.page.locator(".rows li", { hasText: "Received" }).filter({ hasText: "+7" }).waitFor();

  // Nothing readable is stored.
  const stored = await a.page.evaluate(() => new Promise<string>((ok) => { const r = indexedDB.open("bhram-wallet"); r.onsuccess = () => { const q = r.result.transaction("files").objectStore("files").getAll(); q.onsuccess = () => ok(q.result.map((x: Uint8Array) => new TextDecoder().decode(x)).join("\n")); }; }));
  for (const secret of [a.words, a.words.split(" ").slice(0, 2).join(" "), PASSWORD, b.address]) assert.ok(!stored.includes(secret));
  assert.match(stored, /argon2id/i);

  // Closed and opened again: locked, the wrong password fails, the balance is still there.
  await a.page.reload();
  await a.page.getByLabel("Password").fill("not the password"); await button(a.page, "Unlock").click(); await a.page.getByText("Wrong password.").waitFor({ timeout: 20_000 });
  await a.page.getByLabel("Password").fill(PASSWORD); await button(a.page, "Unlock").click(); await total(a.page, "92.999");

  // Same words in another browser: same coins.
  const c = await open();
  await button(c.page, "I have 24 words").click();
  await c.page.getByLabel("Your 24 words").fill(a.words); await c.page.getByLabel("Password for this browser").fill("another password"); await c.page.getByLabel("Password again").fill("another password");
  await button(c.page, "Restore wallet").click(); await total(c.page, "92.999");

  // Encrypted backup into a third browser.
  await tab(a.page, "More"); await a.page.getByRole("button", { name: /Save a backup file/ }).click();
  await a.page.getByLabel("Wallet password").fill(PASSWORD); await a.page.getByLabel("Password for the backup file").fill("backup password"); await a.page.getByLabel("Backup password again").fill("backup password");
  const [file] = await Promise.all([a.page.waitForEvent("download"), button(a.page, "Save file").click()]);
  const d = await open();
  await button(d.page, "Open a backup file").click();
  await d.page.getByLabel("Backup file").setInputFiles(await file.path());
  await d.page.getByLabel("Password of the backup").fill("backup password"); await d.page.getByLabel("Password for this browser").fill("third password"); await d.page.getByLabel("Password again").fill("third password");
  await button(d.page, "Open backup").click(); await total(d.page, "92.999");

  // A budget: B takes one period's share, the ledger refuses more, A takes the rest back.
  const budgets = async (p: Page): Promise<void> => { await tab(p, "More"); await p.getByRole("button", { name: /^Budgets/ }).click(); };
  await button(a.page, "Done").click(); await budgets(a.page);
  await a.page.getByLabel("Who may spend").fill(b.address); await a.page.getByLabel("Coins to set aside").fill("10"); await a.page.getByLabel("At most").fill("2");
  await button(a.page, "Review budget").click(); await button(a.page, "Set this budget").click(); await final(a.page);
  await budgets(b.page); await b.page.getByLabel("Whose budget").fill(a.address); await button(b.page, "Look for budgets").click();
  await button(b.page, "Take it").click(); await button(b.page, "Take them").click(); await final(b.page);
  assert.equal(await devnet(`/test/notes/${b.address}`), "8999000", "2 taken, less the fee");
  await budgets(b.page); await b.page.getByText("0 free now").waitFor({ timeout: 20_000 }); assert.equal(await button(b.page, "Take it").count(), 0);
  await budgets(a.page); await a.page.getByText("8 left").waitFor({ timeout: 40_000 }); await button(a.page, "Take back").click(); await button(a.page, "Take them").click(); await final(a.page);
  assert.equal(await devnet(`/test/notes/${a.address}`), "90997000");

  // Private: A moves 30 in and pays B 12; the network never sees the 12.
  const open2 = async (p: Page, n: RegExp): Promise<void> => { await tab(p, "More"); await p.getByRole("button", { name: n }).click(); };
  await b.page.evaluate(() => { navigator.clipboard.writeText = async (t: string) => { (window as unknown as { copied: string }).copied = t; }; });
  await tab(b.page, "Receive"); await button(b.page, "Copy private address").click();
  const hidden = await b.page.evaluate(() => (window as unknown as { copied: string }).copied); assert.match(hidden, /^bhrp1[a-z0-9]{2000,}$/);
  await open2(a.page, /^Private coins/); await a.page.getByLabel("Amount to move").fill("30"); await button(a.page, "Make private").click(); await button(a.page, "Make private").click(); await final(a.page);
  await open2(a.page, /^Private coins/); await total(a.page, "30");
  await a.page.getByLabel("To").fill(b.address); await a.page.getByLabel("Amount to send").fill("12"); await button(a.page, "Review payment").click(); await a.page.getByText("This is a public address.").waitFor();
  await a.page.getByLabel("To").fill(hidden); await button(a.page, "Review payment").click(); await a.page.getByText("Nobody but the two of you").waitFor();
  const seen = ((await devnet("/test/posts")) as string[]).length;
  await button(a.page, "Send privately").click(); await a.page.getByRole("heading", { name: /Pending|Final/ }).waitFor({ timeout: 180_000 }); await final(a.page);
  const raw = ((await devnet("/test/posts")) as string[]).slice(seen).join(""), twelve = "001bb70000000000";
  assert.ok(raw.length > 1000 && !raw.includes(twelve), "12 coins are nowhere in what was sent");
  await open2(b.page, /^Private coins/); await total(b.page, "12");
  await tab(b.page, "Wallet"); await b.page.locator(".rows li", { hasText: "Received privately" }).filter({ hasText: "+12" }).waitFor();

  // Split backup: two of three parts in another browser.
  await tab(a.page, "More"); await a.page.getByRole("button", { name: /^Split backup/ }).click(); await a.page.getByLabel("Password").fill(PASSWORD); await button(a.page, "Continue").click();
  await a.page.locator(".share").nth(2).waitFor({ timeout: 20_000 }); const parts = await a.page.locator(".share").allInnerTexts();
  const e = await open(); await button(e.page, "I have a split backup").click();
  await e.page.getByLabel("The parts").fill(`${parts[2]}\n${parts[0]}`); await e.page.getByLabel("Password for this browser").fill("fifth password"); await e.page.getByLabel("Password again").fill("fifth password");
  await button(e.page, "Restore wallet").click(); await tab(e.page, "Receive"); assert.equal((await e.page.locator(".give .addr").first().innerText()).replace(/\s/g, ""), a.address);
  await e.ctx.close();

  for (const s of [a, b, c, d]) { assert.deepEqual(s.errors, []); await s.ctx.close(); }
});

test("real wallet: a changed core is not run", { skip }, async () => {
  const name = readdirSync(join(root, "dist-real/assets")).find((f) => f.endsWith(".wasm"))!;
  const bytes = readFileSync(join(root, "dist-real/assets", name)); bytes[bytes.length - 1]! ^= 1;
  const ctx = await browser.newContext({ serviceWorkers: "block" }), page = await ctx.newPage(), said: string[] = [];
  page.on("console", (m) => said.push(m.text()));
  await ctx.route(`**/${name}`, (r) => r.fulfill({ body: bytes, contentType: "application/wasm" }));
  await page.goto(`${site.url}/wallet/`);
  await page.waitForTimeout(3000);
  assert.equal(await button(page, "Create a wallet").count(), 0);
  assert.ok((await page.locator("main").innerText()).length > 20, "the page says something");
  await ctx.close();
});

test("real compiler: programs are checked, tested and faults are explained", { skip: skip || (existsSync(join(root, "core/bhram_script_wasm_bg.wasm")) ? false : "bhram-script-wasm was not built") }, async () => {
  const a = await create();
  await tab(a.page, "More"); await a.page.getByRole("button", { name: /^Programs/ }).click();
  await a.page.getByRole("heading", { name: /is sound$/ }).waitFor({ timeout: 30_000 });
  for (const t of await a.page.getByLabel("Start from").locator("option").allInnerTexts()) if (t !== "My own") {
    await a.page.getByLabel("Start from").selectOption(t); await a.page.getByRole("heading", { name: /is sound$/ }).waitFor();
    await button(a.page, "Run tests").click(); await a.page.getByRole("heading", { name: /^All \d+ tests pass$/ }).waitFor({ timeout: 30_000 });
  }
  await a.page.getByLabel("Program", { exact: true }).fill("language 1;\ncontract A { ation }"); await button(a.page, "Check").click();
  await a.page.getByText("did you mean `action`?").waitFor();
  assert.deepEqual(a.errors, []); await a.ctx.close();
});
