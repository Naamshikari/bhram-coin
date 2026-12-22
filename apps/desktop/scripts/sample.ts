// The four pictures shown to the owner: node scripts/sample.ts <folder>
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
const Q = "wallet=open&pays=1&all=1&ago=17";
const SHOTS: [string, string, (p: Page) => Promise<void>][] = [
  ["home", Q, async () => undefined], ["send", Q, review], ["sending", `${Q}&end=pending`, go],
  ["sent", Q, async (p) => { await go(p); await p.getByRole("heading", { name: "Sent" }).waitFor(); await p.waitForTimeout(1300); }],
  ["offline", Q, (p) => nav(p, "Offline cash")],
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
    await page.screenshot({ path: join(out, `sample-${name}.png`) });
    await page.close();
  }
} finally { await s.close(); }
