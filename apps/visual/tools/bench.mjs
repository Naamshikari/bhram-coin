// One browser, a small file server, frames described in a script file:
//   node tools/bench.mjs <frames.mjs> <out folder>
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { mkdirSync } from "node:fs";
import { extname, join, resolve } from "node:path";
import { chromium } from "playwright";
const root = resolve(import.meta.dirname, "../build/bench"), out = process.argv[3]; mkdirSync(out, { recursive: true });
const type = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".webp": "image/webp", ".woff2": "font/woff2" };
const server = createServer(async (q, r) => { try { const p = join(root, q.url === "/" ? "index.html" : q.url.split("?")[0]); const b = await readFile(p); r.setHeader("content-type", type[extname(p)] ?? "application/octet-stream"); r.end(b); } catch { r.statusCode = 404; r.end(); } }).listen(0);
const url = `http://127.0.0.1:${server.address().port}/`;
const jobs = (await import(resolve(process.argv[2]))).default;
const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"] });
let page, key = "";
for (const j of jobs) {
  const k = `${j.w}x${j.h}x${j.dpr ?? 1}x${j.q ?? "high"}`;
  if (k !== key) { await page?.close(); page = await browser.newPage({ viewport: { width: j.w, height: j.h }, deviceScaleFactor: j.dpr ?? 1 }); page.on("console", (m) => console.log(m.text())); page.on("pageerror", (e) => console.log(String(e))); page.setDefaultTimeout(300000); await page.goto(url); const t = Date.now(); await page.evaluate((q) => window.start(q), j.q ?? "high"); console.log("start", Date.now() - t, "ms"); key = k; }
  const ms = await page.evaluate(async ({ fn, html, css, arg }) => {
    document.getElementById("over").innerHTML = html ?? ""; let st = document.getElementById("s"); if (!st) { st = document.createElement("style"); st.id = "s"; document.head.append(st); } st.textContent = css ?? "";
    const t = performance.now(); await new Function("M", "stage", "arg", `return (${fn})(M, stage, arg)`)(window.M, window.stage, arg); const g = window.stage.gl, px = new Uint8Array(4); g.readPixels(0, 0, 1, 1, g.RGBA, g.UNSIGNED_BYTE, px); return Math.round(performance.now() - t);
  }, { fn: String(j.fn), html: j.html, css: j.css, arg: j.arg });
  await page.screenshot({ path: join(out, `${j.name}.${j.ext ?? "png"}`), ...(j.ext === "jpg" ? { type: "jpeg", quality: 90 } : {}) });
  console.log(j.name, ms, "ms");
}
await browser.close(); server.close();
