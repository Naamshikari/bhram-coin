// The page with the real Rust wallet and no node behind it: what it must do by
// itself. Needs only scripts/core.sh. With a ledger: real.test.ts.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { chromium, type Browser, type Page } from "playwright";
import { serve, type Site } from "../../mock/serve.ts";

const root = join(import.meta.dirname, "../.."), skip = existsSync(join(root, "core/bhram_wallet_bg.wasm")) ? false : "scripts/core.sh was not run";
let site: Site, browser: Browser;
before(async () => {
  if (skip) return;
  const env = { ...process.env, BHRAM_DEMO: "", BHRAM_TEST_GENESIS: "a".repeat(64) };
  execFileSync("npx", ["vite", "build", "--outDir", "dist-core", "--logLevel", "error"], { cwd: root, env });
  execFileSync("node", ["scripts/finish.ts", "dist-core"], { cwd: root, env, stdio: "ignore" });
  site = await serve(join(root, "dist-core")); browser = await chromium.launch();
});
after(async () => { await browser?.close(); site?.close(); });
const button = (p: Page, name: string) => p.getByRole("button", { name, exact: true });
const nav = (p: Page, name: string) => p.getByRole("navigation", { name: "Wallet" }).getByRole("button", { name, exact: true }).click();
const PASSWORD = "river lamp tuesday";

test("real core: a wallet is made, nothing readable is stored, every part opens, the words bring it back", { skip, timeout: 240_000 }, async () => {
  const open = async (): Promise<{ page: Page; errors: string[]; outside: string[] }> => {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 860 }, serviceWorkers: "block" }), page = await ctx.newPage(), errors: string[] = [], outside: string[] = [];
    page.setDefaultTimeout(60_000);
    page.on("pageerror", (e) => errors.push(e.message)); page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
    page.on("request", (r) => { if (!r.url().startsWith(site.url)) outside.push(r.url()); });
    await page.goto(`${site.url}/wallet/`);
    return { page, errors, outside };
  };
  const a = await open();
  await button(a.page, "Create a wallet").click(); await a.page.getByLabel("Password for this browser").fill(PASSWORD); await a.page.getByLabel("Password again").fill(PASSWORD); await button(a.page, "Create wallet").click();
  await a.page.locator(".words li").first().waitFor();
  const words = (await a.page.locator(".words li").evaluateAll((l) => l.map((x) => x.lastChild!.textContent))).join(" ");
  assert.equal(words.split(" ").length, 24);
  await button(a.page, "Do this later").click();
  await nav(a.page, "Receive"); await a.page.locator(".qr svg").waitFor();
  const address = (await a.page.locator(".give .addr").getAttribute("aria-label"))!; assert.match(address, /^bhr1[a-z0-9]{59}$/);
  const stored = await a.page.evaluate(() => new Promise<string>((ok) => { const r = indexedDB.open("bhram-wallet"); r.onsuccess = () => { const q = r.result.transaction("files").objectStore("files").getAll(); q.onsuccess = () => ok(q.result.map((x: Uint8Array) => new TextDecoder().decode(x)).join("\n") + JSON.stringify({ ...localStorage })); }; }));
  for (const [what, secret] of [["words", words], ["two words", words.split(" ").slice(0, 2).join(" ")], ["password", PASSWORD]] as const) assert.ok(!stored.includes(secret), `${what} readable in: ${stored.slice(Math.max(0, stored.indexOf(secret) - 120), stored.indexOf(secret))}`);
  // The label of the file is readable by design (bhram-wallet/src/vault.rs), and the page says so.
  assert.equal(stored.split(address).length - 1, 1, "the own address stands only in the label");
  assert.match(stored, /argon2id/i);
  for (const part of ["Core", "Send", "Ledger", "Shielded", "Offline", "Zones", "Limits", "Vault", "Contracts", "Staking", "Nodes", "Settings"]) { await nav(a.page, part); await a.page.getByRole("heading", { level: 1, name: part }).waitFor(); }
  await nav(a.page, "Send"); await a.page.getByLabel("To").fill(address); await a.page.getByLabel("Amount").fill("5"); await button(a.page, "Review payment").click(); await a.page.locator(".note-bad", { hasText: /\w/ }).first().waitFor();
  await nav(a.page, "Vault"); await button(a.page, "Sign with this key").click(); await a.page.getByLabel("Text from the other device").fill("nonsense"); await button(a.page, "Look at it").click(); await a.page.locator(".note-bad", { hasText: /\w/ }).first().waitFor();
  assert.deepEqual(a.outside, [], "without a node the wallet asks nobody");
  assert.deepEqual(a.errors, []);

  const b = await open();
  await button(b.page, "I have 24 words").click(); await b.page.getByLabel("Your 24 words").fill(words); await b.page.getByLabel("Password for this browser").fill("another password"); await b.page.getByLabel("Password again").fill("another password"); await button(b.page, "Restore wallet").click();
  await nav(b.page, "Receive"); assert.equal(await b.page.locator(".give .addr").getAttribute("aria-label"), address);
  // Locked and opened again: a wrong password does not open it.
  await nav(b.page, "Settings"); await b.page.getByRole("button", { name: /^Lock now/ }).click();
  await b.page.getByLabel("Password").fill("not the password"); await button(b.page, "Unlock").click(); await b.page.getByText("Wrong password.").waitFor();
  await b.page.getByLabel("Password").fill("another password"); await button(b.page, "Unlock").click(); await b.page.locator(".total").waitFor();
  assert.deepEqual(b.errors, []);
});

test("real core and real compiler: a contract is written, checked and read by the wallet", { skip: skip || (existsSync(join(root, "core/bhram_script_wasm_bg.wasm")) ? false : "the compiler was not built"), timeout: 120_000 }, async () => {
  const ctx = await browser.newContext({ serviceWorkers: "block" }), page = await ctx.newPage(); page.setDefaultTimeout(60_000);
  await page.goto(`${site.url}/wallet/`); await button(page, "Create a wallet").click(); await page.getByLabel("Password for this browser").fill(PASSWORD); await page.getByLabel("Password again").fill(PASSWORD); await button(page, "Create wallet").click(); await button(page, "Do this later").click();
  await nav(page, "Contracts"); await button(page, "Write a contract").click(); await page.getByRole("heading", { name: /is sound$/ }).waitFor();
  // Without a node it cannot be published; the wallet read the code and says why.
  await button(page, "Publish or start it").click(); await page.locator(".answer .note-bad", { hasText: /\w/ }).waitFor();
  assert.doesNotMatch(await page.locator(".answer .note-bad").innerText(), /went wrong|internal/i);
  await ctx.close();
});
