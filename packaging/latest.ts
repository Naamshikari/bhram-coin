// Write latest.json, the file installed copies read to find an update.
//   node packaging/latest.ts <folder with installers and .sig> <version> <download base address>
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const PLATFORMS: [RegExp, string[]][] = [
  [/-setup\.exe$/, ["windows-x86_64"]],
  [/\.app\.tar\.gz$/, ["darwin-aarch64", "darwin-x86_64"]],
  [/\.AppImage$/, ["linux-x86_64"]],
];

export function latest(dir: string, version: string, base: string, date: Date): Record<string, unknown> {
  if (!/^\d+\.\d+\.\d+(-[\w.]+)?$/.test(version)) throw new Error(`not a version: ${version}`);
  if (!base.startsWith("https://")) throw new Error("the download address must start with https://");
  const platforms: Record<string, { url: string; signature: string }> = {};
  for (const f of readdirSync(dir)) {
    const hit = PLATFORMS.find(([re]) => re.test(f));
    if (!hit) continue;
    const sig = join(dir, `${f}.sig`);
    if (!existsSync(sig)) throw new Error(`${f} is not signed`);
    for (const p of hit[1]) {
      if (platforms[p]) throw new Error(`two installers for ${p}`);
      platforms[p] = { url: `${base.replace(/\/$/, "")}/${encodeURIComponent(f)}`, signature: readFileSync(sig, "utf8").trim() };
    }
  }
  if (!Object.keys(platforms).length) throw new Error("no installer found");
  return { version, pub_date: date.toISOString(), platforms };
}

if (import.meta.filename === process.argv[1]) {
  const [dir, version, base] = process.argv.slice(2);
  if (!dir || !version || !base) throw new Error("usage: latest.ts <folder> <version> <address>");
  writeFileSync(join(dir, "latest.json"), `${JSON.stringify(latest(dir, version.replace(/^v/, ""), base, new Date()), null, 2)}\n`);
}
