// The pictures shown to the owner: node scripts/sample.ts <folder>
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "playwright-core";
import { preview } from "./browser.ts";

const out = process.argv[2] ?? "shots", only = process.argv[3], [w, hgt] = (process.argv[4] ?? "1400x900").split("x").map(Number) as [number, number];
const OTHER = "bhr1p5c8vw3ek0ghzr7td2q9xnm4jl6ysuafy8kqe3xv0wt5hr2dz9mlc7nug4s";
const nav = (p: Page, name: string): Promise<void> => p.locator("nav").getByRole("button", { name, exact: true }).click();
const review = async (p: Page): Promise<void> => {
  await nav(p, "Send"); await p.getByLabel("To", { exact: true }).fill(OTHER); await p.getByLabel("Amount").fill("40");
  await p.getByRole("button", { name: "Review", exact: true }).click(); await p.getByText("Check and send").waitFor();
};
const go = async (p: Page): Promise<void> => { await review(p); await p.getByRole("button", { name: "Send 40 BHRAM" }).click(); await p.getByRole("button", { name: "Done" }).waitFor(); };
const Q = "wallet=open&pays=1&all=1";
const tell = async (p: Page, m: string): Promise<void> => { await p.getByLabel("Their message").fill(m); await p.getByRole("button", { name: "Continue" }).click(); };
const SHOTS: [string, string, (p: Page) => Promise<void>][] = [
  ["core", Q, async (p) => { await p.waitForTimeout(3200); }],
  ["send", Q, async (p) => { await nav(p, "Send"); await p.getByLabel("To", { exact: true }).fill(OTHER); await p.getByLabel("Amount").fill("40"); }],
  ["review", Q, review], ["waiting", `${Q}&end=pending&upto=1730`, async (p) => { await go(p); await p.waitForTimeout(1900); }],
  ["sent", Q, async (p) => { await go(p); await p.waitForTimeout(3600); }],
  ["offline", Q, (p) => nav(p, "Offline")],
  ["handover", Q, async (p) => {
    await nav(p, "Offline"); await p.getByRole("button", { name: "Give", exact: true }).click();
    await tell(p, "request"); await p.getByRole("button", { name: "Same number, go on" }).click(); await tell(p, "answer");
    await p.getByRole("button", { name: "Hand it over" }).click(); await p.waitForTimeout(700);
  }],
  ["vault", Q, (p) => nav(p, "Vault")], ["vault-leaving", `${Q}&out=1`, (p) => nav(p, "Vault")], ["vault-ready", `${Q}&out=ready`, (p) => nav(p, "Vault")], ["vault-rules", `${Q}&rules=0`, (p) => nav(p, "Vault")], ["nodes", Q, async (p) => { await nav(p, "Nodes"); await p.waitForTimeout(4600); }],
  ["receive", Q, (p) => nav(p, "Receive")], ["ledger", Q, (p) => nav(p, "Ledger")], ["shielded", Q, (p) => nav(p, "Shielded")], ["zones", Q, (p) => nav(p, "Zones")],
  ["limits", Q, (p) => nav(p, "Limits")], ["contracts", Q, (p) => nav(p, "Contracts")], ["contract", Q, async (p) => { await nav(p, "Contracts"); await p.locator("main").getByRole("button", { name: "Open", exact: true }).first().click(); await p.locator("dialog h2").waitFor(); }],
  ["contract-use", Q, async (p) => { await nav(p, "Contracts"); await p.locator("main").getByRole("button", { name: "Open", exact: true }).first().click(); await p.locator("dialog h3", { hasText: "What you can do" }).locator("+ .actions button").first().click(); await p.waitForTimeout(300); }],
  ["contract-new", Q, async (p) => { await nav(p, "Contracts"); await p.getByRole("button", { name: "New contract" }).click(); }],
  ["contract-start", Q, async (p) => { await nav(p, "Contracts"); await p.getByRole("button", { name: "New contract" }).click(); await p.getByRole("button", { name: "Continue" }).click(); await p.waitForTimeout(500); }],
  ["staking", Q, (p) => nav(p, "Staking")], ["island", Q, async (p) => { await nav(p, "Offline"); await p.getByRole("button", { name: "Island", exact: true }).click(); }],
  ["validator", Q, async (p) => { await nav(p, "Staking"); await p.getByRole("button", { name: "Learn more" }).click(); }],
  ["recovery", `${Q}&taken=waiting&takes=1`, async (p) => { await nav(p, "Settings"); await p.locator("main").getByRole("button", { name: "Open", exact: true }).click(); await p.getByRole("heading", { name: "Recovery" }).waitFor(); }],
  ["welcome", "", async (p) => { await p.waitForTimeout(400); }],
  ["words", "", (p) => p.getByRole("button", { name: "Create a wallet" }).click()],
  ["settings", Q, (p) => nav(p, "Settings")],
];
mkdirSync(out, { recursive: true });
const s = await preview(4187);
try {
  for (const [name, q, act] of SHOTS) {
    if (only && !new RegExp(only).test(name)) continue;
    const page = await s.browser.newPage({ viewport: { width: w, height: hgt }, deviceScaleFactor: 2 });
    page.on("pageerror", (e) => { console.error(name, e.message); process.exitCode = 1; });
    await page.goto(`${s.url}?${q}`); await page.waitForSelector("h1");
    await act(page); await page.waitForTimeout(500);
    await page.screenshot({ path: join(out, `${process.argv[5] ?? "sample"}-${name}.png`) });
    await page.close();
  }
} finally { await s.close(); }
