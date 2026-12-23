// Build the installers for the system this runs on.
//   node packaging/build.ts [--bundles deb,rpm] [--target universal-apple-darwin] [--debug]
// 1. builds the node program and the one for Tor and Nym, and puts them
//    where the bundler expects them
// 2. writes the release settings that depend on the owner's keys
// 3. compiles the app, then runs the bundler, 4. writes SHA-256 sums next to the results
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { overlay, withoutSecrets } from "./overlay.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const app = join(root, "apps/desktop"), shell = join(app, "src-tauri");
const arg = (name: string): string | undefined => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
};
// Compiling runs code of hundreds of packages, and the Linux and Windows
// bundlers run tools they fetch at that moment, without a checksum. None of
// them gets to see the update key. Apple's keys the bundler has to have.
const run = (cmd: string, args: string[], cwd = root, env: NodeJS.ProcessEnv = withoutSecrets(process.env)): void => {
  console.log(`> ${cmd} ${args.join(" ")}`);
  execFileSync(cmd, args, { cwd, env, stdio: "inherit", shell: process.platform === "win32" && cmd.startsWith("np") });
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
if (!genesis) console.log("! packaging/genesis.bhram is missing: people will have to choose a network file themselves");
writeFileSync(settings, JSON.stringify(overlay(process.env, genesis, target.includes("apple")), null, 2));

// ---- 3. installers ----
if (!existsSync(join(app, "node_modules"))) run("npm", ["ci", "--no-audit", "--no-fund"], app);
const bundles = arg("--bundles");
const shellOut = process.env["CARGO_TARGET_DIR"] ?? join(shell, "target");
const folder = join(shellOut, ...(target === host ? [] : [target]), profile, "bundle");
rmSync(folder, { recursive: true, force: true });
const how = ["--ci", "--config", settings, ...(profile === "debug" ? ["--debug"] : []), ...(target === host ? [] : ["--target", target])];
run("npx", ["tauri", "build", "--no-bundle", ...how, "--", "--locked"], app);
const mac = target.includes("apple");
const make = ["tauri", "bundle", ...how, ...(bundles ? ["--bundles", bundles] : [])];
if (mac) run("npx", make, app, process.env);
else run("npx", make, app);

// ---- 4. results and sums ----
const dist = join(root, "packaging/out");
rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });
const wanted = /\.(exe|dmg|AppImage|deb|rpm|sig|app\.tar\.gz)$/;
const walk = (d: string): string[] => readdirSync(d).flatMap((n) => {
  const p = join(d, n);
  return statSync(p).isDirectory() ? (n.endsWith(".app") || n.endsWith(".AppDir") ? [] : walk(p)) : [p];
});
if (process.env["TAURI_SIGNING_PRIVATE_KEY"]?.trim()) {
  const { version } = JSON.parse(readFileSync(join(shell, "tauri.conf.json"), "utf8")) as { version: string };
  for (const p of walk(folder).filter((p) => /(-setup\.exe|\.AppImage|\.app\.tar\.gz)$/.test(p)))
    run("npx", ["tauri", "signer", "sign", "--app-version", version, p], app, process.env);
}
const files = walk(folder).filter((p) => wanted.test(p));
if (!files.length) throw new Error("the bundler made no installer");
const sums = files.map((p) => {
  copyFileSync(p, join(dist, basename(p)));
  const hash = createHash("sha256").update(readFileSync(p)).digest("hex");
  console.log(`${hash}  ${basename(p)}  ${(statSync(p).size / 1e6).toFixed(1)} MB`);
  return `${hash}  ${basename(p)}\n`;
});
// What the system will say about it, and what to do then.
const note = { win32: "windows", darwin: "macos" }[process.platform as string] ?? "linux";
copyFileSync(join(root, `packaging/notes/${note}.txt`), join(dist, `READ-ME-FIRST-${note}.txt`));
writeFileSync(join(dist, `SHA256SUMS-${process.platform}-${process.arch}.txt`), sums.join(""));
