// The start page's scenes at 1440 and phone size, by their place on the page.
// node scripts/shots-scene.ts <out> [name]
import { mkdirSync } from "node:fs";
import { chromium } from "playwright";
import { serve } from "../mock/serve.ts";
const out = process.argv[2] ?? "shots", only = process.argv[3];
mkdirSync(out, { recursive: true });
const site = await serve("dist-demo"), browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
/** Name, the section, and how far through it: 0 when it reaches the top, 1 when its last screen is there. */
const scenes: [string, string, number][] = [["1-arrives", "body", 0], ["2-rests", "body", 0], ["3-law-1", "#laws", .1], ["3-law-2", "#laws", .4], ["3-law-3", "#laws", .65], ["3-law-4", "#laws", .92], ["4-no-signal", "#dark", .1], ["4-crossing", "#dark", .48], ["4-received", "#dark", .95], ["5-hood", "#hood", .4], ["6-past", ".fold-in", 0], ["7-final", ".final", 0], ["8-script", ".script", 0], ["9-end", ".rest", 1]];
for (const [size, viewport] of [["1440", { width: 1440, height: 900 }], ["phone", { width: 390, height: 844 }]] as const) {
  const page = await browser.newPage({ viewport, deviceScaleFactor: size === "phone" ? 2 : 1 });
  page.on("pageerror", (e) => console.log(size, e.message)); page.on("console", (m) => { if (m.type() === "error" || m.type() === "warning") console.log(size, m.text()); });
  await page.goto(site.url);
  for (const [name, where, part] of scenes) {
    if (only && !name.includes(only) && name !== "1-arrives") continue;
    await page.evaluate(([q, p]) => { const b = document.querySelector(q as string)!.getBoundingClientRect(); scrollTo({ top: q === "body" ? 0 : b.top + scrollY + (p as number) * Math.max(0, b.height - innerHeight), behavior: "instant" }); }, [where, part] as const);
    if (name === "1-arrives") { for (let i = 0; i < 9; i++) { await page.waitForTimeout(150); await page.screenshot({ path: `${out}/gold-${size}-${name}-${i}.png` }); } continue; }
    await page.waitForTimeout(name === "2-rests" ? 5000 : 2600);
    await page.screenshot({ path: `${out}/gold-${size}-${name}.png` });
  }
  await page.close();
}
await browser.close(); site.close();
