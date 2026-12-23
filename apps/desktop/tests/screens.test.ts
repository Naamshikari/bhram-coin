// The real window in a real browser, with the stand-in app behind it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import type { Page } from "playwright-core";
import { preview } from "../scripts/browser.ts";
import { ARMED_SAYS, HEIR, SAFE, STRANGER } from "./fixtures.ts";

let s: Awaited<ReturnType<typeof preview>>;
before(async () => { s = await preview(20_000 + process.pid % 20_000); });
after(async () => { await s?.close(); });

const OTHER = "bhr1p5c8vw3ek0ghzr7td2q9xnm4jl6ysuafy8kqe3xv0wt5hr2dz9mlc7nug4s";
async function open(query: string, run: (p: Page) => Promise<void>, size = { width: 1000, height: 700 }): Promise<void> {
  const page = await s.browser.newPage({ viewport: size, reducedMotion: "reduce" });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(8000);
  try {
    await page.goto(`${s.url}?${query}`);
    await page.waitForSelector("h1");
    await run(page);
    assert.deepEqual(errors, []);
    const broken = await page.evaluate(() => [...document.images].filter((i) => i.complete && !i.naturalWidth).map((i) => i.src));
    assert.deepEqual(broken, [], "every picture is there");
  } finally { await page.close(); }
}
const go = (p: Page, name: string): Promise<void> => p.locator("nav").getByRole("button", { name, exact: true }).click();
const press = (p: Page, name: string): Promise<void> => p.getByRole("button", { name, exact: true }).click();

const NUMBER = "7C1E 90AB 44D2 F3E8 0B6A 5519 C7D0 2E8F";
/** The window prints the lines the wallet wrote. What they say of each action
 * is tested where they are written, in bhram-wallet. */
const FOREVER = "This cannot be taken back once it is approved.";
const said = async (p: Page, lines: string[]): Promise<void> => { for (const l of lines) await p.locator("dialog, main").getByText(l, { exact: true }).first().waitFor(); };

test("first run: words first, then checked, then the password", () => open("", async (p) => {
  await press(p, "Create a wallet");
  await p.locator(".words li").first().waitFor();
  const words = await p.locator(".words li").allTextContents();
  assert.equal(words.length, 24);
  assert.equal(await p.locator("input").count(), 0, "no password is asked before the words are safe");
  await press(p, "I have written them down");
  await p.getByLabel("Word 4").fill("wrong");
  await press(p, "Continue");
  await p.getByText("Word 4 does not match").waitFor();
  for (const n of [4, 12, 20]) await p.getByLabel(`Word ${n}`).fill(words[n - 1] ?? "");
  await p.keyboard.press("Enter");
  await p.getByLabel("Password", { exact: true }).fill("correct horse");
  await p.getByLabel("Password again").fill("correct house");
  await press(p, "Create wallet");
  await p.getByText("The two passwords are different.").waitFor();
  await p.getByLabel("Password again").fill("correct horse");
  await press(p, "Create wallet");
  await press(p, "Open wallet");
  await p.locator("nav").waitFor();
}));

test("a new wallet starts or joins a network before anything else, without typing the password twice", () => open("node=nonet&balance=none&net=none", async (p) => {
  await press(p, "Create a wallet");
  await p.locator(".words li").first().waitFor();
  const words = await p.locator(".words li").allTextContents();
  await press(p, "I have written them down");
  for (const n of [4, 12, 20]) await p.getByLabel(`Word ${n}`).fill(words[n - 1] ?? "");
  await p.keyboard.press("Enter");
  await p.getByLabel("Password", { exact: true }).fill("correct horse");
  await p.getByLabel("Password again").fill("correct horse");
  await press(p, "Create wallet");
  await press(p, "Open wallet");
  await p.getByRole("heading", { name: "Choose your network." }).waitFor();
  assert.equal(await p.locator("nav").count(), 0);
  await press(p, "I have an invitation");
  assert.equal(await p.locator("input").count(), 0);
  await p.getByLabel("Invitation").fill("hello");
  await press(p, "Look at it");
  await p.getByText("This is not an invitation").waitFor();
  await press(p, "Back");
  await press(p, "Start a new network");
  await press(p, "Start network");
  await p.locator("nav").waitFor();
}));

test("an unlocked wallet without a network asks for its password before joining", () => open("wallet=open&node=nonet&balance=none&net=none", async (p) => {
  await press(p, "I have an invitation");
  await p.getByLabel("Invitation").fill("bhram-join:abc.def");
  await press(p, "Look at it");
  // Which network it is comes before the yes.
  await p.getByText(NUMBER).waitFor();
  await p.getByText("who may own all of its first coins").waitFor();
  await p.getByText("There is no official network yet.").waitFor();
  await p.getByLabel("Your password").fill("correct horse");
  await press(p, "Join network");
  await go(p, "Nodes");
  await press(p, "Copy invitation").catch(() => undefined);
  await p.getByRole("button", { name: "Save as file" }).waitFor();
  await p.getByText(NUMBER).waitFor();
}));

test("a locked wallet that was set aside can be used again", () => open("wallet=locked&others=1", async (p) => {
  await p.getByText("Set aside").waitFor();
  await p.getByRole("button", { name: "Use this one" }).waitFor();
}));

test("what only a chosen node says is told as hearsay and gives no orders", () => open("wallet=open&pays=1&all=1&lock=vote&hearsay=1", async (p) => {
  await p.getByText("Nobody here could check that. Ask others before you do anything").waitFor();
  assert.equal(await p.getByText("Leave this computer on").count(), 0);
}));

test("a locked wallet offers to unlock it, never to create one", () => open("wallet=locked", async (p) => {
  assert.equal(await p.getByRole("button", { name: /create/i }).count(), 0);
  assert.equal(await p.evaluate(() => (document.activeElement as HTMLInputElement).type), "password");
  await p.keyboard.type("nope"); await p.keyboard.press("Enter");
  await p.getByRole("alert").getByText("not right").waitFor();
  await p.keyboard.type("correct horse"); await p.keyboard.press("Enter");
  await p.locator("nav").waitFor();
}));

for (const end of ["final", "refused", "pending"] as const)
  test(`sending ends ${end} and says so`, () => open(`wallet=open&pays=1&end=${end}`, async (p) => {
    await go(p, "Send");
    await p.getByLabel("To", { exact: true }).fill(OTHER);
    await p.getByLabel("Amount").fill("40");
    await p.keyboard.press("Enter");
    await said(p, ["Amount", "40 BHRAM", "Fee", "0.001 BHRAM", FOREVER]);
    await press(p, "Send 40 BHRAM");
    if (end === "pending") {
      await p.getByRole("heading", { name: "Waiting for approval" }).waitFor();
      await p.waitForTimeout(1200);
      assert.equal(await p.getByRole("heading", { name: /^(Sent|Not sent)$/ }).count(), 0, "no answer is not an answer");
      await press(p, "Done");
      assert.equal(await p.locator(".pay.pending").count(), 2);
    } else await p.getByRole("heading", { name: end === "final" ? "Sent" : "Not sent", exact: true }).waitFor();
  }));

test("numbers that are not known are never shown", () => open("wallet=open&node=looking&balance=none&net=none", async (p) => {
  await p.getByText("Not checked yet").waitFor();
  assert.doesNotMatch(await p.locator("main").innerText(), /\b0\b/);
  await go(p, "Nodes");
  assert.equal(await p.locator("dl").last().locator("dd").first().innerText(), "—");
}));

test("a part that is not connected says so and offers nothing to press", () => open("wallet=open&pays=1", async (p) => {
  for (const [name, controls] of [["Shielded", 0], ["Offline", 2], ["Zones", 0], ["Vault", 0]] as const) {
    await go(p, name);
    await p.getByText("does not reach the network from this build").waitFor();
    // Offline keeps the two links between its own pages.
    assert.equal(await p.locator("main button, main input").count(), controls, name);
  }
  await go(p, "Settings");
  await p.getByLabel("Connection").selectOption("nym");
  await p.getByText("Your connection was not changed.").waitFor();
  assert.equal(await p.getByLabel("Connection").inputValue(), "direct");
}));

test("Tor asks for a node inside Tor, and going back into the open asks first", () => open("wallet=open&pays=1&all=1", async (p) => {
  await go(p, "Settings");
  const way = p.getByLabel("Connection");
  await way.selectOption("tor");
  await p.getByText("BHRAM never takes another way by itself").waitFor();
  assert.equal(await p.getByLabel("Proxy address").isVisible(), false);
  const onion = `${"b2".repeat(28)}.onion`;
  await p.getByLabel("Address of the node").fill(onion);
  await press(p, "Use this connection");
  await p.getByText("Connecting through Tor").waitFor();
  await way.selectOption("direct");
  await p.getByRole("heading", { name: "Use the normal connection?" }).waitFor();
  await p.getByText("waits until you use Tor again").waitFor();
  await press(p, "Keep Tor");
  await p.getByText("Your connection was not changed.").waitFor();
  assert.equal(await way.inputValue(), "tor");
  await way.selectOption("direct");
  await press(p, "Use normal");
  await p.getByRole("dialog").waitFor({ state: "detached" });
  assert.equal(await way.inputValue(), "direct");
}));

test("others reach the node by Tor or Nym only after the person says so", () => open("wallet=open&pays=1&all=1", async (p) => {
  await go(p, "Nodes");
  const s = p.getByLabel("Let others reach my node by Tor or Nym");
  assert.equal(await s.inputValue(), "", "off at first");
  await p.getByText("They can read the chain and send payments, nothing of yours.").waitFor();
  await s.selectOption({ label: "By both" });
  await p.getByText("Your node's Tor address").waitFor();
  await p.getByText("Nym is getting ready.").waitFor();
  await s.selectOption({ label: "Off" });
  await p.getByText("Your node's Tor address").waitFor({ state: "detached" });
}));

test("a note that was copied can only be refused", () => open("wallet=open&pays=1&all=1", async (p) => {
  await go(p, "Offline");
  await p.getByRole("button", { name: "Accept", exact: true }).click();
  await p.getByLabel("Amount you are owed").fill("20");
  await p.getByRole("button", { name: "Make a request" }).click();
  await p.getByLabel("Their message").fill("copy");
  await p.getByRole("button", { name: "Continue" }).click();
  await p.getByText("already been found twice").waitFor();
  assert.equal(await p.getByRole("button", { name: /accept$/ }).count(), 0);
  await p.getByRole("button", { name: "Refuse" }).click();
  await p.getByText("Nothing was taken.").waitFor();
}));

test("both sides compare the same number before money moves", () => open("wallet=open&pays=1&all=1", async (p) => {
  await go(p, "Offline");
  await p.getByRole("button", { name: "Give", exact: true }).click();
  const tell = async (t: string): Promise<void> => { await p.getByLabel("Their message").fill(t); await p.getByRole("button", { name: "Continue" }).click(); };
  await tell("rubbish");
  await p.getByText("This is not a message for this payment").waitFor();
  await tell("request");
  await p.getByText("481 906").waitFor();
  await p.getByRole("button", { name: "Same number, go on" }).click();
  await tell("answer");
  await p.getByText("cannot be undone").waitFor();
  await p.getByRole("button", { name: "Hand it over" }).click();
  await tell("receipt");
  await p.getByText("They have it.").waitFor();
}));

test("a contract is opened, tried and used only after its effects are shown", () => open("wallet=open&pays=1&all=1", async (p) => {
    await go(p, "Contracts");
    await p.locator("main").getByRole("button", { name: "Open", exact: true }).nth(1).click();
    await p.getByText("Its rules can be replaced after a public waiting time.").waitFor();
    await p.getByRole("button", { name: "Give", exact: true }).click();
    await p.getByRole("button", { name: "Review", exact: true }).click();
    await p.getByText('Fill in "To".').waitFor();
    await p.getByLabel("To", { exact: true }).fill(OTHER);
    await p.getByLabel("N", { exact: true }).fill("12");
    await p.getByRole("button", { name: "Review", exact: true }).click();
    await said(p, ["Amount", "Fee", FOREVER]);
    await p.getByRole("button", { name: "Confirm", exact: true }).click();
    await p.locator("dialog").waitFor({ state: "detached" });
}));

test("someone taking the wallet over is seen on every screen and can be stopped", () => open("wallet=open&pays=1&all=1&taken=waiting", async (p) => {
  for (const name of ["Core", "Send", "Settings"]) { await go(p, name); await p.getByText("Someone is taking this wallet over.").waitFor(); }
  await press(p, "Open recovery");
  await press(p, "Stop it");
  await p.getByRole("dialog").getByRole("button", { name: "Stop it" }).click();
  await p.getByText("Waiting for approval").first().waitFor();
}));

test("a recovery shows whose wallet it is before anything is signed", () => open("wallet=open&pays=1&all=1&takes=1", async (p) => {
  assert.equal(await p.locator(".alarm").isVisible(), false);
  await go(p, "Settings");
  await p.locator("main").getByRole("button", { name: "Open", exact: true }).click();
  await p.getByRole("button", { name: "Bring coins here" }).waitFor();
  await press(p, "Recover a wallet");
  await p.getByLabel("The 24 words").fill("abandon ability");
  await press(p, "Review");
  await p.getByText("There must be 24 words.").waitFor();
  await p.getByLabel("The 24 words").fill("abandon ".repeat(24));
  await press(p, "Review");
  await p.getByRole("dialog").getByText("bhr1p5c8").waitFor();
  await press(p, "Start the seven days");
}));

test("on an island nothing is paid without a look at the amount, and strange keepers are not trusted", () => open("wallet=open&pays=1&all=1", async (p) => {
  await go(p, "Offline"); await press(p, "Island");
  await p.getByText("Not paid yet: 3 of 5 keepers").waitFor();
  await p.getByText("Not safe: five signed, but you never approved this island").waitFor();
  await press(p, "Read a message");
  await p.getByRole("textbox", { name: "Message" }).fill("bhram-island-ask:AAAA");
  await press(p, "Continue");
  await p.getByRole("dialog").getByText("12.5").waitFor();
  await p.getByRole("dialog").getByText("481 906").waitFor();
  await p.getByRole("dialog").locator(".address").waitFor();
  await p.getByRole("button", { name: "Same number, pay", exact: true }).click();
  await p.getByText("Show them this. It is the money.").waitFor();
  await press(p, "Done");
  await press(p, "Find an island");
  await p.getByLabel("Island number").fill("15");
  await press(p, "Look");
  await p.getByText("One person can hold all seven seats").waitFor();
}));

test("both sides can compare the check number of a private address", () => open("wallet=open&pays=1&all=1", async (p) => {
  await go(p, "Shielded");
  await p.getByText("Check number: 5c1e 0d7a b93f 4286 8e14 70cb fd26 a953").waitFor();
  await press(p, "Send privately");
  const to = p.getByLabel("To");
  await to.fill("bhrp2" + "00112233445566778899aabbccddeeff".repeat(3));
  await p.getByText("Check number: 0011 2233 4455 6677 8899 aabb ccdd eeff").waitFor();
  await to.fill("bhr1");
  assert.equal(await p.getByText("Check number: 0011").count(), 0);
}));
test("a stopped private pool says so and offers no private payment", () => open("wallet=open&pays=1&all=1&stopped=1", async (p) => {
  await go(p, "Shielded");
  await p.getByText("The private pool is stopped.").waitFor();
  for (const name of ["Send privately", "Make coins private", "Make public"]) assert.equal(await p.getByRole("button", { name }).isVisible(), false, name);
}));

const VAULT = "wallet=open&pays=1&all=1&safe=";
const sees = async (p: Page, names: string[], not: string[]): Promise<void> => {
  for (const name of names) await p.getByRole("button", { name, exact: true }).waitFor();
  for (const name of not) assert.equal(await p.getByRole("button", { name, exact: true }).count(), 0, name);
};
const RESCUE = "Send everything to the recovery wallet";

test("coins leaving the vault are seen on every screen, before and after the wait, and can be stopped", async () => {
  await open(`${VAULT}ask`, async (p) => {
    await p.locator(".alarm").getByText(/250 BHRAM leave the vault for .* in 19 hours. Not you\? Say no now./).waitFor();
    assert.equal(await p.getByRole("button", { name: "Open recovery" }).isVisible(), false);
    await press(p, "Open vault");
    await sees(p, ["No, keep them in", RESCUE], ["Take coins out", "Let them go", "No, this was not me"]);
    await press(p, "No, keep them in");
    await p.getByRole("dialog").getByRole("button", { name: "No, keep them in" }).click();
    await p.locator("dialog").waitFor({ state: "detached" });
    // The way out to the recovery wallet asks about that wallet first.
    await press(p, RESCUE);
    const d = p.getByRole("dialog");
    await d.getByText("Do you still have the recovery wallet, and only you?").waitFor();
    await d.getByRole("button", { name: "Review" }).click();
    await d.getByText("Tick the box if this is true.").waitFor();
    await d.getByLabel("I can open that wallet, and nobody else can.").check();
    await d.getByRole("button", { name: "Review" }).click();
    await said(p, [FOREVER]);
  });
  await open(`${VAULT}over`, async (p) => {
    await p.locator(".alarm").getByText("The wait is over: 250 BHRAM can leave the vault at any moment. You can still say no.").waitFor();
    await press(p, "Open vault");
    await sees(p, ["No, keep them in", "Let them go"], []);
  });
});

test("a fetch by the recovery key is refused, never answered by sending everything to it", async () => {
  await open(`${VAULT}fetch`, async (p) => {
    await p.locator(".alarm").getByText("Your recovery key wants to take everything from the vault, 18,400 BHRAM, in 6 days. Not you? Say no now.").waitFor();
    await press(p, "Open vault");
    const b = p.locator(".hero .actions").first().getByRole("button");
    assert.equal(await b.first().textContent(), "No, this was not me");
    await sees(p, ["Move with both keys"], [RESCUE]);
    await p.locator(".door-time", { hasText: /days, \d+ h$/ }).waitFor();
  });
});

test("the recovery wallet sees the vault, can say no and can fetch", async () => {
  await open(`${VAULT}r-ask`, async (p) => {
    await p.locator(".alarm").getByText(/The owner's key takes 250 BHRAM .* Not the owner\? Say no now./).waitFor();
    await press(p, "Open vault");
    await p.getByText("You hold the recovery key.").waitFor();
    await sees(p, ["No, this was not the owner", "Start your vault"], [RESCUE, "No, keep them in"]);
  });
  await open(`${VAULT}r-quiet`, async (p) => {
    assert.equal(await p.locator(".alarm").isVisible(), false);
    await go(p, "Vault");
    await press(p, "I lost my main wallet");
    await p.getByRole("dialog").getByText(FOREVER).waitFor();
  });
  await open(`wallet=open&all=1&safe=r-dispute`, async (p) => {
    await go(p, "Vault");
    await p.getByText("The two keys disagree.").waitFor();
    await p.getByText("could not pay the small fee for saying no").waitFor();
    await press(p, "I lost my main wallet");
    await said(p, [FOREVER]);
  });
});

test("both keys together: one device signs, the other looks and signs", async () => {
  await open(`${VAULT}dispute`, async (p) => {
    await go(p, "Vault");
    await press(p, "Move with both keys");
    const d = p.getByRole("dialog");
    await d.getByLabel("To").fill(OTHER);
    await d.getByRole("button", { name: "Review" }).click();
    await said(p, [FOREVER]);
    await d.getByRole("button", { name: "Sign", exact: true }).click();
    await d.getByText("Nothing was sent yet.").waitFor();
    await d.getByText("Picture 1 of 2").waitFor();
    await d.getByText("Picture 2 of 2").waitFor();
    await d.getByRole("button", { name: "Copy text" }).waitFor();
  });
  await open(`${VAULT}none`, async (p) => {
    await go(p, "Vault");
    await press(p, "Sign with this key");
    const d = p.getByRole("dialog");
    await d.getByLabel("Text from the other device").fill("hello");
    await d.getByRole("button", { name: "Look at it" }).click();
    await d.getByText("damaged").waitFor();
    await d.getByLabel("Text from the other device").fill("BHRAM-JOINT:AAAA");
    await d.getByRole("button", { name: "Look at it" }).click();
    await said(p, ["Move a vault with both keys", "18400 BHRAM", FOREVER]);
    await d.getByRole("button", { name: "Sign it" }).click();
    await p.getByText("Both keys signed. It is on its way.").waitFor();
  });
});

test("a vote for the emergency lock sends people online to claim, on every screen", async () => {
  await open("wallet=open&pays=1&all=1&lock=vote", async (p) => {
    await p.getByText("A validator has voted for the network's emergency lock").waitFor();
    await p.getByText("BHRAM is claiming one payment now. Leave this computer on. Take your offline deposit of 1,900 BHRAM back too").waitFor();
    await press(p, "Open offline");
    assert.equal(await p.locator(".alarm").isVisible(), true);
  });
  await open("wallet=open&pays=1&all=1&lock=set&node=alone", async (p) => { await p.getByText("Connect this computer to the internet now and leave it on.").waitFor(); });
  await open("wallet=locked&all=1&lock=vote", async (p) => { await p.getByText("Unlock your wallet now, so that BHRAM can claim them.").waitFor(); });
});

test("a vote for the emergency lock says what it does, needs the word, and can be taken back", () => open("wallet=open&pays=1&validator=active&here=1&lock=vote", async (p) => {
  await go(p, "Staking");
  await p.getByRole("button", { name: "Learn more" }).click();
  await p.getByText("one validator with 14.3% of the weight. More than 66.7% decide.").waitFor();
  await press(p, "Vote for the emergency lock");
  const d = p.getByRole("dialog");
  await d.getByText("It stops ordinary payments for everybody.").waitFor();
  await d.getByText("are lost to those who received them").waitFor();
  await d.getByText("at least 24 hours before it").waitFor();
  await d.getByLabel("Type LOCK").fill("lock");
  await d.getByLabel("Password").fill("correct horse");
  await d.getByRole("button", { name: "Vote" }).click();
  await d.getByText("Type LOCK in capital letters").waitFor();
  await d.getByLabel("Type LOCK").fill("LOCK");
  await d.getByRole("button", { name: "Vote" }).click();
  await p.getByText("You voted in this round.").waitFor();
  await press(p, "Take my vote back");
  await p.getByRole("dialog").getByLabel("Password").fill("correct horse");
  await p.getByRole("dialog").getByRole("button", { name: "Take it back" }).click();
  await p.getByText("You took your vote of this round back.").waitFor();
  assert.equal(await p.getByRole("button", { name: "Vote for the emergency lock" }).isVisible(), false, "once a round");
}));

test("every vault is watched, a recovered wallet's too, with the alarm first", () => open(`${VAULT}quiet&vaults=2`, async (p) => {
  await press(p, "Open vault");
  await p.getByText("that you recovered").waitFor();
  await sees(p, ["No, keep them in"], ["Take coins out"]);
  await p.locator(".hero select").selectOption({ index: 1 });
  await sees(p, ["Take coins out", "Put coins in"], ["No, keep them in"]);
}));

test("a Mac says that it cannot be a keeper and can still pay", () => open("wallet=open&pays=1&all=1&os=macos", async (p) => {
  await go(p, "Offline");
  await p.getByRole("button", { name: "Island" }).click();
  await p.getByText("A Mac cannot be a keeper.").waitFor();
  assert.equal(await p.getByRole("button", { name: "Make a keeper key" }).count(), 0);
  assert.equal(await p.getByRole("button", { name: "Find an island" }).isVisible(), true);
}));

test("a validator is told early that the smallest bond rises, and can add to its bond", async () => {
  await open("wallet=open&pays=1&validator=active&here=1&bond=soon", async (p) => {
    await p.locator(".alarm").getByText("The smallest bond rises to 10,000 BHRAM").waitFor();
    await press(p, "Open validator");
    await press(p, "Post a bond");
    await p.getByRole("dialog").getByText("This is added to your bond.").waitFor();
  });
  await open("wallet=open&pays=1&validator=active&here=1&bond=now", async (p) => { await p.locator(".alarm").getByText("Your bond is 400 BHRAM too small. It counts until").waitFor(); });
  await open("wallet=open&pays=1&validator=active&here=1", async (p) => { assert.equal(await p.locator(".alarm").isVisible(), false); });
});

// Parts that the app cannot feed yet, with the made-up values of fixtures.ts.
const NEW = "wallet=open&pays=1&all=1&new=1";
const ALL = "wallet=open&pays=1&all=1";
const pay = async (p: Page, to: string, n: string): Promise<void> => {
  await go(p, "Send");
  await p.getByLabel("To", { exact: true }).fill(to);
  await p.getByLabel("Amount").fill(n);
  await press(p, "Review");
  await p.getByRole("heading", { name: "Check and send" }).waitFor();
};

test("parts that are not joined to the app are not there at all", () => open("wallet=open&pays=1&all=1", async (p) => {
  await go(p, "Nodes");
  for (const t of ["New rules", "Parts of the network"]) assert.equal(await p.getByRole("heading", { name: t }).isVisible(), false, t);
}));

test("a large first payment waits, is seen, and one press stops it", () => open(NEW, async (p) => {
  await pay(p, STRANGER, "40");
  await p.getByText("If somebody is on the phone telling you to hurry, hang up.").waitFor();
  assert.equal(await p.getByRole("button", { name: "Send 40 BHRAM" }).count(), 0, "no way around the wait");
  await press(p, "Start the wait of 30 minutes");
  await p.getByText("Read each point and tick it").waitFor();
  await p.getByLabel("This address looks like one which you have paid").check();
  await press(p, "Start the wait of 30 minutes");
  await p.getByRole("heading", { name: "Waiting to leave" }).waitFor();
  await p.getByText(/A large first payment to somebody new\. (29|30) minutes left\. Nothing is signed yet\./).waitFor();
  assert.equal(await p.getByRole("button", { name: "Send now" }).count(), 0);
  await press(p, "Stop it");
  await p.getByText("Stopped. Nothing left your wallet.").waitFor();
  assert.equal(await p.getByRole("heading", { name: "Waiting to leave" }).isVisible(), false);
}));

test("a payment above the pocket waits a day, a known payee and a small one do not", () => open(NEW, async (p) => {
  await pay(p, STRANGER, "60");
  await p.getByRole("button", { name: "Start the wait of 24 hours" }).waitFor();
  await pay(p, STRANGER, "5");
  await p.getByText("You have never paid this address before.").waitFor();
  await p.getByRole("button", { name: "Send 5 BHRAM" }).waitFor();
  await pay(p, OTHER, "40");
  await p.getByRole("button", { name: "Send 40 BHRAM" }).waitFor();
}));

test("after the wait nothing leaves by itself", () => open(`${NEW}&pocket=over`, async (p) => {
  await p.getByText("The wait is over. Nothing leaves until you send it.").waitFor();
  await press(p, "Send now");
  const d = p.getByRole("dialog");
  await d.getByLabel(STRANGER).waitFor();
  await d.getByRole("button", { name: "Send", exact: true }).click();
  await d.waitFor({ state: "detached" });
}));

test("the pocket says what is left, what a thief could take, and when a looser setting counts", async () => {
  await open(`${NEW}&pocket=raise`, async (p) => {
    await go(p, "Limits");
    await p.getByText("of 50 in any 24 hours.").waitFor();
    await p.getByText("46.5 BHRAM").waitFor();
    await p.getByText(/your pocket is 900 BHRAM, and a first payment above 10 waits 30 minutes\. Not you\?/).waitFor();
    await press(p, "Change");
    const d = p.getByRole("dialog");
    assert.equal(await d.getByLabel("Can leave in 24 hours").inputValue(), "50");
    assert.equal(await d.getByLabel("It then waits").inputValue(), "1800000");
    await d.getByLabel("It then waits").selectOption({ label: "24 hours" });
    await d.getByRole("button", { name: "Change", exact: true }).click();
    // The vault holds the limit, so its change is signed.
    await d.getByText("Can leave in 24 hours at once").waitFor();
    await d.getByRole("button", { name: "Change", exact: true }).click();
    await p.getByText("Waiting for approval").first().waitFor();
  });
  await open(`${ALL}&pocket=raise`, async (p) => {
    await go(p, "Limits");
    await press(p, "Keep it as it is");
    await p.getByRole("dialog").getByRole("button", { name: "Keep it" }).click();
    await p.getByText("your pocket is 900 BHRAM").waitFor({ state: "hidden" });
  });
  await open(`${ALL}&safe=none`, async (p) => {
    await go(p, "Limits");
    await press(p, "Change");
    await p.getByRole("dialog").getByLabel("Can leave in 24 hours").fill("20");
    await p.getByRole("dialog").getByRole("button", { name: "Change", exact: true }).click();
    await p.getByText("of 20 in any 24 hours.").waitFor();
  });
  await open(`${NEW}&pocket=spare`, async (p) => {
    await go(p, "Limits");
    await p.getByText("120 BHRAM lie outside the vault").waitFor();
    await press(p, "Put it in the vault");
    await p.getByRole("dialog").getByText("120 BHRAM").waitFor();
  });
});

test("an heir is named, asks after a year, and is sent away by a sign of life", async () => {
  await open(`${NEW}&heir=none`, async (p) => {
    await go(p, "Vault");
    await p.getByText("Nobody is named.").waitFor();
    await press(p, "Name an heir");
    await p.getByRole("dialog").getByLabel("Address of the heir").fill(HEIR);
    await p.getByRole("dialog").getByRole("button", { name: "Review" }).click();
    await p.getByRole("button", { name: "Name them" }).waitFor();
  });
  await open(`${NEW}&heir=asked`, async (p) => {
    await p.locator(".alarm").getByText(/Your heir has asked for everything in your vault, 18,400 BHRAM\..*You are here\? Say so now\./).waitFor();
    await p.locator(".alarm").getByRole("button", { name: "Open vault" }).click();
    await press(p, "I am here");
    await p.getByRole("dialog").getByRole("button", { name: "I am here" }).click();
  });
  await open(`${NEW}&heir=mine`, async (p) => {
    assert.equal(await p.locator(".alarm").isVisible(), false, "the heir is not warned of himself");
    await go(p, "Vault");
    await p.getByText("You are the heir. The owner is").waitFor();
    await sees(p, ["Ask for everything"], ["I am here", "Take coins out", "Put coins in"]);
  });
});

test("a vote for new rules shows what they change and needs the password; ready is a second yes", async () => {
  await open(NEW, async (p) => {
    await go(p, "Nodes");
    await p.getByRole("heading", { name: "New rules for Contracts" }).waitFor();
    await p.getByText("42.9% of the bonds want it, 14.3% are ready. More than 66.7% decide.").waitFor();
    await press(p, "Vote for it");
    const d = p.getByRole("dialog");
    await d.getByText("Contracts: version 1 becomes 2").waitFor();
    await d.getByText("no rule can name a person or a coin").waitFor();
    await d.getByRole("button", { name: "Vote", exact: true }).click();
    await d.getByText("That password is not right.").waitFor();
    await d.getByLabel("Password").fill("correct horse");
    await d.getByRole("button", { name: "Vote", exact: true }).click();
    await p.getByText("You voted for it.").waitFor();
    await sees(p, [], ["Vote for it", "This computer is ready", "Take my vote back"]);
  });
  await open(`${NEW}&rule=watch`, async (p) => { await go(p, "Nodes"); await p.getByText("New rules for Contracts").waitFor(); await sees(p, [], ["Vote for it", "This computer is ready"]); });
  await open(`${NEW}&rule=repair`, async (p) => {
    await go(p, "Nodes");
    await p.getByRole("heading", { name: "Repair of Shielded" }).waitFor();
    await press(p, "Vote for it");
    await p.getByRole("dialog").getByText("Do not vote for what you cannot read.").waitFor();
  });
});

test("rules that this program does not know are said on every screen, and an update is never installed without a yes", async () => {
  await open(`${NEW}&rule=unknown&update=1&newer=1`, async (p) => {
    await p.locator(".alarm").getByText("this version of BHRAM does not know them").waitFor();
    await p.locator(".alarm").getByRole("button", { name: "See the rules" }).click();
    await sees(p, ["Look for an update"], ["This computer is ready"]);
    await press(p, "Look for an update");
    await p.getByText("Without an update it stops on that day").waitFor();
    await press(p, "Check now");
    await press(p, "Install");
    const d = p.getByRole("dialog");
    await d.getByRole("heading", { name: "Install this update?" }).waitFor();
    await d.getByText("Contracts may hold more kinds of coins.").waitFor();
    await d.getByText("does not know them").waitFor();
    await d.getByRole("button", { name: "Not now" }).click();
    await d.waitFor({ state: "detached" });
  });
  await open("wallet=open&pays=1&update=1", async (p) => {
    await go(p, "Settings");
    await press(p, "Check now");
    await p.getByText("This is the newest version.").waitFor();
    assert.equal(await p.getByRole("button", { name: "Install", exact: true }).isVisible(), false);
  });
});

test("a stopped part is seen on Core and explained on Nodes", async () => {
  await open(`${NEW}&trap=1`, async (p) => {
    await p.getByText("Shielded is stopped.").waitFor();
    await p.getByText("812 BHRAM more today, for everybody together").waitFor();
    await press(p, "See more");
    await p.getByText("Trap opened. Somebody proved that it can be broken").waitFor();
    await p.getByText("Stopped at block 48,190").waitFor();
    assert.equal(await p.getByText("Running, trap closed").count(), 3);
    await p.getByText("is paid 2,150 BHRAM").waitFor();
  });
  // As the app tells it today: the pool only, and no word about a way out.
  await open("wallet=open&pays=1&all=1&stopped=1", async (p) => {
    await p.getByText("Its two independent checks disagreed about a proof. Nothing goes in or out for now").waitFor();
    await press(p, "See more");
    assert.equal(await p.getByText("trap").count(), 0);
  });
});

test("the duty shows the pieces that are really here and who answers", async () => {
  await open(NEW, async (p) => {
    await go(p, "Staking");
    await p.getByText("Your stake keeps 8.").waitFor();
    assert.equal(await p.locator(".pieces .cell.on").count(), 8);
    assert.equal(await p.locator(".pieces .cell").count(), 96);
    await p.getByText("1,144, 93.0 MB").waitFor();
    await go(p, "Nodes");
    await p.getByText("1,144 pieces, 93.0 MB").waitFor();
  });
  await open(`${NEW}&duty=off`, async (p) => {
    await go(p, "Staking");
    await p.getByText("Nobody answers for one of your stakes, so it earns nothing.").waitFor();
    await press(p, "Let this computer answer");
    await p.getByRole("dialog").getByRole("button", { name: "Let it answer" }).click();
    await p.getByText("Nobody answers for one of your stakes").waitFor({ state: "hidden" });
    await p.getByText("Your stake keeps 8.").waitFor();
  });
  await open(`${NEW}&duty=moved`, async (p) => {
    await go(p, "Staking");
    await p.getByText("Another computer answers for one of your stakes. If you no longer use that one, the stake earns nothing.").waitFor();
    assert.equal(await p.getByRole("button", { name: "Let this computer answer" }).isVisible(), true);
    assert.equal(await p.locator(".pieces").isVisible(), false);
  });
  await open("wallet=open", async (p) => { await go(p, "Staking"); assert.equal(await p.getByText("Keeping the records").isVisible(), false); });
});

test("a payment of the new vote shows each vote as it came, and no block", () => open(NEW, async (p) => {
  await pay(p, OTHER, "5");
  await press(p, "Send 5 BHRAM");
  await p.getByRole("heading", { name: "Sent" }).waitFor();
  await p.getByText("Final 0.66 seconds after you signed").waitFor();
  // One comes after the end. It is shown, and the time stays.
  await p.getByText("6 of 7 signed, more than two thirds of the vote").waitFor();
  await p.getByText("Final 0.66 seconds after you signed").waitFor();
  assert.equal(await p.locator(".half.up .lit").count(), 7);
  assert.equal(await p.locator(".half.up.on").count(), 6, "the silent one stays dark");
  assert.equal(await p.getByText(/^Block \d/).count(), 0);
}));

test("money is locked for a shop only after the wallet said what everyone sees, and one price is signed", async () => {
  await open(NEW, async (p) => {
    await go(p, "Send");
    await press(p, "Lock money for a shop");
    const d = p.getByRole("dialog");
    await d.getByLabel("The shop's address").fill(OTHER);
    await d.getByLabel("At most").fill("50");
    assert.equal(await d.getByLabel("Comes back after").inputValue(), "7200000");
    await d.getByRole("button", { name: "Review" }).click();
    for (const t of ARMED_SAYS) await d.getByText(t).waitFor();
    await d.getByLabel(OTHER).waitFor();
    await d.getByRole("button", { name: "Lock it" }).click();
    await d.waitFor({ state: "detached" });
    await press(p, "Pay at the till");
    await d.getByLabel("The price").fill("12.34");
    await d.getByRole("button", { name: "Review" }).click();
    await d.getByText("12.34 BHRAM").waitFor();
    await d.getByRole("button", { name: "Pay", exact: true }).click();
    await d.getByText("This is the payment. Only this shop can use it.").waitFor();
    await d.getByRole("button", { name: "Done" }).click();
    // The newly locked money may have its own line, with its own buttons, by now.
    const paid = p.locator(".locks li", { hasText: "You showed the shop 12.34 BHRAM." });
    await paid.getByRole("button", { name: "Show it again" }).waitFor();
    assert.equal(await paid.getByRole("button", { name: "Pay at the till" }).count(), 0);
  });
});

test("a shop checks without a network, not too late, and a restored wallet signs nothing", async () => {
  await open(`${NEW}&armed=shop&node=alone`, async (p) => {
    await go(p, "Send");
    await press(p, "Take a payment");
    const d = p.getByRole("dialog");
    await d.getByLabel("The price").fill("5");
    await d.getByLabel("The customer's message").fill("hello");
    await d.getByRole("button", { name: "Check it" }).click();
    await d.getByText("This is not a payment for this shop.").waitFor();
    await d.getByLabel("The customer's message").fill("BHRAM-ARMED:AAAA");
    await d.getByRole("button", { name: "Check it" }).click();
    await d.getByText("The customer showed").waitFor();
    await d.getByRole("button", { name: "Done" }).click();
    await p.getByText("5 BHRAM are yours. BHRAM collects them when it is connected").waitFor();
  });
  await open(`${NEW}&armed=late`, async (p) => { await go(p, "Send"); await p.getByText("Take no payment on it.").waitFor(); await sees(p, ["Let it go"], ["Take a payment"]); });
  await open(`${NEW}&armed=forgotten`, async (p) => { await go(p, "Send"); await p.getByText("so it signs nothing here").waitFor(); await sees(p, [], ["Pay at the till", "Take it back"]); });
  await open(`${NEW}&armed=over`, async (p) => { await go(p, "Send"); await press(p, "Take it back"); await p.getByRole("dialog").getByRole("button", { name: "Take it back" }).click(); });
});

test("the first vault: a day's money, a second set of words that is checked, an heir if wanted", async () => {
  await open(`${ALL}&safe=none`, async (p) => {
    await p.getByText("Your vault is not started.").waitFor();
    await press(p, "Start your vault");
    const d = p.getByRole("dialog");
    assert.equal(await d.getByLabel("Your pocket").inputValue(), "50");
    await d.getByRole("button", { name: "Continue" }).click();
    await d.getByRole("button", { name: "Make the words" }).click();
    await d.locator(".words li").first().waitFor();
    const words = await d.locator(".words li").allTextContents();
    assert.equal(words.length, 24);
    await d.getByText("They are not the words of this wallet.").waitFor();
    await d.getByRole("button", { name: "I have written them down" }).click();
    assert.equal(await d.locator(".words").count(), 0);
    for (const n of [4, 12, 20]) await d.getByLabel(`Word ${n}`).fill("wrong");
    await d.getByRole("button", { name: "Continue" }).click();
    await d.getByText("does not match").waitFor();
    for (const n of [4, 12, 20]) await d.getByLabel(`Word ${n}`).fill(words[n - 1] ?? "");
    await d.getByRole("button", { name: "Continue" }).click();
    await d.getByLabel(OTHER).waitFor();
    await d.getByRole("button", { name: "Review" }).click();
    await d.getByRole("button", { name: "Start the vault" }).click();
    await p.getByRole("heading", { name: "Vault", exact: true }).waitFor();
    await p.getByRole("heading", { name: "Its own address" }).waitFor();
    await p.getByText("Nobody is named.").waitFor();
    await go(p, "Receive");
    await p.getByText("Your vault's address").waitFor();
    await go(p, "Core");
    await p.getByText("left in your pocket today").waitFor();
    await p.getByText("Somebody with this computer and its key can take at most").waitFor();
  });
  await open(`${ALL}&safe=none&pocket=poor`, async (p) => {
    assert.equal(await p.getByRole("button", { name: "Start your vault" }).isVisible(), false);
    await go(p, "Vault");
    await p.getByText("A vault starts as soon as some coins are here.").waitFor();
  });
});

test("a recovery wallet without coins is mended, and an heir finds his vault by its address", async () => {
  await open(`${ALL}&empty=1`, async (p) => {
    await go(p, "Vault");
    await p.getByText("it could neither say no nor fetch anything").waitFor();
    await press(p, "Send it some");
    await p.getByRole("dialog").getByRole("button", { name: "Send", exact: true }).click();
    await p.getByText("it could neither say no nor fetch anything").waitFor({ state: "hidden" });
  });
  await open(`${ALL}&safe=none`, async (p) => {
    await go(p, "Vault");
    await press(p, "I am somebody's heir");
    const d = p.getByRole("dialog");
    await d.getByLabel("Address of the vault").fill(OTHER);
    await d.getByRole("button", { name: "Watch it" }).click();
    await d.getByText("One starts with bhrv1").waitFor();
    await d.getByLabel("Address of the vault").fill(SAFE);
    await d.getByRole("button", { name: "Watch it" }).click();
    await p.getByText("You are the heir. The owner is").waitFor();
  });
});

test("a request for a vault that has closed is said loudly and waits for a word", () => open(`${ALL}&safe=over&shut=1`, async (p) => {
  await p.locator(".alarm").getByText("The vault that should get 250 BHRAM is closed or stopped.").waitFor();
  await p.locator(".alarm").getByRole("button", { name: "Open vault" }).click();
  await sees(p, ["Take it back", "Let it go"], ["Let them go", "No, keep them in"]);
  await press(p, "Take it back");
  await p.getByRole("dialog").getByRole("button", { name: "Take it back" }).click();
  await p.locator(".alarm").waitFor({ state: "hidden" });
}));

test("a payment may go to somebody's vault", () => open(ALL, async (p) => {
  await pay(p, SAFE, "5");
  await p.getByRole("button", { name: "Send 5 BHRAM" }).waitFor();
}));

test("older payments follow until there are none", () => open(ALL, async (p) => {
  await go(p, "Ledger");
  const rows = p.locator(".pay"), first = await rows.count(), more = p.getByRole("button", { name: "Show older" });
  await more.click();
  await p.waitForFunction((n) => document.querySelectorAll(".pay").length > n, first);
  const second = await rows.count();
  await more.click();
  await p.waitForFunction((n) => document.querySelectorAll(".pay").length > n, second);
  await more.waitFor({ state: "hidden" });
}));

test("staking and taking it back go through to the end", () => open(ALL, async (p) => {
  await go(p, "Staking");
  await press(p, "Stake");
  const d = p.getByRole("dialog");
  await d.getByLabel("Amount").fill("250");
  await d.getByRole("button", { name: "Review" }).click();
  await d.getByRole("button", { name: "Stake", exact: true }).click();
  await d.waitFor({ state: "detached" });
  await p.getByText("1,250", { exact: true }).waitFor();
  const before = await p.getByRole("button", { name: "Unstake" }).count();
  await p.getByRole("button", { name: "Unstake" }).last().click();
  await d.getByRole("heading", { name: "Unstake" }).waitFor();
  await d.getByRole("button", { name: "Unstake", exact: true }).click();
  await d.waitFor({ state: "detached" });
  await p.waitForFunction((n) => [...document.querySelectorAll("main button")].filter((b) => b.textContent === "Unstake").length === n - 1, before);
  await p.getByText("1,000", { exact: true }).waitFor();
}));

test("a stopped limit and a stopped takeover are gone afterwards", async () => {
  await open(ALL, async (p) => {
    await go(p, "Limits");
    const n = await p.getByRole("button", { name: "Stop", exact: true }).count();
    await p.getByRole("button", { name: "Stop", exact: true }).first().click();
    const d = p.getByRole("dialog");
    await d.getByRole("heading", { name: "Stop a spending limit" }).waitFor();
    await d.getByRole("button", { name: "Stop", exact: true }).click();
    await p.waitForFunction((k) => [...document.querySelectorAll("main button")].filter((b) => b.textContent === "Stop").length === k - 1, n);
  });
  await open(`${ALL}&taken=waiting`, async (p) => {
    await press(p, "Open recovery");
    await press(p, "Stop it");
    await p.getByRole("dialog").getByRole("heading", { name: "Stop the recovery of this wallet" }).waitFor();
    await p.getByRole("dialog").getByRole("button", { name: "Stop it" }).click();
    await p.getByText("Someone is taking this wallet over.").waitFor({ state: "hidden" });
  });
});

// Everything that can be pressed, on every page and in every window it opens.
const PAGES: [string, string[]][] = [...["Core", "Send", "Receive", "Ledger", "Shielded", "Offline", "Zones", "Limits", "Vault", "Contracts", "Staking", "Nodes", "Settings"].map((n): [string, string[]] => [n, []]),
  ["Offline", ["Island"]], ["Staking", ["Learn more"]], ["Settings", ["Open"]]];
/** Names used between the window and the app that are no words of a person. */
const INSIDE = ((): RegExp => {
  const api = readFileSync(new URL("../ui/src/api.ts", import.meta.url), "utf8");
  const plain = new Set(["send", "stake", "unstake", "withdraw", "bond", "unbond", "lock", "claim", "cancel", "hide", "reveal", "deposit", "register", "note", "settle", "budget", "collect", "program", "island", "zone", "heir", "arm", "open", "join", "leave", "report", "publish", "start", "call", "announce", "activate"]);
  const names = new Set([...api.matchAll(/\bdo: "(\w+)"/g)].map((m) => m[1] as string).filter((n) => !plain.has(n)));
  assert.ok(names.has("stopbudget") && names.has("stoprecovery"));
  return new RegExp(`\\b(${[...names].join("|")}|undefined|null|NaN|\\w+_\\w+)\\b|\\[object`);
})();
/** What is on the screen, without pictures that move by themselves. */
const look = (p: Page): Promise<string> => p.evaluate(() => {
  const c = document.body.cloneNode(true) as HTMLElement;
  c.querySelectorAll("svg,script").forEach((x) => x.remove());
  return c.innerHTML + [...document.querySelectorAll("input")].map((x) => `${x.checked}${x.value}`).join() + (document.activeElement?.id ?? "") + (document.querySelector("main")?.scrollTop ?? 0);
});
const words = async (p: Page, at: string): Promise<void> => {
  const said = await p.evaluate(() => document.body.innerText);
  assert.doesNotMatch(said, INSIDE, at);
  const names = await p.evaluate(() => [...document.querySelectorAll("h1,h2,h3,main button,dialog button,label")].filter((x) => (x as HTMLElement).offsetParent !== null).map((x) => (x.textContent ?? "").trim()).filter(Boolean));
  for (const n of names) assert.doesNotMatch(n, /^[a-z]{2,}$/, `${at}: "${n}" is not worded`);
};
/** Presses number `i` of the buttons under `box`. false: there is none. */
async function presses(p: Page, box: string, i: number, at: string): Promise<boolean> {
  const all = p.locator(`${box} button:visible:not([aria-current]):not([aria-label="Close"])`);
  if (i >= await all.count()) return false;
  const b = all.nth(i), name = `${at} > ${(await b.innerText()).split("\n")[0]}`;
  const before = await look(p);
  await b.click();
  const end = Date.now() + 2500;
  while (await look(p) === before) { assert.ok(Date.now() < end, `${name}: nothing happened`); await p.waitForTimeout(40); }
  await p.waitForTimeout(80);
  await words(p, name);
  return true;
}
for (const [page, way] of PAGES)
  test(`every button of ${[page, ...way].join(", ")} does something and says it in words`, async () => {
    const there = async (p: Page): Promise<void> => { await p.context().grantPermissions(["clipboard-read", "clipboard-write"]); await go(p, page); for (const w of way) await p.locator("main").getByRole("button", { name: w, exact: true }).first().click(); await p.waitForTimeout(60); };
    const query = `${ALL}&steps=0&here=1&validator=active`, at = [page, ...way].join(", ");
    let more = true, opened: number[] = [];
    for (let i = 0; more; i++) await open(query, async (p) => {
      await there(p);
      if (i === 0) {
        await words(p, at);
        // Every list opens inside the window and closes again.
        for (const s of await p.locator("main select:visible").all()) {
          await s.click();
          assert.ok(await s.evaluate((x) => x.matches(":open")), `${at}: a list does not open`);
          await p.keyboard.press("Escape");
        }
      }
      more = await presses(p, "main", i, at);
      if (more && await p.locator("dialog[open]").count()) opened.push(i);
    });
    for (const i of opened) {
      let inner = true;
      for (let k = 0; inner; k++) await open(query, async (p) => {
        await there(p);
        await presses(p, "main", i, at);
        inner = await presses(p, "dialog[open]", k, `${at}, window ${i}`);
      });
    }
  });

test("no bond can be posted before this computer can vote", () => open("wallet=open&pays=1", async (p) => {
  await go(p, "Staking");
  await p.getByRole("button", { name: "Learn more" }).click();
  assert.equal(await p.getByRole("button", { name: "Post a bond" }).isVisible(), false);
  await p.getByRole("button", { name: "Set up this computer" }).click();
  const d = p.getByRole("dialog");
  await d.getByRole("button", { name: "Set up" }).click();
  await p.getByText("Tick the box if this is true.").waitFor();
  await d.getByRole("checkbox").check();
  await d.getByLabel("Password").fill("correct horse");
  await d.getByRole("button", { name: "Set up" }).click();
  await p.getByRole("button", { name: "Post a bond" }).waitFor();
}));

test("a message never moves the buttons", () => open("wallet=open&pays=1", async (p) => {
  await go(p, "Send");
  const where = (): Promise<unknown> => p.getByRole("button", { name: "Review" }).boundingBox();
  const first = await where();
  await press(p, "Review");
  await p.getByText("not a BHRAM address").waitFor();
  assert.deepEqual(await where(), first);
  await go(p, "Nodes");
}));

test("everything can be reached and named without a mouse", async () => {
  for (const size of [{ width: 1000, height: 700 }, { width: 500, height: 350 }])
    await open("wallet=open&pays=1", async (p) => {
      for (const [i, name] of ["Core", "Send", "Receive", "Ledger", "Shielded", "Offline", "Zones", "Limits", "Vault", "Contracts", "Staking", "Nodes", "Settings"].entries()) {
        if (i < 9) await p.keyboard.press(`Control+${i + 1}`);
        else { await p.locator("nav").getByRole("button", { name, exact: true }).focus(); await p.keyboard.press("Enter"); }
        assert.equal(await p.locator("nav [aria-current=page]").getAttribute("aria-label"), name);
        const bad = await p.evaluate(() => {
          const out: string[] = [];
          for (const e of document.querySelectorAll<HTMLElement>("button, input, select, textarea")) {
            const label = e.getAttribute("aria-label") ?? (e as HTMLInputElement).labels?.[0]?.textContent ?? e.textContent ?? "";
            if (!label.trim()) out.push(e.outerHTML.slice(0, 80));
          }
          if (document.querySelectorAll("h1").length !== 1) out.push("one h1 expected");
          const m = document.querySelector("main");
          if (m && m.scrollWidth > m.clientWidth + 1) out.push("scrolls sideways");
          return out;
        });
        assert.deepEqual(bad, [], `${name} at ${size.width}`);
      }
      await p.keyboard.press("Control+l");
      await p.getByRole("button", { name: "Unlock" }).waitFor();
    }, size);
});

test("text is readable against its background", () => open("wallet=open&pays=1&all=1", async (p) => {
  const lum = (c: string): number => {
    const [r = 0, g = 0, b = 0] = (c.match(/[\d.]+/g) ?? []).map(Number).map((v) => { const x = v / 255; return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  for (const name of ["Core", "Shielded", "Offline", "Vault", "Contracts", "Limits", "Staking", "Nodes", "Settings"]) {
    await go(p, name);
    const colours = await p.evaluate(() => [...document.querySelectorAll("p,span,dt,dd,strong,h1,h2,label")].filter((e) => e.textContent?.trim() && !e.closest(".btn.primary,#says"))
      .map((e) => [getComputedStyle(e).color, (e.textContent ?? "").slice(0, 30)] as const));
    for (const [c, t] of colours) assert.ok((lum(c) + 0.05) / (lum("rgb(9,9,10)") + 0.05) >= 4.5, `${t}: ${c}`);
  }
}));

test("the vault's door says what is true: closed, counting, open", async () => {
  for (const [q, says] of [["", "Closed"], ["&safe=ask", /^19:00:00$|^18:59:/], ["&safe=over", "Open"]] as const) await open(`wallet=open&all=1${q}`, async (p) => {
    await go(p, "Vault");
    await p.locator(".door-time", { hasText: says }).waitFor();
  });
});
