// Bundle the window. `--mock` adds the stand-in app used by the
// screenshots and by anyone previewing the screens in a browser.
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const root = fileURLToPath(new URL("..", import.meta.url));
const ui = join(root, "ui");
const mock = process.argv.includes("--mock");
const out = join(root, mock ? "dist-mock" : "dist");

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
await build({
  entryPoints: { app: join(ui, "src/main.ts"), ...(mock ? { mock: join(ui, "src/mock.ts") } : {}) },
  bundle: true, format: "esm", target: "es2022", minify: !mock, outdir: out, logLevel: "warning",
});
cpSync(join(ui, "public"), out, { recursive: true });
cpSync(join(ui, "app.css"), join(out, "app.css"));
const html = readFileSync(join(ui, "index.html"), "utf8");
writeFileSync(join(out, "index.html"), mock
  ? html.replace('<script type="module" src="app.js">', '<script type="module" src="mock.js"></script>\n<script type="module" src="app.js">') : html);

const at = process.argv.indexOf("--serve");
if (at > 0) {
  const port = Number(process.argv[at + 1]);
  const types: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css",
    ".woff2": "font/woff2", ".webp": "image/webp", ".svg": "image/svg+xml" };
  createServer((q, r) => {
    const path = normalize(new URL(q.url ?? "/", "http://x").pathname).replace(/^([/\\]|\.\.)+/, "") || "index.html";
    try {
      const body = readFileSync(join(out, path));
      r.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream", "cache-control": "no-store" }).end(body);
    } catch { r.writeHead(404).end(); }
  }).listen(port, "127.0.0.1", () => console.log(`http://127.0.0.1:${port}/`));
}
