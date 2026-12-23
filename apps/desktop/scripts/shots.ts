// Take a picture of every screen and state: node scripts/shots.ts <folder>
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "playwright-core";
import { STRANGER } from "../tests/fixtures.ts";
import { preview } from "./browser.ts";

const out = process.argv[2] ?? "shots";
const only = process.argv[3];
const nav = (name: string) => async (p: Page): Promise<void> => { await p.locator("nav").getByRole("button", { name, exact: true }).click(); };
const btn = (p: Page, name: string): Promise<void> => p.getByRole("button", { name, exact: true }).click();
const OTHER = "bhr1p5c8vw3ek0ghzr7td2q9xnm4jl6ysuafy8kqe3xv0wt5hr2dz9mlc7nug4s";
const toReview = async (p: Page): Promise<void> => {
  await nav("Send")(p); await p.getByLabel("To", { exact: true }).fill(OTHER);
  await p.getByLabel("Amount").fill("40"); await btn(p, "Review"); await p.getByText("Check and send").waitFor();
};
const sent = async (p: Page): Promise<void> => { await toReview(p); await btn(p, "Send 40 BHRAM"); await p.getByRole("button", { name: "Done" }).or(p.getByRole("button", { name: "Try again" })).waitFor(); };
const toRecovery = async (p: Page): Promise<void> => { await nav("Settings")(p); await p.locator("main").getByRole("button", { name: "Open", exact: true }).click(); await p.getByRole("heading", { name: "Recovery" }).waitFor(); };
const O = "wallet=open&pays=1";
const A = `${O}&all=1`;
/** Parts that are not joined yet, with the made-up values of the tests. */
const W = `${A}&new=1`;
const toStranger = async (p: Page): Promise<void> => {
  await nav("Send")(p); await p.getByLabel("To", { exact: true }).fill(STRANGER);
  await p.getByLabel("Amount").fill("40"); await btn(p, "Review"); await p.getByText("Check and send").waitFor();
};
const N = "wallet=open&node=nonet&balance=none&net=none";
const SHOTS: [string, string, ((p: Page) => Promise<void>)?][] = [
  ["01-welcome", ""],
  ["02-words", "", (p) => btn(p, "Create a wallet")],
  ["03-check", "", async (p) => { await btn(p, "Create a wallet"); await btn(p, "I have written them down"); await p.getByLabel("Word 4").fill("above"); await p.getByLabel("Word 12").fill("wrong"); await btn(p, "Continue"); await p.getByText("does not match").waitFor(); }],
  ["04-password", "", async (p) => { await btn(p, "Create a wallet"); await btn(p, "I have written them down"); for (const [l, w] of [["Word 4", "about"], ["Word 12", "accident"], ["Word 20", "act"]] as const) await p.getByLabel(l).fill(w); await btn(p, "Continue"); await p.getByText("Choose a password").waitFor(); }],
  ["05-ready", "", async (p) => { await btn(p, "Create a wallet"); await btn(p, "I have written them down"); for (const [l, w] of [["Word 4", "about"], ["Word 12", "accident"], ["Word 20", "act"]] as const) await p.getByLabel(l).fill(w); await btn(p, "Continue"); await p.getByLabel("Password", { exact: true }).fill("correct horse"); await p.getByLabel("Password again").fill("correct horse"); await btn(p, "Create wallet"); await p.getByText("Your wallet is ready").waitFor(); }],
  ["06-restore", "", async (p) => { await btn(p, "I already have a wallet"); await p.getByLabel("Your 24 words").fill("abandon ability able about"); }],
  ["07-unlock", "wallet=locked", async (p) => { await p.getByLabel("Password").fill("nope"); await btn(p, "Unlock"); await p.getByText("not right").waitFor(); }],
  ["08-network-choose", N], ["08-network-join", N, async (p) => { await btn(p, "I have an invitation"); await p.getByLabel("Invitation").fill("bhram-ask:abc"); await p.getByLabel("Your password").fill("correct horse"); await btn(p, "Join network"); await p.getByText("not an invitation").waitFor(); }],
  ["09-network-start", N, (p) => btn(p, "Start a new network")],
  ["10-home", O], ["11-home-empty", "wallet=open"], ["12-home-syncing", `${O}&node=syncing`],
  ["13-home-alone", `${O}&node=alone`], ["14-home-first-sync", "wallet=open&node=looking&balance=none&net=none"], ["15-home-failed", `${O}&node=failed`],
  ["16-payment-details", O, async (p) => { await p.locator(".pay.refused").click(); }],
  ["20-send", O, async (p) => { await nav("Send")(p); await p.getByLabel("To", { exact: true }).fill("bhr1abc"); await p.getByLabel("Amount").fill("40"); await btn(p, "Review"); await p.getByText("not a BHRAM address").waitFor(); }],
  ["21-send-review", O, toReview], ["22-send-pending", `${O}&end=pending`, sent],
  ["23-send-final", O, async (p) => { await sent(p); await p.getByRole("heading", { name: "Sent" }).waitFor(); }],
  ["24-send-refused", `${O}&end=refused`, async (p) => { await sent(p); await p.getByRole("heading", { name: "Not sent" }).waitFor(); }],
  ["30-receive", O, nav("Receive")], ["31-history", O, nav("Ledger")],
  ["40-earn", O, nav("Staking")], ["41-validator", O, async (p) => { await nav("Staking")(p); await btn(p, "Learn more"); }],
  ["43-validator-setup", O, async (p) => { await nav("Staking")(p); await btn(p, "Learn more"); await btn(p, "Set up this computer"); }],
  ["42-bond", `${O}&here=1`, async (p) => { await nav("Staking")(p); await btn(p, "Learn more"); await btn(p, "Post a bond"); }],
  ["43-stake-review", O, async (p) => { await nav("Staking")(p); await btn(p, "Stake"); await p.getByLabel("Amount").fill("250"); await btn(p, "Review"); await p.getByText("Left to spend after").waitFor(); }],
  ["17-pending-details", O, async (p) => { await p.locator(".pay.pending").click(); }],
  ["50-node", O, nav("Nodes")], ["51-node-syncing", `${O}&node=syncing`, nav("Nodes")], ["52-node-alone", "wallet=open&node=alone&net=none", nav("Nodes")],
  ["80-private", A, nav("Shielded")],
  ["81-private-stopped", `${A}&stopped=1`, nav("Shielded")],
  ["82-offline", A, nav("Offline")], ["83-offline-stale", `${A}&fresh=0`, nav("Offline")], ["84-offline-deposit", `${A}&deposit=0`, nav("Offline")],
  ["85-offline-give", A, async (p) => { await nav("Offline")(p); await btn(p, "Give"); await p.getByLabel("Their message").fill("bhrn1request"); await btn(p, "Continue"); await p.getByText("481 906").waitFor(); }],
  ["86-offline-accept", A, async (p) => { await nav("Offline")(p); await btn(p, "Accept"); await p.getByLabel("Amount you are owed").fill("20"); await btn(p, "Make a request"); await p.getByText("Show them this first.").waitFor(); }],
  ["87-island", A, async (p) => { await nav("Offline")(p); await btn(p, "Island"); }],
  ["87-island-keeper", `${A}&keeper=1`, async (p) => { await nav("Offline")(p); await btn(p, "Island"); await p.locator("main").evaluate((m) => { m.scrollTop = 700; }); }],
  ["87-island-round", A, async (p) => { await nav("Offline")(p); await btn(p, "Island"); await btn(p, "Ask keepers"); await p.getByText("Seat 4").waitFor(); }],
  ["87-island-find", A, async (p) => { await nav("Offline")(p); await btn(p, "Island"); await btn(p, "Find an island"); await p.getByLabel("Island number").fill("15"); await btn(p, "Look"); await p.getByText("Do you know these seven?").waitFor(); }],
  ["88-zones", A, nav("Zones")], ["89-zones-move", A, async (p) => { await nav("Zones")(p); await btn(p, "Move coins"); }],
  ["90-budgets", A, nav("Limits")], ["91-new-budget", A, async (p) => { await nav("Limits")(p); await btn(p, "New limit"); }],
  ["92-safe", A, nav("Vault")], ["92-safe-leaving", `${A}&safe=ask`, nav("Vault")], ["92-safe-ready", `${A}&safe=over`, nav("Vault")], ["92-safe-fetch", `${A}&safe=fetch`, nav("Vault")], ["92-safe-dispute", `${A}&safe=dispute`, nav("Vault")], ["92-safe-recovery", `${A}&safe=r-ask`, nav("Vault")], ["93-programs", A, nav("Contracts")],
  ["93-program-open", A, async (p) => { await nav("Contracts")(p); await p.locator("main").getByRole("button", { name: "Open", exact: true }).nth(1).click(); }],
  ["93-program-use", A, async (p) => { await nav("Contracts")(p); await p.locator("main").getByRole("button", { name: "Open", exact: true }).nth(1).click(); await btn(p, "Give"); }],
  ["93-program-review", A, async (p) => { await nav("Contracts")(p); await p.locator("main").getByRole("button", { name: "Open", exact: true }).first().click(); await btn(p, "Release"); await btn(p, "Review"); await p.getByText("You give at most").waitFor(); }],
  ["93-program-start", A, async (p) => { await nav("Contracts")(p); await btn(p, "New contract"); await btn(p, "Continue"); await p.getByRole("heading", { name: "Start Escrow" }).waitFor(); }],
  ["b0-core-start", `${A}&safe=none`], ["b1-safe-day", `${A}&safe=none`, (p) => btn(p, "Start your vault")],
  ["b2-safe-second", `${A}&safe=none`, async (p) => { await btn(p, "Start your vault"); await btn(p, "Continue"); }],
  ["b3-safe-words", `${A}&safe=none`, async (p) => { await btn(p, "Start your vault"); await btn(p, "Continue"); await btn(p, "Make the words"); await p.locator(".words li").first().waitFor(); }],
  ["b4-safe-heir", `${A}&safe=none`, async (p) => { await btn(p, "Start your vault"); await btn(p, "Continue"); await btn(p, "Use an address"); await p.getByLabel("Recovery address").fill(OTHER); await btn(p, "Continue"); }],
  ["b5-safe-poor", `${A}&empty=1`, nav("Vault")], ["b6-list", A, async (p) => { await nav("Settings")(p); await p.getByLabel("Lock automatically").click(); }],
  ["b7-receive", A, nav("Receive")],
  ["a0-pocket", `${W}&pocket=raise`, nav("Limits")], ["a1-pocket-wait", W, async (p) => { await toStranger(p); }],
  ["a1-pocket-waiting", W, async (p) => { await toStranger(p); await p.getByLabel("This address looks like").check(); await btn(p, "Start the wait of 30 minutes"); await p.getByText("Waiting to leave").waitFor(); }],
  ["a2-heir", W, async (p) => { await nav("Vault")(p); await p.getByText("Your heir").scrollIntoViewIfNeeded(); }], ["a2-heir-asked", `${W}&heir=asked`, nav("Vault")],
  ["a3-trap", `${W}&trap=1`], ["a3-parts", `${W}&trap=1`, async (p) => { await nav("Nodes")(p); await p.locator("main").evaluate((m) => { m.scrollTop = m.scrollHeight; }); }],
  ["a4-rules-unknown", `${W}&rule=unknown`, async (p) => { await nav("Nodes")(p); await p.locator("main").evaluate((m) => { m.scrollTop = m.scrollHeight; }); }],
  ["a4-update", `${W}&update=1&newer=1&rule=unknown`, async (p) => { await nav("Settings")(p); await btn(p, "Check now"); await btn(p, "Install"); }],
  ["a5-pieces", W, async (p) => { await nav("Staking")(p); await p.getByText("Keeping the records").evaluate((e) => e.scrollIntoView()); }],
  ["a7-armed", W, nav("Send")], ["a7-armed-lock", W, async (p) => { await nav("Send")(p); await btn(p, "Lock money for a shop"); await p.getByLabel("The shop's address").fill(OTHER); await p.getByLabel("At most").fill("50"); await p.getByRole("dialog").getByRole("button", { name: "Review" }).click(); await p.getByText("Everyone can see this").waitFor(); }],
  ["a6-slip", `${W}&end=pending&upto=450`, sent], ["a6-slip-final", W, async (p) => { await sent(p); await p.getByText("Final 0.66").waitFor(); }],
  ["94-recovery", A, (p) => toRecovery(p)],
  ["94-recovery-running", `${A}&takes=1`, async (p) => { await toRecovery(p); }],
  ["94-recovery-new", A, async (p) => { await toRecovery(p); await btn(p, "Recover a wallet"); await p.getByLabel("The 24 words").fill("abandon ".repeat(24)); await btn(p, "Review"); await p.getByRole("button", { name: "Start the seven days" }).waitFor(); }],
  ["94-recovery-alarm", `${A}&taken=waiting`], ["94-recovery-stop", `${A}&taken=waiting`, async (p) => { await btn(p, "Open recovery"); }],
  ["73-settings-tor", O, async (p) => { await nav("Settings")(p); await p.getByLabel("Connection").selectOption("tor"); await p.getByLabel("Node to ask").waitFor(); }],
  ["74-settings-end", O, async (p) => { await nav("Settings")(p); await p.locator("main").evaluate((m) => { m.scrollTop = m.scrollHeight; }); }],
  ["53-node-end", O, async (p) => { await nav("Nodes")(p); await p.locator("main").evaluate((m) => { m.scrollTop = m.scrollHeight; }); }],
  ["18-home-stalled", `${O}&node=stalled`],
  ["70-settings", A, nav("Settings")],
  ["71-reveal", O, async (p) => { await nav("Settings")(p); await btn(p, "Show"); await p.getByLabel("Password", { exact: true }).fill("x"); await btn(p, "Show words"); await p.getByText("two minutes").waitFor(); }],
  ["72-split", O, async (p) => { await nav("Settings")(p); await btn(p, "Make parts"); await p.locator("dialog").getByLabel("Password").fill("x"); await p.locator("dialog").getByRole("button", { name: "Make parts" }).click(); await p.getByText("Part 1").waitFor(); }],
];
const SIZES: [string, number, number][] = [["1400x900", 1400, 900], ["1000x700", 1000, 700]];
if (process.argv.includes("--small")) SIZES.push(["500x350-at-200", 500, 350]);

const s = await preview(41_000 + process.pid % 2_000);
try {
  for (const [size, width, height] of SIZES) {
    mkdirSync(join(out, size), { recursive: true });
    for (const [name, query, act] of SHOTS) {
      if (only && !only.startsWith("--") && !new RegExp(only).test(name)) continue;
      const page = await s.browser.newPage({ viewport: { width, height }, deviceScaleFactor: width < 600 ? 2 : 1 });
      page.on("pageerror", (e) => { console.error(name, e.message); process.exitCode = 1; });
      await page.goto(`${s.url}?${query}`); await page.waitForSelector("h1");
      if (act) await act(page);
      await page.waitForTimeout(260);
      const wide = await page.evaluate(() => { const m = document.querySelector("main"); return document.documentElement.scrollWidth > innerWidth || (m !== null && m.scrollWidth > m.clientWidth + 1); });
      if (wide) { console.error(`${size} ${name}: scrolls sideways`); process.exitCode = 1; }
      await page.screenshot({ path: join(out, size, `${name}.png`) });
      await page.close();
    }
  }
} finally { await s.close(); }
