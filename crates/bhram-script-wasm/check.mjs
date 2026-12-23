// node check.mjs: the built module answers like the native one, also for
// source that is built to break it.
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import init, { check, test, format, templates, encode_args as encode } from "./playground/pkg/bhram_script_wasm.js";

await init({ module_or_path: readFileSync(new URL("./playground/pkg/bhram_script_wasm_bg.wasm", import.meta.url)) });
const all = JSON.parse(templates());
assert.equal(all.length, 12);
for (const { name, source } of all) {
  const c = JSON.parse(check(source));
  assert.ok(c.ok, name);
  const t = JSON.parse(test(source));
  assert.ok(t.tests.length > 0 && t.tests.every((t) => t.failed === null), name);
  assert.equal(JSON.parse(format(source)).source, source, name);
  console.log(name.padEnd(14), c.hash);
}
const base = all.find((t) => t.name === "escrow").source;
for (const bad of ["(".repeat(60000), "not ".repeat(30000), "1 + ".repeat(30000), "if true {".repeat(10000), "x.".repeat(9000)]) {
  const r = JSON.parse(check(base.replace("pay(pot, seller);", bad)));
  assert.equal(r.ok, false);
}
const safe = JSON.parse(check(all.find((t) => t.name === "safe").source)).package;
assert.equal(JSON.parse(encode(safe, "deposit", '["5.0 BHRAM"]')).args, "404b4c0000000000");
// Still alive afterwards.
assert.ok(JSON.parse(check(base)).ok);
console.log("ok");
