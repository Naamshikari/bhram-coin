// The window and the app are written in two languages. These tests fail
// when a name or a field exists on one side only.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const read = (p: string): string => readFileSync(new URL(p, import.meta.url), "utf8");
const api = read("../ui/src/api.ts");
const rust = (f: string): string => read(`../src-tauri/src/${f}.rs`);
const camel = (s: string): string => s.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
const sorted = (x: Iterable<string>): string[] => [...x].sort();

test("every command exists on both sides", () => {
  const asked = [...(/export interface Commands \{([\s\S]*?)\n\}/.exec(api)?.[1] ?? "").matchAll(/^ {2}(\w+): \{/gm)].map((m) => m[1] as string);
  const made = [...rust("commands").matchAll(/#\[tauri::command[^\]]*\]\npub (?:async )?fn (\w+)/g)].map((m) => m[1] as string);
  const listed = [...rust("main").matchAll(/commands::(\w+),/g)].map((m) => m[1] as string);
  assert.ok(asked.length > 20);
  assert.deepEqual(sorted(made), sorted(asked));
  assert.deepEqual(sorted(listed), sorted(asked));
});

/** Top-level field names of a TypeScript interface. */
function fields(name: string): string[] {
  const body = new RegExp(`export interface ${name} \\{([\\s\\S]*?)\\n\\}`).exec(api)?.[1];
  assert.ok(body, name);
  return sorted([...body.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/^ {2}(\w+)\??:/gm)].map((m) => m[1] as string));
}
function struct(file: string, name: string): string[] {
  const body = new RegExp(`pub struct ${name} \\{([\\s\\S]*?)\\n\\}`).exec(rust(file))?.[1];
  assert.ok(body, name);
  return sorted([...body.matchAll(/(?:rename = "(\w+)"\)\]\s+)?pub (\w+):/g)].map((m) => m[1] ?? camel(m[2] as string)));
}

test("every value has the same fields on both sides", () => {
  for (const n of ["View", "NodeView", "NetworkView", "EarnView", "ValidatorView", "NeedView", "LockWarning", "LockView", "BudgetView", "Ready", "PrivateView", "RecoveryView", "Takeover", "ProgramView", "CodeView", "AssetView", "CallView", "SafeView", "SafeLeaving", "SwapBook", "SwapView", "SwapOutcome", "SwapSource", "SwapPlan", "JointOut", "JointView", "Island", "IslandNoteView", "IslandSale", "KeeperView", "IslandSide", "IslandRound", "IslandStep", "OfflineView", "OfflineNote", "OfflineStep", "UpdateView", "Payment", "Preview"])
    assert.deepEqual(struct("view", n), fields(n), n);
  const s = struct("settings", "Settings").filter((f) => f !== "helping");
  assert.deepEqual(sorted([...s, "dataDir", "version", "platform"]), fields("Settings"));
});

test("fixed words are the same on both sides", () => {
  const words = (type: string): string[] => sorted([...(new RegExp(`export type ${type} =([\\s\\S]*?);`).exec(api)?.[1] ?? "").matchAll(/"(\w+)"/g)].map((m) => m[1] as string));
  const list = (name: string): string[] => sorted([...(new RegExp(`pub enum ${name} \\{([\\s\\S]*?)\\n\\}`).exec(rust("view"))?.[1] ?? "").matchAll(/^ {4}(\w+),/gm)].map((m) => (m[1] as string).toLowerCase()));
  assert.deepEqual(list("Phase"), words("NodePhase"));
  assert.deepEqual(list("Kind"), words("PaymentKind"));
  const kinds = (name: string, field: string): string[] => sorted([...(new RegExp(`export interface ${name} \\{[\\s\\S]*?\\n  ${field}: ([^;]*);`).exec(api)?.[1] ?? "").matchAll(/"(\w+)"/g)].map((m) => m[1] as string));
  for (const [rust, name, field] of [["IslandNoteState", "IslandNoteView", "state"], ["IslandSaleState", "IslandSale", "state"], ["IslandStepKind", "IslandStep", "step"], ["SafeStage", "SafeView", "stage"], ["SwapStage", "SwapView", "stage"]] as const) {
    assert.ok(list(rust).length > 2);
    assert.deepEqual(list(rust), kinds(name, field), name);
  }
  assert.deepEqual(list("SwapMove"), words("SwapMove"));
  assert.deepEqual(sorted([...list("PaymentState"), "draft"]), words("PaymentState"));
});

test("what the window draws of a payment is what the app tells", () => {
  const live = read("../ui/src/live.ts"), feed = rust("feed");
  for (const [type, name] of [["Step", "What"], ["Pulse", "Beat"]] as const) {
    const ts = new RegExp(`export type ${type} =([\\s\\S]*?\\));`).exec(live)?.[1] ?? "", rs = new RegExp(`pub enum ${name} \\{([\\s\\S]*?)\\n\\}`).exec(feed)?.[1] ?? "";
    const kinds = [...ts.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/\{ (what: [^}]*)\}/g)].flatMap((m) => {
      const [what, ...rest] = (m[1] as string).split(";").map((x) => x.trim()).filter(Boolean);
      const keys = rest.map((x) => x.split(/\??:/)[0] as string).sort().join();
      return [...(what as string).matchAll(/"(\w+)"/g)].map((k) => `${k[1]}(${keys})`);
    });
    const made = [...rs.replace(/\/\/\/.*|#\[.*\]/g, "").matchAll(/^ {4}(\w+)(?: \{([^}]*)\})?,/gm)].map((m) =>
      `${(m[1] as string).toLowerCase()}(${[...(m[2] ?? "").matchAll(/(\w+):/g)].map((f) => camel(f[1] as string)).sort().join()})`);
    assert.ok(made.length > 2);
    assert.deepEqual(sorted(kinds), sorted(made), type);
  }
});

test("the drawn life of a note is the network's own", async () => {
  const { CLAIM_MS, SETTLE_MS } = await import("../ui/src/times.ts");
  const params = read("../../../crates/bhram-offline/src/params.rs");
  const hours = (name: string): number => Number(new RegExp(`${name}: (\\d+) \\* HOUR,`).exec(params)?.[1]) * 3_600_000;
  assert.equal(CLAIM_MS, hours("claim_grace_ms"));
  assert.equal(SETTLE_MS, hours("settle_ms"));
});

test("nothing of the old networks, servers or scripts is left", () => {
  const src = new URL("../ui/src/", import.meta.url), all = [api, ...["app", "commands", "desk", "link", "main", "node", "runner", "settings", "view"].map(rust),
    ...readdirSync(src, { recursive: true }).filter((f) => String(f).endsWith(".ts")).map((f) => readFileSync(new URL(String(f), src), "utf8")),
    read("../src-tauri/tauri.conf.json")].join("\n");
  for (const old of [/ts\.net/, /tailscale/i, /testnet-[123]\b/, /nullifier/i, /daemon\.mjs/, /witness/i]) assert.doesNotMatch(all, old);
});

test("the window can load nothing from outside", () => {
  const c = JSON.parse(read("../src-tauri/tauri.conf.json")) as { app: { security: { csp: string } }; plugins: { updater: { pubkey: string } } };
  assert.match(c.app.security.csp, /default-src 'none'/);
  assert.doesNotMatch(c.app.security.csp, /https:|\*|unsafe-eval|script-src[^;]*unsafe/);
  assert.equal(c.plugins.updater.pubkey, "", "the owner's key comes from the release settings only");
});

test("every colour and size the style sheet names is defined", () => {
  const css = readFileSync(new URL("../ui/app.css", import.meta.url), "utf8");
  const src = readdirSync(new URL("../ui/src", import.meta.url), { recursive: true, encoding: "utf8" }).filter((f) => f.endsWith(".ts"))
    .map((f) => readFileSync(new URL(`../ui/src/${f.replaceAll("\\", "/")}`, import.meta.url), "utf8")).join("\n");
  const missing = [...new Set([...(css + src).matchAll(/var\((--[\w-]+)\)/g)].map((m) => m[1] ?? ""))].filter((n) => !css.includes(`${n}:`) && !src.includes(`"${n}"`) && !src.includes(`${n}:`));
  assert.deepEqual(missing, []);
});
