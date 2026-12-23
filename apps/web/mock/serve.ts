// Serves a built folder with the real response headers, and a stand-in node
// on the next port. For tests, screenshots and trying things out.
import { createReadStream, existsSync, statSync } from "node:fs";
import { createServer, type Server } from "node:http";
import { extname, join, normalize, resolve } from "node:path";
import { headersOf } from "../scripts/csp.ts";
import { MockNode } from "./node.ts";

const TYPES: Record<string, string> = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".webp": "image/webp", ".png": "image/png", ".svg": "image/svg+xml", ".ico": "image/x-icon", ".woff2": "font/woff2", ".wasm": "application/wasm", ".json": "application/json", ".webmanifest": "application/manifest+json", ".txt": "text/plain", ".map": "application/json" };

export interface Site { url: string; nodeUrl: string; node: MockNode; override: Map<string, string>; close(): void }
export async function serve(dir: string, port = 0): Promise<Site> {
  const base = resolve(dir), node = new MockNode(), override = new Map<string, string>();
  const web = createServer((req, res) => {
    const path = normalize(decodeURIComponent(new URL(req.url ?? "/", "http://x").pathname));
    const swapped = override.get(path);
    let file = join(base, path);
    if (file.startsWith(base) && existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
    const ok = swapped !== undefined || (file.startsWith(base) && existsSync(file));
    if (!ok) file = join(base, "404.html");
    res.writeHead(ok ? 200 : 404, { ...headersOf(path), "content-type": TYPES[extname(file)] ?? "application/octet-stream", "cache-control": "no-cache" });
    if (swapped !== undefined) res.end(swapped); else createReadStream(file).pipe(res);
  });
  const rpc = createServer((req, res) => void node.handle(req, res));
  const listen = (s: Server, p: number): Promise<number> => new Promise((r) => s.listen(p, "127.0.0.1", () => r((s.address() as { port: number }).port)));
  const a = await listen(web, port), b = await listen(rpc, port ? port + 1 : 0);
  const timer = setInterval(() => node.mine(), 900);
  return { url: `http://127.0.0.1:${a}`, nodeUrl: `http://127.0.0.1:${b}`, node, override, close: () => { clearInterval(timer); web.close(); rpc.close(); web.closeAllConnections(); rpc.closeAllConnections(); } };
}

if (import.meta.main) {
  const s = await serve(process.argv[2] ?? "dist-demo", 4310);
  console.log(`site ${s.url}\nnode ${s.nodeUrl}`);
}
