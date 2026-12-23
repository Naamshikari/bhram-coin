// Build the installers for the system this runs on.
//   node packaging/build.ts [--bundles deb,rpm] [--target universal-apple-darwin] [--debug]
// 1. builds the node program and the one for Tor and Nym, and puts them
//    where the bundler expects them
// 2. writes the release settings; nothing here signs
// 3. runs the bundler, 4. writes SHA-256 sums next to the results
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { INSTALLERS } from "./latest.ts";
import { overlay } from "./overlay.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const app = join(root, "apps/desktop"), shell = join(app, "src-tauri");
const arg = (name: string): string | undefined => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
};
const run = (cmd: string, args: string[], cwd = root): void => {
  console.log(`> ${cmd} ${args.join(" ")}`);
  execFileSync(cmd, args, { cwd, stdio: "inherit", shell: process.platform === "win32" && cmd.startsWith("np") });
};
const host = /host: (\S+)/.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))?.[1];
if (!host) throw new Error("rustc did not say which system this is");
const target = arg("--target") ?? host;
const profile = process.argv.includes("--debug") ? "debug" : "release";
const exe = target.includes("windows") ? ".exe" : "";
const out = process.env["CARGO_TARGET_DIR"] ?? join(root, "target");

// ---- 0. nothing unfinished leaves the house ----
// A screen that does not reach the network stops the release. `--unfinished`
// makes a build for testing, never for people.
const open = [...(/pub const READY: Ready = Ready \{([\s\S]*?)\};/.exec(readFileSync(join(shell, "src/view.rs"), "utf8"))?.[1] ?? "missing: false")
  .matchAll(/(\w+): false/g)].map((m) => m[1]);
if (open.length) {
  const what = `not connected to the network: ${open.join(", ")}`;
  if (!process.argv.includes("--unfinished")) throw new Error(`No release while a part is ${what}.`);
  console.log(`! For testing only, ${what}`);
}

if (process.argv.includes("--check")) process.exit(0);

// ---- 1. the node program, and the one for Tor and Nym ----
const bin = join(shell, "binaries");
mkdirSync(bin, { recursive: true });
const parts = target === "universal-apple-darwin" ? ["aarch64-apple-darwin", "x86_64-apple-darwin"] : [target];
const programs = { bhram: ["-p", "bhram-node"], "bhram-route": ["--manifest-path", "crates/bhram-privnet/Cargo.toml", "--target-dir", out] };
for (const [name, what] of Object.entries(programs)) {
  for (const t of parts) {
    run("cargo", ["build", "--locked", ...(profile === "release" ? ["--release"] : []), ...what, "--target", t]);
    copyFileSync(join(out, t, profile, `${name}${exe}`), join(bin, `${name}-${t}${exe}`));
  }
  if (parts.length > 1)
    run("lipo", ["-create", "-output", join(bin, `${name}-${target}`), ...parts.map((t) => join(bin, `${name}-${t}`))]);
  if (!exe) chmodSync(join(bin, `${name}-${target}`), 0o755);
}

// ---- 2. release settings ----
const settings = join(shell, "tauri.release.json");
const genesis = existsSync(join(root, "packaging/genesis.bhram"));
if (!genesis) console.log("! packaging/genesis.bhram is missing: people choose a network by invitation, and the app says that there is no official one");
writeFileSync(settings, JSON.stringify(overlay(process.env, genesis), null, 2));

// ---- 3. installers ----
if (!existsSync(join(app, "node_modules"))) run("npm", ["ci", "--no-audit", "--no-fund"], app);
const bundles = arg("--bundles");
const shellOut = process.env["CARGO_TARGET_DIR"] ?? join(shell, "target");
const folder = join(shellOut, ...(target === host ? [] : [target]), profile, "bundle");
rmSync(folder, { recursive: true, force: true });
run("npx", ["tauri", "build", "--ci", "--config", settings, ...(profile === "debug" ? ["--debug"] : []),
  ...(target === host ? [] : ["--target", target]), ...(bundles ? ["--bundles", bundles] : []), "--", "--locked"], app);

// ---- 4. results and sums ----
const dist = join(root, "packaging/out");
rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });
const walk = (d: string): string[] => readdirSync(d).flatMap((n) => {
  const p = join(d, n);
  return statSync(p).isDirectory() ? (n.endsWith(".app") || n.endsWith(".AppDir") ? [] : walk(p)) : [p];
});
// The Mac app as an update takes it. Links and rights inside it matter.
const { productName } = JSON.parse(readFileSync(join(shell, "tauri.conf.json"), "utf8")) as { productName: string };
const mac = `${productName}.app`;
if (existsSync(join(folder, "macos", mac))) run("tar", ["-czf", join(folder, "macos", `${mac}.tar.gz`), "-C", join(folder, "macos"), mac]);
const files = walk(folder).filter((p) => INSTALLERS.test(p));
if (!files.length) throw new Error("the bundler made no installer");
const sums = files.map((p) => {
  // A web page of downloads would change the spaces in a name.
  const name = basename(p).replaceAll(" ", "-");
  copyFileSync(p, join(dist, name));
  const hash = createHash("sha256").update(readFileSync(p)).digest("hex");
  console.log(`${hash}  ${name}  ${(statSync(p).size / 1e6).toFixed(1)} MB`);
  return `${hash}  ${name}\n`;
});
// What the system will say about it, and what to do then.
const note = { win32: "windows", darwin: "macos" }[process.platform as string] ?? "linux";
copyFileSync(join(root, `packaging/notes/${note}.txt`), join(dist, `READ-ME-FIRST-${note}.txt`));
writeFileSync(join(dist, `SHA256SUMS-${process.platform}-${process.arch}.txt`), sums.join(""));
// From what, where and with what it was made. Not a proof by itself: it says
// which run to look at, and what to repeat to get the same.
const say = (cmd: string, ...args: string[]): string => execFileSync(cmd, args, { cwd: root, encoding: "utf8" }).trim();
const env = process.env, origin = env["GITHUB_RUN_ID"] ? `${env["GITHUB_SERVER_URL"]}/${env["GITHUB_REPOSITORY"]}/actions/runs/${env["GITHUB_RUN_ID"]}` : "built by hand";
const provenance = [`commit ${say("git", "rev-parse", "HEAD")}${say("git", "status", "--porcelain", "--untracked-files=no") ? " with changes" : ""}`, `run ${origin}`, say("rustc", "-V"), `node ${process.version}`,
  `system ${process.platform} ${process.arch} ${env["ImageOS"] ?? ""} ${env["ImageVersion"] ?? ""}`.trim(), `command node packaging/build.ts ${process.argv.slice(2).join(" ")}`, "", ...sums.map((s) => s.trim())].join("\n");
writeFileSync(join(dist, `PROVENANCE-${process.platform}-${process.arch}.txt`), `${provenance}\n`);
console.log(`\n${provenance}`);
