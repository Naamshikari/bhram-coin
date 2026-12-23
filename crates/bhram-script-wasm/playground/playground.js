import init, { check, test, format, templates } from "./pkg/bhram_script_wasm.js";

const $ = (id) => document.getElementById(id);
const source = $("source");
const show = (text) => { $("result").textContent = text; };
const bhram = (micro) => {
  const s = micro.padStart(7, "0");
  return `${s.slice(0, -6)}.${s.slice(-6)} BHRAM`;
};
const failure = (r) => r.error.text;

function onCheck() {
  const r = JSON.parse(check(source.value));
  if (!r.ok) return show(failure(r));
  const line = (a) => `  ${a.name}(${a.params.map((p) => `${p.name}: ${p.type}`).join(", ")})\n      cost ${a.cost}, fee at least ${bhram(a.fee)}`;
  show([
    `${r.name} compiles to ${r.bytes} bytes`,
    `package ${r.hash}`,
    `publishing costs ${bhram(r.publish_fee)}`,
    "",
    line(r.create),
    ...r.actions.map(line),
    "",
    "The network refuses any call that breaks one of these:",
    ...r.claims.map((c) => `  ${c}`),
    "",
    r.can_change ? "The code can change after a public waiting time." : "The code can never change.",
  ].join("\n"));
}
function onTest() {
  const r = JSON.parse(test(source.value));
  if (!r.ok) return show(failure(r));
  if (r.tests.length === 0) return show("There are no test blocks in this file.");
  show(r.tests.map((t) => {
    const head = t.failed ? `FAILED  ${t.name}\n  line ${t.failed.line}: ${t.failed.why}` : `ok      ${t.name}`;
    return [head, ...t.trace.map((l) => `  ${l}`)].join("\n");
  }).join("\n\n"));
}
function onFormat() {
  const r = JSON.parse(format(source.value));
  if (!r.ok) return show(failure(r));
  source.value = r.source;
  show("Formatted.");
}

show("Loading...");
await init();
const all = JSON.parse(templates());
for (const t of all) $("template").add(new Option(t.name));
$("template").addEventListener("change", () => {
  source.value = all[$("template").selectedIndex].source;
  onCheck();
});
$("check").addEventListener("click", onCheck);
$("test").addEventListener("click", onTest);
$("format").addEventListener("click", onFormat);
source.value = all[0].source;
onCheck();
