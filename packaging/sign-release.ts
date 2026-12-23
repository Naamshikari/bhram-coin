// Sign a release on the owner's own computer. No key is ever on GitHub.
//   node packaging/sign-release.ts <folder> <version> <download base address> <key file>
// The folder is the unpacked draft release. In this order:
// 1. every file is compared with SHA256SUMS.txt, and that file's own hash is
//    printed for you to compare with the one in the log of the GitHub run
// 2. every installer is signed, bound to this version
// 3. latest.json, the file installed copies read, is written
// 4. the sums are signed, so that people can check a download with minisign
// The password of the key is typed here; it is in no option and no file.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";
import { INSTALLERS, latest } from "./latest.ts";

const SUMS = "SHA256SUMS.txt";
const hash = (b: Uint8Array): string => createHash("sha256").update(b).digest("hex");

/** Every file is listed and right, and nothing is there that is not. */
export function checked(dir: string): string[] {
  const listed = new Map(readFileSync(join(dir, SUMS), "utf8").trim().split("\n").map((l): [string, string] => {
    const m = /^([0-9a-f]{64}) [ *](\S.*)$/.exec(l.trim());
    if (!m || basename(m[2] as string) !== m[2]) throw new Error(`${SUMS}: this line is not a sum: ${l}`);
    return [m[2] as string, m[1] as string];
  }));
  for (const [f, want] of listed) {
    if (!existsSync(join(dir, f))) throw new Error(`${f} is missing`);
    if (hash(readFileSync(join(dir, f))) !== want) throw new Error(`${f} is not the file that was built. Do not sign anything from this folder.`);
  }
  const made = new Set([SUMS, `${SUMS}.minisig`, "latest.json", ...[...listed.keys()].map((f) => `${f}.sig`)]);
  const stray = readdirSync(dir).filter((f) => !listed.has(f) && !made.has(f));
  if (stray.length) throw new Error(`not in ${SUMS}: ${stray.join(", ")}`);
  return [...listed.keys()].filter((f) => INSTALLERS.test(f));
}

/** The .sig of the signing tool is a minisign file in base64. */
export const minisig = (sig: string): string => Buffer.from(sig.trim(), "base64").toString("utf8");

async function main(dir: string, version: string, base: string, key: string): Promise<void> {
  const files = checked(dir);
  if (!files.length) throw new Error("no installer found");
  const ask = createInterface({ input: process.stdin, output: process.stdout });
  console.log(`\nHash of ${SUMS}:\n  ${hash(readFileSync(join(dir, SUMS)))}\nThe log of the GitHub run, job "release", step "Sums", shows this hash too.`);
  if ((await ask.question("Are they the same? Type yes: ")).trim() !== "yes") throw new Error("Nothing was signed.");
  ask.close();
  // The version of the tool is fixed in package-lock.json. It asks for the
  // password by itself, once for each file.
  const tool = fileURLToPath(new URL("../apps/desktop/node_modules/@tauri-apps/cli/tauri.js", import.meta.url));
  if (!existsSync(tool)) throw new Error("first run: npm --prefix apps/desktop ci --ignore-scripts");
  const sign = (f: string): void => {
    const r = spawnSync(process.execPath, [tool, "signer", "sign", "--private-key-path", key, "--app-version", version, join(dir, f)], { stdio: "inherit" });
    if (r.status !== 0 || !existsSync(join(dir, `${f}.sig`))) throw new Error(`${f} was not signed`);
  };
  files.forEach(sign);
  writeFileSync(join(dir, "latest.json"), `${JSON.stringify(latest(dir, version, base, new Date()), null, 2)}\n`);
  sign(SUMS);
  writeFileSync(join(dir, `${SUMS}.minisig`), minisig(readFileSync(join(dir, `${SUMS}.sig`), "utf8")));
  console.log(`\nSigned. Add to the draft: ${files.map((f) => `${f}.sig`).join(", ")}, latest.json and ${SUMS}.minisig. Then publish it.`);
}

if (import.meta.filename === process.argv[1]) {
  const [dir, version, base, key] = process.argv.slice(2);
  if (!dir || !version || !base || !key) throw new Error("usage: sign-release.ts <folder> <version> <address> <key file>");
  await main(dir, version.replace(/^v/, ""), base, key);
}
