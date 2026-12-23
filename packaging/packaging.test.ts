import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { latest } from "./latest.ts";
import { overlay } from "./overlay.ts";

test("without keys: no updates, no signing, and it still builds", () => {
  const plain = { bundle: { externalBin: ["binaries/bhram", "binaries/bhram-route"], macOS: { signingIdentity: "-" } } };
  assert.deepEqual(overlay({}), plain);
  assert.deepEqual(overlay({ BHRAM_UPDATE_URL: " " }), plain);
});

test("half a set of keys stops the build", () => {
  assert.throws(() => overlay({ BHRAM_UPDATE_PUBKEY: "k" }), /BHRAM_UPDATE_URL, TAURI_SIGNING_PRIVATE_KEY missing/);
  assert.throws(() => overlay({ APPLE_ID: "a" }), /notarisation/);
  assert.throws(() => overlay({ BHRAM_UPDATE_PUBKEY: "k", BHRAM_UPDATE_URL: "http://x", TAURI_SIGNING_PRIVATE_KEY: "s" }), /https/);
});

test("with keys: signed updates", () => {
  const o = overlay({ BHRAM_UPDATE_PUBKEY: "k", BHRAM_UPDATE_URL: "https://x/latest.json", TAURI_SIGNING_PRIVATE_KEY: "s", BHRAM_WINDOWS_THUMBPRINT: "AB" });
  assert.equal((o["bundle"] as Record<string, unknown>)["createUpdaterArtifacts"], true);
  assert.equal((o["plugins"] as { updater: Record<string, unknown> }).updater["requireSignedVersion"], true, "an old version under a new number");
  assert.ok(!JSON.stringify(o).includes('"s"'), "the private key never reaches a file");
});

test("the Windows installer asks for no administrator and never deletes a wallet", () => {
  const read = (p: string): string => readFileSync(new URL(p, import.meta.url), "utf8");
  const c = JSON.parse(read("../apps/desktop/src-tauri/tauri.conf.json")) as { bundle: { windows: { nsis: Record<string, string> } } };
  assert.equal(c.bundle.windows.nsis["installMode"], "currentUser");
  const hooks = read("windows/hooks.nsh").split("\n").filter((l) => !l.trim().startsWith(";"));
  const gone = hooks.filter((l) => /RmDir|Delete /i.test(l)).map((l) => l.trim());
  assert.ok(gone.length > 4);
  for (const l of gone) assert.doesNotMatch(l, /\*|wallet|\.bhram|guard|phone/, l);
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
