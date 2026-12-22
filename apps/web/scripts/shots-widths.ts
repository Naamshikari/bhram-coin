// Pages at the four checked widths, full length. node scripts/shots-widths.ts <out> [name]
import { mkdirSync } from "node:fs";
import { chromium } from "playwright";
import { serve } from "../mock/serve.ts";
const out = process.argv[2] ?? "shots", only = process.argv[3];
mkdirSync(out, { recursive: true });
const site = await serve("dist-demo"), browser = await chromium.launch();
for (const [width, height] of [[360, 780], [768, 1024], [1440, 900], [2200, 1240]] as const) for (const [name, path] of [["home", "/"], ["how", "/how/"], ["run", "/run/"], ["limits", "/limits/"], ["terms", "/terms/"], ["network", "/network/"], ["wallet", "/wallet/"]] as const) {
  if (only && name !== only) continue;
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: width < 500 ? 2 : 1 });
  page.on("pageerror", (e) => console.log(name, width, e.message));
  await page.addInitScript((u) => localStorage.setItem("bhram-node", u), site.nodeUrl);
  await page.goto(site.url + path); await page.waitForTimeout(1900);
  if (await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)) console.log(name, width, "scrolls sideways");
  await page.screenshot({ path: `${out}/${name}-${width}.png`, fullPage: true });
  await page.close();
}
await browser.close(); site.close();
