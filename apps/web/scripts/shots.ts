// Screenshots of the demo build at phone and desktop size.
import { mkdirSync } from "node:fs";
import { chromium } from "playwright";
import { serve } from "../mock/serve.ts";

const out = process.argv[2] ?? "shots", only = process.argv[3];
mkdirSync(out, { recursive: true });
const site = await serve("dist-demo"), browser = await chromium.launch();
const pages: [string, string, boolean][] = [["home", "/", false], ["home-node", "/", true], ["how", "/how/", false], ["run", "/run/", false], ["limits", "/limits/", false], ["terms", "/terms/", false], ["network-empty", "/network/", false], ["network", "/network/", true], ["block", "/network/#/block/42", true], ["lost", "/nope", false]];
for (const [size, viewport] of [["desk", { width: 1400, height: 900 }], ["phone", { width: 390, height: 844 }]] as const) {
  for (const [name, path, node] of pages) {
    if (only && !name.startsWith(only)) continue;
    const ctx = await browser.newContext({ viewport, deviceScaleFactor: size === "phone" ? 2 : 1, serviceWorkers: "block" });
    const page = await ctx.newPage();
    page.on("console", (m) => { if (m.type() === "error") console.log(name, size, m.text()); });
    page.on("pageerror", (e) => console.log(name, size, e.message));
    if (node) await page.addInitScript((u) => localStorage.setItem("bhram-node", u), site.nodeUrl);
    await page.goto(site.url + path); await page.waitForTimeout(1900);
    const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    if (wide > 0) console.log(name, size, `scrolls sideways by ${wide}`);
    await page.screenshot({ path: `${out}/${name}-${size}.png` });
    await page.screenshot({ path: `${out}/${name}-${size}-full.png`, fullPage: true });
    await ctx.close();
  }
}
await browser.close(); site.close();
