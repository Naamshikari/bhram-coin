// Before a wallet is open: make one, bring one back, unlock, and the plain
// words about what a browser cannot protect.
import { h, type Child } from "../lib/dom.ts";
import { call } from "./client.ts";
import { WalletError } from "./engine.ts";
import { live } from "./live.ts";
import { app, forget, now } from "./state.ts";
import { back, field, form, lede, narrow, NEW, OLD, screen, section, terms, typed, type Field } from "./ui.ts";

const SEAL = "Locking the wallet file…";
let opened: () => void = () => undefined;
/** What happens once the wallet is open. */
export const whenOpen = (f: () => void): void => { opened = f; };

export function enter(): void {
  forget();
  screen(h("div", { class: "enter" },
    h("div", null, h("h1", null, "Web wallet"),
      lede("Hold a small amount of BHRAM in this browser. Nothing to install and no account."),
      h("div", { class: "acts" }, h("button", { class: "btn", onclick: create }, "Create a wallet"), h("button", { class: "btn line", onclick: restore }, "I have 24 words")),
      h("p", null, h("button", { class: "quiet", onclick: fromFile }, "Open a backup file"), " ", h("button", { class: "quiet", onclick: fromParts }, "I have a split backup")),
      trust(enter)),
    h("div", { class: "coinlet" }, h("img", { src: "/coin-1024.webp", alt: "", width: "1024", height: "1024" }))));
}
export const trust = (from: () => void): HTMLElement => h("p", { class: "warn after" }, h("strong", null, "You trust the site that sends you this page. "), "Whoever controls it could send a changed page and take your words. For larger amounts use the ", h("a", { href: "/run/" }, "desktop app"), ". ",
  h("button", { type: "button", class: "quiet", onclick: () => browser(from) }, "What a browser cannot protect"));

/** Said once, in full, in the same words for everybody. */
export function browser(from: () => void): void {
  screen(h("div", { class: "narrow" }, back(from), h("h1", null, "What a browser cannot protect"), lede("Your keys are made here, locked with your password and kept in this browser. They are never sent anywhere. That is all a web page can promise.")),
    section("It cannot protect you from", terms(
      ["A changed page", "The page is sent again whenever you open it. Whoever controls the site, its host or your connection's certificates could send one that takes your words. After the first visit this browser keeps a checked copy and says when the site has another version, but nothing covers the first visit."],
      ["Extensions", "A browser extension that may read this site sees what you type and what is shown, your password and your 24 words too. Use a browser profile without extensions."],
      ["This computer", "Somebody who controls it can read the screen, the keyboard and the memory of an open wallet. A web page has no security chip to hide keys in."],
      ["A copied file", "Whoever copies the locked wallet file can guess at your password for as long as they like. Every guess is made slow on purpose, but a short password still falls. Your address, the network and the date are not locked in it: whoever sees the file knows which wallet it is."],
      ["Lost data", "The browser may delete what it saved: when space is short, when history is cleared, and Safari after about a week without a visit. Your 24 words are the wallet; this page is not."],
      ["Being seen", "The node you choose sees your internet address and which address you ask about. A web page cannot go through Tor or Nym by itself."])),
    section("What it does not do", terms(
      ["No node", "This page runs no node. It checks the validators' signatures on what your node says, but your node can still hide things or be late."],
      ["No earning, no voting", "Staked coins earn and a bond votes only while a node with that wallet runs. You can lock coins here, and take them back."],
      ["No payments without internet", "Offline notes need a security chip and a link to the phone beside you. A browser has neither. Take the phone or desktop app."],
      ["No island keeper", "A keeper must never sign the same note twice. A browser can be set back to yesterday without noticing, so it must not be one."],
      ["No watching", "A closed tab warns nobody. If coins are leaving your vault, you see it here only when you look."])));
}

function twoPasswords(): { first: Field; second: Field; value(): string } {
  const first = field("Password for this browser", NEW, "At least 8 characters; a few unrelated words are better. It locks the wallet here. It cannot replace your 24 words."), second = field("Password again", NEW);
  return { first, second, value() {
    if (first.input.value !== second.input.value) throw new WalletError("DIFFERENT", "The two passwords are not the same.");
    return first.input.value;
  } };
}
/** Runs a restore and says a mistake where it was made. */
async function bringBack(w: Field, p: ReturnType<typeof twoPasswords>, bad: string, go: (password: string) => ReturnType<typeof call<"restore">>): Promise<void> {
  try { now.info = await go(p.value()); }
  catch (e) { if (e instanceof WalletError && e.code !== bad) { p.first.bad(e.message); return; } throw e; }
  w.input.value = ""; opened();
}

function create(): void {
  const p = twoPasswords();
  narrow(back(enter), h("h1", null, "Create a wallet"), lede("Choose a password first. Then you will see 24 words to write on paper."),
    form("Create wallet", [p.first.row, p.second.row], async () => {
      const password = p.value();
      now.info = await call("create", password);
      showWords((await call("reveal", password)).split(" "), true);
    }, p.first, null, SEAL));
}
function restore(): void {
  const w = typed("Your 24 words", "In the right order, with a space between them. They stay in this browser.", {}, true), p = twoPasswords();
  narrow(back(enter), h("h1", null, "Restore from words"), lede("The same words open the same wallet anywhere."),
    form("Restore wallet", [w.row, p.first.row, p.second.row], () => bringBack(w, p, "BAD_WORDS", (x) => call("restore", x, w.input.value)), w, null, SEAL));
}
function fromParts(): void {
  const w = typed("The parts", "One part per line, in any order. Two of three are enough.", {}, true), p = twoPasswords();
  narrow(back(enter), h("h1", null, "Restore from parts"),
    form("Restore wallet", [w.row, p.first.row, p.second.row], () => bringBack(w, p, "BAD_SHARES", (x) => call("restore_shares", x, w.input.value.split("\n").map((l) => l.trim()).filter(Boolean))), w, null, SEAL));
}
function fromFile(): void {
  const f = field("Backup file", { type: "file", accept: ".bhram,application/octet-stream" }), b = field("Password of the backup", OLD), p = twoPasswords();
  narrow(back(enter), h("h1", null, "Open a backup file"),
    form("Open backup", [f.row, b.row, p.first.row, p.second.row], async () => {
      const file = (f.input as HTMLInputElement).files?.[0];
      if (!file) { f.bad("Choose the backup file first."); return; }
      if (file.size > 20_000_000) { f.bad("This file is too large to be a BHRAM backup."); return; }
      await call("import_backup", new Uint8Array(await file.arrayBuffer()), b.input.value, p.value());
      now.info = await call("info"); opened();
    }, null, null, SEAL));
}
export function locked(): void {
  forget(); live.forget();
  const p = field("Password", OLD);
  narrow(h("h1", null, "Locked"), lede("Your wallet is in this browser. Enter its password to open it."),
    form("Unlock", [p.row], async () => { now.info = await call("open", p.input.value); opened(); }, p, h("button", { type: "button", class: "quiet", onclick: forgot }, "Forgot the password"), "Checking…"));
  p.input.focus();
}
function forgot(): void {
  narrow(back(locked), h("h1", null, "Forgot the password"),
    lede("Nobody can reset it. With your 24 words you can remove the wallet from this browser and restore it with a new password. Without the words the coins stay out of reach."), remove(locked));
}
export function remove(no: () => void): HTMLElement {
  const t = field("Type REMOVE to confirm", { autocomplete: "off", autocapitalize: "characters", spellcheck: "false" }, "This deletes the wallet from this browser, with the chosen node and the contract you wrote. It does not touch the coins, but only the 24 words or a backup file bring the wallet back.");
  return form("Remove from this browser", [t.row], async () => {
    if (t.input.value.trim().toUpperCase() !== "REMOVE") { t.bad("Type the word REMOVE."); return; }
    await call("erase");
    try { localStorage.clear(); } catch { /* nothing was saved there */ }
    location.reload();
  }, null, h("button", { type: "button", class: "quiet", onclick: no }, "Keep it"));
}

export function showWords(list: string[], first: boolean): void {
  const done = h("input", { type: "checkbox" });
  screen(h("h1", null, "Your 24 words"), h("div", { class: "narrow" }, lede("Write them on paper, in this order. They are the wallet. Anyone who has them has the coins, and nobody can replace them."), h("p", { class: "warn" }, h("strong", null, "No photo, no screenshot, no cloud. "), "Those copies end up in places you do not control.")),
    h("ol", { class: "words after" }, ...list.map((w, i) => h("li", null, h("span", null, String(i + 1)), w))),
    first ? h("div", { class: "narrow after stack" }, h("label", { class: "check" }, done, h("span", null, "I wrote all 24 words on paper.")),
      h("div", { class: "acts" }, h("button", { class: "btn", onclick: () => { if (done.checked) quiz(list); else done.focus(); } }, "Check my copy"), h("button", { class: "quiet", onclick: () => opened() }, "Do this later")))
      : h("p", { class: "after" }, h("button", { class: "btn", onclick: () => app.go("settings") }, "Done")));
}
function quiz(list: string[]): void {
  const ask = [...new Set(Array.from(crypto.getRandomValues(new Uint32Array(32)), (n) => n % 24))].slice(0, 3).sort((a, b) => a - b);
  const f = ask.map((i) => typed(`Word ${i + 1}`));
  narrow(back(() => showWords(list, true), "Show the words again"), h("h1", null, "Check your paper"), lede("Type these three words from what you wrote down."),
    form("Finish", f.map((x) => x.row), async () => { await call("confirm_backup", ask.map((i, k): [number, string] => [i + 1, f[k]!.input.value])); now.info = await call("info"); opened(); }, null));
}
export function askPassword(title: string, then: (p: string) => Promise<void>, no: () => void = () => app.go("settings"), more: Child = null): void {
  const p = field("Password", OLD);
  narrow(back(no), h("h1", null, title), more ?? lede("Enter your password to continue."), form("Continue", [p.row], () => then(p.input.value), p, null, "Checking…"));
  p.input.focus();
}
export { twoPasswords, SEAL };
