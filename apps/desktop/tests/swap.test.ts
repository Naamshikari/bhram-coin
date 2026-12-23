// The balance swap: with the switch off it is nowhere, with it on it never asks
// for a yes without the numbers. docs/SWAP.md, section 9.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import type { Page } from "playwright-core";
import { preview } from "../scripts/browser.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
let s: Awaited<ReturnType<typeof preview>>;
before(async () => { s = await preview(4183, true); });
after(async () => { await s?.close(); });
async function open(query: string, run: (p: Page) => Promise<void>): Promise<void> {
  const page = await s.browser.newPage({ viewport: { width: 1000, height: 700 }, reducedMotion: "reduce" });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(8000);
  try {
    await page.goto(`${s.url}?wallet=open&pays=1&all=1&${query}`);
    await page.locator("nav").getByRole("button", { name: "Balance swap", exact: true }).click();
    await run(page);
    assert.deepEqual(errors, []);
    assert.ok(await page.evaluate(() => { const m = document.querySelector("main"); return !m || m.scrollWidth <= m.clientWidth + 1; }), "scrolls sideways");
  } finally { await page.close(); }
}
const press = (p: Page, name: string): Promise<void> => p.getByRole("button", { name, exact: true }).click();

test("switched off, no word of it is in the window; switched on, it is", () => {
  const built = (on: string): string => {
    const env = { ...process.env, BHRAM_SWAP: on };
    execFileSync(process.execPath, ["scripts/build.ts"], { cwd: root, env });
    return ["app.js", "app.css", "index.html"].map((f) => readFileSync(`${root}/dist/${f}`, "utf8")).join("\n");
  };
  const words = /swap_list|swap_plan|Balance swap|steady side|swing side|\.outcomes/i;
  assert.match(built("1"), words);
  // Last, so that the off window is what stays in dist.
  assert.doesNotMatch(built("0"), words);
  const plain = { ...process.env };
  delete plain["BHRAM_SWAP"];
  execFileSync(process.execPath, ["scripts/build.ts"], { cwd: root, env: plain });
  assert.doesNotMatch(readFileSync(`${root}/dist/app.js`, "utf8"), words, "off is what you get without asking");
});

test("the app's own switch is off unless asked for", () => {
  const cargo = readFileSync(`${root}/src-tauri/Cargo.toml`, "utf8");
  assert.match(cargo, /^swap = \["bhram-wallet\/swap", "bhram-lang\/swap"\]$/m);
  assert.doesNotMatch(cargo, /^default = /m);
  const main = readFileSync(`${root}/src-tauri/src/main.rs`, "utf8");
  for (const c of ["swap_list", "swap_plan"]) assert.match(main, new RegExp(`#\\[cfg\\(feature = "swap"\\)\\]\\n\\s+commands::${c},`));
});

test("a new swap shows what a fall costs before it can be offered", () => open("", async (p) => {
  await press(p, "New swap");
  const fill = async (margin: string): Promise<void> => {
    for (const [l, v] of [["Address of the other side", "bhr1x"], ["Currency", "USD"], ["Price of one BHRAM now", "2"], ["Coins that keep their value", "100"], ["Margin of the swing side", margin], ["Price sources", "a b c"]] as const)
      await p.getByLabel(l, { exact: true }).fill(v);
    await press(p, "Show what this means");
  };
  await fill("50");
  await p.getByText("at least as large as the coins").waitFor();
  await fill("100");
  await p.getByText("You keep the value of 200 USD as long as one BHRAM costs at least 1 USD, a fall of 50% from the start.").waitFor();
  await p.getByText("After a fall of 80% you get all 200 BHRAM, and they are worth 80 of your 200 USD.").waitFor();
  await press(p, "Review");
  await p.getByText("Tick the box once you have read the numbers.").waitFor();
  await p.getByLabel("I have read these numbers and can bear the worst of them.").check();
  await press(p, "Review");
  await p.getByRole("button", { name: "Offer it" }).waitFor();
}));

test("whoever joins sees the other side's address and the loss first", () => open("swap=waiting&as=swing", async (p) => {
  await press(p, "Look at it and join");
  const d = p.getByRole("dialog");
  await d.getByText("Anybody can send you an offer.").waitFor();
  await d.getByText("After a fall of 20% you have 75 BHRAM, worth 120 USD. From a fall of 50% on nothing is left for you.").waitFor();
  assert.equal(await d.locator("table.outcomes tbody tr").count(), 4);
  await press(p, "Review");
  await d.getByText("Tick the box").waitFor();
}));

test("every stage offers what can be done and nothing else", async () => {
  for (const [query, there, not] of [
    ["swap=waiting", ["Take the offer back"], ["Look at it and join", "Pay both out"]],
    ["swap=running", ["Pay out of it", "End it early", "End it together"], ["Offer a price", "Say the price"]],
    ["swap=running&as=swing", ["Offer a price", "Add margin", "End it together"], ["End it early"]],
    ["swap=ended&as=source", ["Say the price"], ["End it together"]],
    ["swap=priced", ["Pay both out"], ["End it early"]],
  ] as const) await open(query, async (p) => {
    await p.locator("section.swap").waitFor();
    for (const b of there) assert.equal(await p.getByRole("button", { name: b, exact: true }).count(), 1, `${query}: ${b}`);
    for (const b of not) assert.equal(await p.getByRole("button", { name: b, exact: true }).count(), 0, `${query}: ${b}`);
  });
});

test("ending together hands it to the other wallet", () => open("swap=running", async (p) => {
  await press(p, "End it together");
  await p.getByLabel("BHRAM for the steady side").fill("110");
  await press(p, "Sign");
  await p.getByText("paste it there under Balance swap, Sign with this key").waitFor();
}));

test("without the rules on the network nothing can be offered", () => open("rules=0", async (p) => {
  await p.getByRole("button", { name: "Publish the rules" }).waitFor();
  assert.equal(await p.getByRole("button", { name: "New swap", exact: true }).isVisible(), false);
}));
