import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { latest } from "./latest.ts";
import { KNOWN, askers, findings, judge } from "./locks.ts";
import { overlay } from "./overlay.ts";
import { checked, minisig } from "./sign-release.ts";

test("the build signs nothing and refuses a signing key", () => {
  const plain = { bundle: { externalBin: ["binaries/bhram", "binaries/bhram-route"], macOS: { signingIdentity: "-" } } };
  assert.deepEqual(overlay({}), plain);
  assert.deepEqual(overlay({ BHRAM_UPDATE_URL: " " }), plain);
  assert.throws(() => overlay({ TAURI_SIGNING_PRIVATE_KEY: "s" }), /no business/);
  assert.throws(() => overlay({ BHRAM_UPDATE_PUBKEY: "k" }), /belong together/);
  assert.throws(() => overlay({ BHRAM_UPDATE_PUBKEY: "k", BHRAM_UPDATE_URL: "http://x" }), /https/);
  const o = overlay({ BHRAM_UPDATE_PUBKEY: "k", BHRAM_UPDATE_URL: "https://x/latest.json" }) as { plugins: { updater: Record<string, unknown> } };
  assert.equal(o.plugins.updater["requireSignedVersion"], true, "an old installer cannot come back as a new one");
});

test("no workflow has a secret or runs on somebody's own computer", () => {
  const dir = new URL("../.github/workflows/", import.meta.url);
  const all = readdirSync(dir);
  assert.ok(all.length > 0);
  for (const f of all) {
    const y = readFileSync(new URL(f, dir), "utf8");
    assert.doesNotMatch(y, /secrets\.|secrets:|self-hosted/, f);
    for (const m of y.matchAll(/runs-on: (.*)/g)) assert.match(m[1] as string, /^(ubuntu|windows|macos)-[\w.-]+$|^\$\{\{ matrix\.os \}\}$/, f);
    for (const m of y.matchAll(/uses: (\S+)/g)) assert.match(m[1] as string, /^actions\/[\w-]+@[0-9a-f]{40}$/, f);
  }
});

test("only what was built is signed", () => {
  const d = mkdtempSync(join(tmpdir(), "sign-")), put = (f: string, s: string): void => writeFileSync(join(d, f), s);
  const sum = (s: string): string => createHash("sha256").update(s).digest("hex");
  put("BHRAM_1.0.0_x64-setup.exe", "good"); put("READ-ME-FIRST-windows.txt", "hello");
  put("SHA256SUMS.txt", `${sum("good")}  BHRAM_1.0.0_x64-setup.exe\n${sum("hello")}  READ-ME-FIRST-windows.txt\n`);
  assert.deepEqual(checked(d), ["BHRAM_1.0.0_x64-setup.exe"]);
  put("extra.exe", "x");
  assert.throws(() => checked(d), /not in SHA256SUMS.txt: extra.exe/);
  rmSync(join(d, "extra.exe")); put("BHRAM_1.0.0_x64-setup.exe", "bad");
  assert.throws(() => checked(d), /not the file that was built/);
  put("SHA256SUMS.txt", `${sum("x")}  ../elsewhere.exe\n`);
  assert.throws(() => checked(d), /not a sum/);
  assert.equal(minisig(Buffer.from("untrusted comment: x\nRUR\n").toString("base64")), "untrusted comment: x\nRUR\n");
});

test("the Windows installer asks for no administrator and never deletes a wallet", () => {
  const read = (p: string): string => readFileSync(new URL(p, import.meta.url), "utf8");
  const c = JSON.parse(read("../apps/desktop/src-tauri/tauri.conf.json")) as { productName: string; bundle: { windows: { nsis: Record<string, string> } } };
  // Folder, shortcuts and registry follow this name, and Windows does not
  // tell BHRAM from Bhram.
  assert.notEqual(c.productName.toLowerCase(), "bhram");
  assert.equal(c.bundle.windows.nsis["installMode"], "currentUser");
  const hooks = read("windows/hooks.nsh").split("\n").filter((l) => !l.trim().startsWith(";"));
  const gone = hooks.filter((l) => /RmDir|Delete /i.test(l)).map((l) => l.trim());
  assert.ok(gone.length > 3);
  for (const l of gone) assert.doesNotMatch(l, /\*|wallet|\.bhram|guard|phone|island|keeper|names|settings/, l);
  // The first computer of a network may hold the only copy of it, and a
  // validator's list of votes keeps it from signing twice.
  assert.ok(!gone.some((l) => /\\node"$/.test(l) || /votes|keys\.json|genesis|route/.test(l)));
  assert.ok(hooks.findIndex((l) => l.includes("votes-for")) < hooks.findIndex((l) => l.includes("node\\blocks")), "a validator keeps everything");
  // Nothing at all is deleted where the program is: Tauri's part does that,
  // file by file.
  assert.ok(gone.every((l) => l.includes("$LOCALAPPDATA\\${BUNDLEID}")), gone.join("\n"));
  const at = (s: string): number => hooks.findIndex((l) => l.includes(s));
  assert.ok(at("!insertmacro BHRAM_OUR_FOLDER") > 0 && at("!insertmacro BHRAM_OUR_FOLDER") < hooks.lastIndexOf("  !insertmacro BHRAM_STOP"), "refused before anything is stopped");
  assert.match(hooks.join("\n"), /SetErrorLevel 2\n\s*Quit/);
  // The whole folder is only removed when it is empty.
  assert.ok(gone.includes('RmDir "$LOCALAPPDATA\\${BUNDLEID}"'));
  assert.ok(!gone.includes('RmDir /r "$LOCALAPPDATA\\${BUNDLEID}"'));
  assert.ok(hooks.some((l) => l.includes("StrCpy $DeleteAppDataCheckboxState 0")));
});

test("the update file needs a signature for every installer", () => {
  const d = mkdtempSync(join(tmpdir(), "latest-"));
  assert.throws(() => latest(d, "1.0.0", "https://x", new Date(0)), /no installer/);
  writeFileSync(join(d, "BHRAM_1.0.0_x64-setup.exe"), "");
  assert.throws(() => latest(d, "1.0.0", "https://x", new Date(0)), /not signed/);
  writeFileSync(join(d, "BHRAM_1.0.0_x64-setup.exe.sig"), "SIG\n");
  writeFileSync(join(d, "BHRAM.app.tar.gz"), "");
  writeFileSync(join(d, "BHRAM.app.tar.gz.sig"), "MAC");
  const r = latest(d, "1.0.0", "https://x/v1/", new Date(0)) as { platforms: Record<string, { url: string; signature: string }> };
  assert.deepEqual(Object.keys(r.platforms).sort(), ["darwin-aarch64", "darwin-x86_64", "windows-x86_64"]);
  assert.deepEqual(r.platforms["windows-x86_64"], { url: "https://x/v1/BHRAM_1.0.0_x64-setup.exe", signature: "SIG" });
  assert.throws(() => latest(d, "one", "https://x", new Date(0)), /not a version/);
});

test("a release stops while a part does not reach the network", () => {
  const view = readFileSync(new URL("../apps/desktop/src-tauri/src/view.rs", import.meta.url), "utf8");
  const unfinished = /pub const READY: Ready = Ready \{[\s\S]*?: false[\s\S]*?\};/.test(view);
  const r = spawnSync(process.execPath, [fileURLToPath(new URL("build.ts", import.meta.url)), "--check"], { encoding: "utf8" });
  assert.equal(r.status === 0, !unfinished, r.stderr);
  if (unfinished) assert.match(r.stderr, /No release while a part is not connected/);
});

test("a known weakness is excused only where and as it was read", () => {
  const route = "crates/bhram-privnet/Cargo.lock", lock = readFileSync(new URL(`../${route}`, import.meta.url), "utf8");
  const all = KNOWN.filter((k) => k.lock === route).map((k) => ({ id: k.id, name: k.name, version: k.version, kind: "vulnerable" }));
  assert.deepEqual(judge(route, lock, all), []);
  assert.equal(judge("Cargo.lock", lock, all).length, all.length, "nowhere else");
  assert.match(judge(route, lock, [...all, { id: "RUSTSEC-9", name: "x", version: "1.0.0", kind: "unsound" }]).join(), /RUSTSEC-9/);
  assert.match(judge(route, lock, all.slice(1)).join(), /no longer found/);
  const more = `${lock}\n[[package]]\nname = "new-user"\nversion = "1.0.0"\ndependencies = [\n "rsa 0.9.10",\n]\n`;
  assert.match(judge(route, more, all).join(), /new-user 1.0.0 uses it now/);
  assert.ok(askers(lock, "curve25519-dalek", "5.1.0").length > 0);
  const json = JSON.stringify({ vulnerabilities: { list: [{ advisory: { id: "A" }, package: { name: "a", version: "1.0.0" } }] },
    warnings: { unmaintained: [{ advisory: { id: "B" }, package: { name: "b", version: "1.0.0" } }], yanked: [{ advisory: null, package: { name: "c", version: "1.0.0" } }] } });
  assert.deepEqual([findings(json).bad.map((x) => x.id), findings(json).notes.map((x) => x.id)], [["A", "yanked"], ["B"]]);
  // Our own signatures: the repaired version, in every lock file.
  for (const f of ["../Cargo.lock", "../apps/desktop/src-tauri/Cargo.lock"])
    assert.doesNotMatch(readFileSync(new URL(f, import.meta.url), "utf8"), /name = "curve25519-dalek"\nversion = "(?:[0-4]\.|5\.0\.)/, f);
});
