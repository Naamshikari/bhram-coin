// Open the mocked window in Chromium. Uses an installed browser; it
// never downloads one. Set BHRAM_BROWSER to point at a specific one.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, chromium } from "playwright-core";

const root = fileURLToPath(new URL("..", import.meta.url));

function find(): { executablePath?: string; channel?: string } {
  const set = process.env["BHRAM_BROWSER"];
  if (set) return { executablePath: set };
  for (const base of [process.env["PLAYWRIGHT_BROWSERS_PATH"] ?? "", join(homedir(), ".cache/ms-playwright")]) {
    if (!base || !existsSync(base)) continue;
    for (const d of readdirSync(base).filter((n) => n.startsWith("chromium-")).sort().reverse())
      for (const sub of ["chrome-linux64/chrome", "chrome-linux/chrome"])
        if (existsSync(join(base, d, sub))) return { executablePath: join(base, d, sub) };
  }
  return { channel: "chrome" };
}

export async function preview(port: number, swap = false): Promise<{ browser: Browser; url: string; close(): Promise<void> }> {
  const env = { ...process.env, BHRAM_SWAP: swap ? "1" : "0" };
  execFileSync(process.execPath, ["scripts/build.ts", "--mock"], { cwd: root, env, stdio: "inherit" });
  const server = spawn(process.execPath, ["scripts/build.ts", "--mock", "--serve", String(port)], { cwd: root, env, stdio: "ignore" });
  const url = `http://127.0.0.1:${port}/`;
  for (let i = 0; ; i++) {
    try { if ((await fetch(url)).ok) break; } catch { /* not up yet */ }
    if (i > 80) throw new Error("preview server did not start");
    await new Promise((r) => setTimeout(r, 100));
  }
  const browser = await chromium.launch({ ...find(), args: ["--disable-background-networking"] });
  return { browser, url, async close() { await browser.close(); server.kill(); } };
}
