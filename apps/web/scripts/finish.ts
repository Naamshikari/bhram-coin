// After the build: integrity hashes on every script and style, the list of
// files the service worker may serve, and the response headers. Fails if
// a page contains anything the content policy would block.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { stripTypeScriptTypes } from "node:module";
import { CSP_META_WALLET, HEADERS, headersOf } from "./csp.ts";

const dir = resolve(import.meta.dirname, "..", process.argv[2] ?? "dist");
const sha = (f: string, enc: "hex" | "base64"): string => createHash("sha256").update(readFileSync(f)).digest(enc);
const walk = (d: string): string[] => readdirSync(d).flatMap((n) => { const p = join(d, n); return statSync(p).isDirectory() ? walk(p) : [p]; });
rmSync(join(dir, "sw.js"), { force: true });

for (const page of walk(dir).filter((f) => f.endsWith(".html"))) {
  const name = relative(dir, page);
  let html = readFileSync(page, "utf8");
  html = html.replace(/<(script|link)\b([^>]*?)\s(src|href)="(\/[^"]+\.(?:js|css))"([^>]*)>/g, (_, tag: string, a: string, attr: string, url: string, b: string) => {
    const rest = `${a} ${attr}="${url}"${b}`.replace(/\s+(crossorigin|integrity)(="[^"]*")?/g, "");
    return `<${tag}${rest} integrity="sha256-${sha(join(dir, url), "base64")}" crossorigin="anonymous">`;
  });
  const problems = [
    [/<style[\s>]/, "inline style element"], [/\sstyle=/, "inline style"], [/\son[a-z]+=/, "inline handler"],
    [/<script(?![^>]*\ssrc=)/, "inline script"], [/<(?:script|img|link|iframe)[^>]+(?:src|href)="(?:https?:)?\/\//, "third-party file"], [/\{\{|<!--part/, "unfilled template"],
  ] as const;
  for (const [re, what] of problems) if (re.test(html)) throw new Error(`${name}: ${what}`);
  if (!html.includes("Content-Security-Policy")) throw new Error(`${name}: no content policy`);
  if (name.startsWith("wallet") && !html.includes(CSP_META_WALLET)) throw new Error(`${name}: not the wallet's own content policy`);
  for (const m of html.matchAll(/<(?:script|link)\b[^>]*\.(?:js|css)"[^>]*>/g)) if (!m[0].includes("integrity=")) throw new Error(`${name}: ${m[0]} has no integrity hash`);
  writeFileSync(page, html);
}

const files = Object.fromEntries(walk(dir).filter((f) => !/\.(map|txt)$|_headers$|404\.html$|version\.json$/.test(f)).sort()
  .map((f) => ["/" + relative(dir, f).replace(/index\.html$/, ""), sha(f, "hex")]));
const build = createHash("sha256").update(JSON.stringify(files)).digest("hex").slice(0, 16);
writeFileSync(join(dir, "version.json"), JSON.stringify({ build }) + "\n");
const sw = stripTypeScriptTypes(readFileSync(resolve(import.meta.dirname, "../src/sw.ts"), "utf8"));
writeFileSync(join(dir, "sw.js"), sw.replace('"__FILES__"', JSON.stringify(files)).replace('"__BUILD__"', JSON.stringify(build)));
writeFileSync(join(dir, "_headers"), "/*\n" + Object.entries(HEADERS).map(([k, v]) => `  ${k}: ${v}\n`).join("") + `/wallet/*\n  Content-Security-Policy: ${headersOf("/wallet/")["Content-Security-Policy"]}\n` + "/assets/*\n  Cache-Control: public, max-age=31536000, immutable\n/sw.js\n  Cache-Control: no-cache\n/version.json\n  Cache-Control: no-store\n");
console.log(`finished ${relative(process.cwd(), dir)}: ${Object.keys(files).length} files, build ${build}`);
