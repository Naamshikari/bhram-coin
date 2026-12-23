// What a stolen account, action or package could reach. Each rule here
// closes one way into a release.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { SECRETS, withoutSecrets } from "./overlay.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const flows = readdirSync(`${root}/.github/workflows`).map((f) => ({ f, text: readFileSync(`${root}/.github/workflows/${f}`, "utf8") }));
const lines = flows.flatMap(({ f, text }) => text.split("\n").map((l, i) => ({ at: `${f}:${i + 1}`, l })).filter(({ l }) => !l.trim().startsWith("#")));

test("actions are official and named by the hash of their content", () => {
  const uses = lines.filter(({ l }) => /\buses:/.test(l));
  assert.ok(uses.length > 10);
  for (const { at, l } of uses) assert.match(l, /uses: actions\/[a-z-]+@[0-9a-f]{40} # v\d+\.\d+\.\d+$/, at);
});

test("a workflow may read; only the release job may write, and only drafts", () => {
  for (const { f, text } of flows) assert.match(text, /^permissions:\n  contents: read\n/m, f);
  const more = lines.filter(({ l }) => /:\s*write\b/.test(l));
  assert.deepEqual(more.map(({ l }) => l.trim()), ["contents: write"]);
  const release = flows.find(({ f }) => f === "desktop.yml")!.text.split("\n  release:\n")[1]!;
  assert.match(release, /^    if: startsWith\(github\.ref, 'refs\/tags\/v'\)$/m);
  assert.match(release, /contents: write/);
  assert.match(release, /gh release create .* --draft --verify-tag/);
});

test("no release without the proofs of the contracts", () => {
  const flow = flows.find(({ f }) => f === "desktop.yml")!.text;
  assert.match(flow.split("\n  release:\n")[1]!, /^    needs: \[test, build\]$/m);
  const step = flow.split("\n  test:\n")[1]!.split("\n  build:\n")[0]!.split(/\n(?= {6}- )/).find((s) => s.includes("--test prove --test parts -- --ignored"));
  assert.ok(step);
  assert.doesNotMatch(step, /continue-on-error|\|\|/);
  // Without this word they would not run; without z3 they fail.
  const tests = readFileSync(`${root}/crates/bhram-lang/tests/prove.rs`, "utf8").split("#[test]").slice(1);
  assert.ok(tests.length >= 5);
  for (const t of tests) assert.match(t, /^\n#\[ignore = "needs z3"\]\nfn [\s\S]*need_z3\(\);/);
  const parts = readFileSync(`${root}/crates/bhram-lang/tests/parts.rs`, "utf8");
  assert.equal(parts.match(/#\[ignore = "needs z3"\]\nfn \w+\(\) \{\n {4}need_z3\(\);/g)?.length, 4);
});

test("no workflow runs code of strangers with rights, or keeps the token", () => {
  for (const { at, l } of lines) assert.doesNotMatch(l, /pull_request_target|workflow_run|curl .*\| *(ba)?sh|issue_comment/, at);
  for (const { f, text } of flows) {
    const outs = text.match(/uses: actions\/checkout@/g)?.length ?? 0;
    assert.equal(text.match(/persist-credentials: false/g)?.length ?? 0, outs, f);
  }
});

test("secrets exist for version tags only and inside one step", () => {
  const all = lines.filter(({ l }) => /\bsecrets[.[]/.test(l));
  assert.ok(all.length >= 9);
  const flow = flows.find(({ f }) => f === "desktop.yml")!.text;
  for (const { at, l } of all) {
    assert.ok(at.startsWith("desktop.yml"), at);
    // Ten spaces: the environment of a step. A job's has six.
    assert.match(l, /^ {10}[A-Z_]+: \$\{\{/, at);
    const step = flow.split(/\n(?= {6}- )/).find((s) => s.includes(l))!;
    assert.ok(l.includes("startsWith(github.ref, 'refs/tags/v') &&") || /^ {8}if: .*&& startsWith\(github\.ref, 'refs\/tags\/v'\)$/m.test(step), at);
    // Whatever reaches the build has to be known to the filter below.
    const name = /secrets\.(\w+)/.exec(l)![1]!;
    assert.ok(SECRETS.includes(name) || ["APPLE_SIGNING_IDENTITY", "APPLE_TEAM_ID"].includes(name), name);
  }
});

test("compilers, package scripts and fetched tools never see a key", () => {
  const env = Object.fromEntries([...SECRETS, "PATH"].map((k) => [k, "x"]));
  assert.deepEqual(withoutSecrets(env), { PATH: "x" });
  const build = readFileSync(`${root}/packaging/build.ts`, "utf8");
  // Two calls get the full environment: Apple's bundler and the signer.
  const full = build.split("\n").filter((l) => /\brun\(.*process\.env\)/.test(l)).map((l) => l.trim());
  assert.equal(full.length, 2);
  assert.equal(full[0], 'if (mac) run("npx", make, app, process.env);');
  assert.match(full[1]!, /run\("npx", \["tauri", "signer", "sign", "--app-version", version, p\], app, process\.env\);$/);
});

test("every package comes from the public registry with a checksum", () => {
  for (const f of ["Cargo.lock", "fuzz/Cargo.lock", "apps/desktop/src-tauri/Cargo.lock"]) {
    for (const p of readFileSync(`${root}/${f}`, "utf8").split("[[package]]").slice(1)) {
      const source = /^source = "(.*)"$/m.exec(p)?.[1];
      if (!source) continue;
      assert.equal(source, "registry+https://github.com/rust-lang/crates.io-index", p);
      assert.match(p, /^checksum = "[0-9a-f]{64}"$/m);
    }
  }
  const lock = JSON.parse(readFileSync(`${root}/apps/desktop/package-lock.json`, "utf8")) as { packages: Record<string, { resolved?: string; integrity?: string }> };
  for (const [name, p] of Object.entries(lock.packages)) {
    if (!name) continue;
    assert.ok(p.resolved?.startsWith("https://registry.npmjs.org/"), name);
    assert.match(p.integrity ?? "", /^sha512-/, name);
  }
});

test("compilers have one exact version", () => {
  for (const { f, text } of flows) {
    if (/rustup/.test(text)) assert.match(text, /^  RUST: "\d+\.\d+\.\d+"$/m, f);
    if (/setup-node/.test(text)) assert.match(text, /^  NODE: "\d+\.\d+\.\d+"$/m, f);
  }
});
