// The parts of the open wallet, with the desktop app's names. What a browser
// cannot do has its page too, and says so.
import { h, put, uid } from "../lib/dom.ts";
import { amount, count, short, when, type Micro } from "../lib/format.ts";
import { call } from "./client.ts";
import { dial } from "./dial.ts";
import { askPassword, browser, remove, SEAL, showWords, trust, twoPasswords } from "./entry.ts";
import { WalletError, type RecoveryView } from "./engine.ts";
import { plate, seal } from "./engrave.ts";
import { ask, every, lines, list, review } from "./pay.ts";
import { app, now, words, type Route } from "./state.ts";
import { addr, address, back, copy, field, form, lede, money, narrow, NAV, onLeave, onRefresh, page, press, qrPicture, row, rows, says, section, terms, typed, type Field } from "./ui.ts";

const parsed = (f: Field): Promise<Micro> => call("parse_amount", f.input.value);
/** An address or the address inside a payment link, and whether it is a private one. The core checks both. */
export async function payee(text: string): Promise<[string, boolean]> {
  const t = text.trim();
  if (/^bhram:/i.test(t)) return [(await call("read_request", t)).to, false];
  if (await call("valid_private_address", t)) return [t, true];
  if (!await call("valid_address", t)) throw new WalletError("BAD_ADDRESS", "Not a valid address: check it for a missing or wrong letter.");
  return [t, false];
}
async function publicOnly(text: string): Promise<string> {
  const [a, secret] = await payee(text);
  if (secret) throw new WalletError("BAD_ADDRESS", "This is a private address. A public one is needed here; it starts with bhr1.");
  return a;
}

export function nodeLine(): HTMLElement {
  return h("p", { class: "say-node", role: "status" }, h("span", null, now.node === null ? "No node chosen, so this wallet cannot see its coins." : now.nodeSays || "Asking the node…"),
    press(now.node === null ? "Choose a node" : "Change node", "quiet", () => app.go("node")));
}
function home(): void {
  const sum = h("p", { class: "total" }), under = h("p"), recent = h("div"), say = h("div"), unsaved = h("div"), face = dial(), out = says();
  onLeave(face.stop);
  const part = (v: Micro, t: string): string => (v !== "0" ? `${amount(v)} ${t}` : "");
  page("home", "Core", "", h("div", { class: "hall" }, h("div", null, sum, under, h("div", { class: "two" }, press("Send", "btn", () => app.go("send")), press("Receive", "btn line", () => app.go("receive"))), say, unsaved), face.el),
    h("section", null, h("h2", null, "Recent payments"), recent),
    now.faucet ? h("section", null, h("h2", null, "First coins"), h("p", { class: "hint" }, "The network gives everyone a small amount to start with."), h("p", { class: "after" }, press("Get first coins", "btn line", async () => { out.say("Asking for coins…"); await call("faucet"); out.say("On their way. They appear when a block contains them."); await app.refresh(); }, out)), out.el) : null);
  onRefresh(() => {
    const b = now.balance, ok = b !== null && now.synced;
    sum.textContent = ok ? amount(b.available) : "…";
    under.textContent = !ok ? (now.node === null ? "Balance unknown" : "Reading your coins") : ["BHRAM you can spend", part(b.pending, "tied up in pending payments"), part(b.private, "shielded"), part(b.staked, "staked"), part(b.unbonding, "on its way back"), part(b.bonded, "in a validator's bond"), part(b.locked, "set aside in limits and locks"), part(b.recovered, "in recovered wallets"), part(b.passed_on, "passed to a new owner"), part(b.reported, "more that only your node vouches for")].filter(Boolean).join(", ");
    face.set(now.status, now.node === null ? "Not connected" : now.status?.health && now.status.health !== "ok" ? now.status.message ?? now.status.health : now.synced ? "Up to date" : "Asking the node");
    put(say, nodeLine(), now.pays || now.node === null ? null : h("p", { class: "hint" }, "Your node lets this website read, but not pay."));
    put(unsaved, now.info && !now.info.backed_up ? h("p", { class: "warn after" }, h("strong", null, "Your words are not checked yet. "), "If this browser loses its data, the coins are gone. ", press("Write them down now", "quiet", () => askPassword("Show my words", async (p) => showWords((await call("reveal", p)).split(" "), true), () => app.go("home")))) : null);
    const all = lines();
    put(recent, all.length ? list(all.slice(0, 6)) : h("p", { class: "empty" }, now.synced ? "Nothing here yet. Give someone your address to be paid." : "Your payments appear here once a node has answered."), all.length > 6 ? h("p", { class: "after" }, press("See all", "quiet", () => app.go("history"))) : null);
  });
}
function history(): void {
  const box = h("div"); let shown = 40, last = "";
  page("history", "Ledger", "Every payment of this wallet, newest first.", box);
  const draw = (): void => {
    const all = lines(), key = JSON.stringify([all.slice(0, shown + 1), Math.floor(Date.now() / 60_000)]);
    if (key === last) return;
    last = key;
    put(box, all.length ? list(all.slice(0, shown)) : h("p", { class: "empty" }, now.synced ? "Payments you send and receive are listed here." : "Your payments appear here once a node has answered."), all.length > shown ? h("p", { class: "after" }, press("Show older", "btn line", () => { shown += 100; draw(); })) : null);
  };
  onRefresh(draw);
}

export function send(prefill?: { to: string; amount: Micro | null }): void {
  const to = typed("To", "An address that starts with bhrp1 is private: nobody else sees the payment.", { placeholder: "bhr1…, bhrp1… or a payment link", value: prefill?.to ?? "" });
  const sum = field("Amount", { inputmode: "decimal", autocomplete: "off", class: "big-in", placeholder: "0", value: prefill?.amount ? amount(prefill.amount).replaceAll(",", "") : "" }, press("Everything", "quiet", async () => { sum.input.value = amount(await call(/^bhrp1/i.test(to.input.value.trim()) ? "max_private" : "max_sendable")).replaceAll(",", ""); sketch(); }));
  // The note is engraved while you type. The seal appears when the address is
  // complete, and it is the payee's own, so a wrong address looks wrong here.
  const blank = h("div", { class: "blank", "aria-hidden": "true" }); let drawn = "?";
  const sketch = (): void => {
    const who = to.input.value.trim().replace(/^bhram:/i, "").split("?")[0] ?? "", whole = /^bhrp?1[02-9ac-hj-np-z]{40,}$/.test(who) ? who : "", n = sum.input.value.trim(), shown = /^\d{1,12}([.,]\d{0,6})?$/.test(n) ? n : "";
    if (drawn === `${whole}|${shown}`) return;
    const fresh = !drawn.startsWith(`${whole}|`);
    drawn = `${whole}|${shown}`;
    put(blank, h("div", { class: `bill ${whole ? "addressed" : ""} ${fresh ? "fresh" : ""}` }, plate(470, 236, whole || "blank", 0.76, "live"), h("p", { class: `big-sum ${shown.length > 6 ? "long" : ""}` }, shown), h("div", { class: "bill-seal" }, whole ? seal(whole) : null)));
  };
  for (const f of [to, sum]) f.input.addEventListener("input", sketch);
  to.input.addEventListener("change", () => { if (/^bhram:/i.test(to.input.value.trim())) void call("read_request", to.input.value.trim()).then((r) => { to.input.value = r.to; if (r.amount) sum.input.value = amount(r.amount).replaceAll(",", ""); sketch(); }).catch((e: unknown) => to.bad(words(e))); });
  page("send", "Send", "", h("div", { class: "desk" }, form("Review payment", [to.row, sum.row], async () => {
    let target: string, secret: boolean;
    try { [target, secret] = await payee(to.input.value); } catch (e) { to.bad(words(e)); return; }
    const micro = await parsed(sum);
    await review({ do: secret ? "private_send" : "send", to: target, amount: micro }, { part: "send", edit: () => { now.route = "send"; send({ to: target, amount: micro }); } });
  }, sum, null, "Preparing…"), blank));
  sketch();
}

function receive(): void {
  const me = now.info!.address, private_ = now.info!.private_address, qr = h("div", { class: "qr" }), out = says(), sum = money("Ask for an amount (optional)");
  let link = "", turn = 0;
  const draw = async (): Promise<void> => {
    const mine = ++turn; let micro: Micro | null = null;
    if (sum.input.value.trim()) try { micro = await parsed(sum); } catch (e) { if (mine === turn) sum.bad(words(e)); return; }
    const text = await call("write_request", { to: me, amount: micro, note: null }), q = await call("qr", text);
    if (mine !== turn) return;
    link = text; put(qr, qrPicture(q, micro ? `QR code asking for ${amount(micro)} BHRAM` : "QR code of your address"));
  };
  sum.input.addEventListener("input", () => void draw());
  page("receive", "Receive", "Anyone can pay this address. It is safe to share, but every payment to it is public.", h("div", { class: "give" }, qr, h("div", { class: "stack" },
    h("div", { class: "payee" }, h("div", null, h("p", { class: "label" }, "Your address"), addr(me)), h("div", { class: "payee-seal" }, seal(me))),
    h("div", { class: "acts" }, press("Copy address", "btn", () => copy("Address", me, out)), press("Copy payment link", "quiet", () => copy("Payment link", link, out))), out.el, sum.row,
    private_ ? h("div", null, h("h2", { class: "form-title" }, "Private address"), h("p", { class: "hint" }, `For payments nobody else can see. It has ${count(private_.length)} letters, because it carries a key built to withstand quantum computers.`), h("div", { class: "acts after" }, press("Copy private address", "btn line", () => copy("Private address", private_, out)))) : null)));
  void draw();
}

function shielded(): void {
  const lead = "Payments that only you and the other person can see.";
  if (!now.info?.private_address) { page("private", "Shielded", lead, h("p", { class: "empty" }, "This network has no shielded pool.")); return; }
  const sum = h("p", { class: "total" }), stop = h("div"), to = typed("To", "The private address of the other person.", { placeholder: "bhrp1…" }), move = money("Amount to move");
  const pay: Field = money("Amount to send", press("Everything", "quiet", async () => { pay.input.value = amount(await call("max_private")).replaceAll(",", ""); }));
  const shift = (kind: "private_in" | "private_out") => async (): Promise<void> => review({ do: kind, amount: await parsed(move) }, { part: "private", edit: shielded });
  page("private", "Shielded", lead, stop, sum, h("p", null, "shielded BHRAM"), h("div", { class: "cols" },
    h("div", null, h("h2", { class: "form-title" }, "Send privately"), form("Review payment", [to.row, pay.row], async () => {
      let target: string;
      try { const [a, secret] = await payee(to.input.value); if (!secret) throw new WalletError("BAD_ADDRESS", "This is a public address. Make the coins public first, or ask for the private address."); target = a; } catch (e) { to.bad(words(e)); return; }
      await review({ do: "private_send", to: target, amount: await parsed(pay) }, { part: "private", edit: shielded });
    }, pay, null, "Preparing…")),
    h("div", null, h("h2", { class: "form-title" }, "Move coins in or out"), form("Make private", [move.row], shift("private_in"), move, h("button", { type: "button", class: "btn line", onclick: () => void shift("private_out")().catch((e: unknown) => move.bad(words(e))) }, "Make public"), "Preparing…"))),
    section("What stays hidden", terms(["Hidden", "Sender, receiver and amount of every payment inside."], ["Visible", "What goes in and what comes out. If you put in 137.5 and take out 137.5 a minute later, anyone can connect the two. Wait, and use round amounts."], ["Your node", "It sees your internet address and when you send something, but not what is in it."], ["Always checked", "The total inside is public. The pool can never pay out more than was paid in, whatever happens inside it."])));
  onRefresh(() => { sum.textContent = now.balance && now.synced ? amount(now.balance.private) : "…"; put(stop, now.status?.poolStopped ? h("p", { class: "warn stopper" }, h("strong", null, "The shielded pool is stopped. "), "The two independent checkers of its proofs disagreed. Nothing goes in or out until that is settled; the coins in it stay where they are.") : null); });
}

/** What a browser has not got, and what to take instead. */
function offline(): void {
  page("offline", "Offline", "Paying without internet, from one device to another.",
    h("div", { class: "narrow after stack" }, lede("A browser cannot do this, so this page does not offer it."),
      h("p", null, "An offline note is safe only as far as the device that holds it cannot be copied or set back. A browser has no security chip, and it cannot talk to a phone next to you by near field, Bluetooth or ultra-wideband."),
      h("p", null, "Open the same 24 words in the phone app or the desktop app to pay without internet. Coins that you lay aside for it there are not shown here."),
      h("div", { class: "acts" }, h("a", { class: "btn", href: "/run/" }, "Get the app"))),
    section("The same for islands", h("p", { class: "narrow" }, "Island notes need seven keepers who never sign the same note twice. A browser can be set back to an older state without noticing, so it can be neither a keeper nor a till.")));
}
function zones(): void {
  page("zones", "Zones", "Smaller networks for one place or purpose, protected by the main network's bonds.",
    h("div", { class: "narrow after stack" }, lede("This page cannot move coins into a zone or out of one."), h("p", null, "The wallet program in it has no step for that. Your node can tell how many BHRAM lie in zones; the network page shows it."), h("div", { class: "acts" }, h("a", { class: "btn line", href: "/network/" }, "Open the network page"))),
    section("How they work", terms(["Backed", "Every coin in a zone is locked on the main network. A zone can never hand out more than its reserve."], ["Moving", "A coin is destroyed where it leaves and made where it arrives, with a certificate in between. If one side is slow the move waits."], ["The risk", "A zone opens only with at least seven different validators. If they all stop, coins there cannot move until enough return."])));
}

function staking(): void {
  const have = h("div"), sum = field("Amount to stake", { inputmode: "decimal", autocomplete: "off", class: "big-in", placeholder: "0" }), out = says();
  page("earn", "Staking", "Lock coins to help secure the network.", h("p", { class: "warn after" }, h("strong", null, "This page is not a node, so it does not earn. "), "Staked coins earn a share of new coins only while a node with this wallet runs and answers a check once per epoch. To earn, open the same words in the ", h("a", { href: "/run/" }, "desktop app"), "."),
    h("div", { class: "narrow after" }, form("Review", [sum.row], async () => review({ do: "stake", amount: await parsed(sum) }, { part: "earn" }), sum, null, "Preparing…")),
    section("Staked now", have, out.el), section("Validators", h("p", { class: "narrow" }, "A validator posts a bond and votes on every block, day and night. That needs a computer that is always on, so it is set up in the desktop app or with the node program, not here.")));
  const KIND = { stake: "Staked", bond: "Validator's bond", unbonding: "On its way back" };
  onRefresh(() => put(have, rows(now.positions.map((p) => row(amount(p.amount), "", `${KIND[p.kind]}${p.owner ? `, of ${short(p.owner)}` : ""}`,
    p.kind === "stake" ? ask("Unstake", "quiet", () => ({ do: "unstake", position: p.id }), { part: "earn", edit: staking }, out) : p.kind === "bond" ? "Ends in the desktop app" : p.ready_ms && p.ready_ms > Date.now() ? `Ready ${new Date(p.ready_ms).toLocaleString()}` : ask("Take back", "quiet", () => ({ do: "withdraw", position: p.id }), { part: "earn", edit: staking }, out))), "Nothing is staked.")));
}

const PERIODS: [string, number][] = [["an hour", 3_600_000], ["a day", 86_400_000], ["a week", 604_800_000], ["30 days", 2_592_000_000]];
/** The network lets one address take a set amount per period. */
function limits(): void {
  const box = h("div"), out = says(), o = { part: "budgets", edit: limits } as const;
  const to = address("Who may spend", "The address of the program's own wallet. Never give a program your 24 words."), all = money("Coins to set aside"), limit = money("At most");
  const from = address("Whose limit", "The address that set it up for you."), id = uid(), period = h("select", { id }, ...PERIODS.map(([n, ms]) => h("option", { value: String(ms) }, n))), undo = h("input", { type: "checkbox" });
  period.value = "86400000"; undo.checked = true;
  const micro = async (f: Field): Promise<Micro | null> => { try { return await parsed(f); } catch (e) { f.bad(words(e)); return null; } };
  page("budgets", "Limits", "Let a software agent or a person spend a little at a time. The network itself refuses more than you allow, even if the program goes wrong.",
    section("Limits now", box, out.el),
    h("div", { class: "cols" }, h("div", null, h("h2", { class: "form-title" }, "New limit"), form("Review limit", [to.row, all.row, h("div", { class: "pair" }, limit.row, h("div", { class: "field" }, h("label", { for: id }, "In"), period)), h("label", { class: "check" }, undo, h("span", null, "I can take the rest back at any time."))], async () => {
      let target: string;
      try { target = await publicOnly(to.input.value); } catch (e) { to.bad(words(e)); return; }
      const sum = await micro(all), max = sum === null ? null : await micro(limit);
      if (sum === null || max === null) return;
      await review({ do: "lock_up", amount: sum, template: { template: "allowance", to: target, limit: max, period_ms: Number(period.value), revocable: undo.checked } }, { ...o, title: "Check the limit", verb: "Set this limit" });
    }, all, null, "Preparing…")),
    h("div", null, h("h2", { class: "form-title" }, "Someone set a limit for you"), form("Look for limits", [from.row], async () => { await call("watch", await publicOnly(from.input.value)); await app.refresh(); out.say("Looked. What is for you stands under Limits now."); }, from, null, "Looking…"))));
  onRefresh(() => {
    const mine = now.locks.flatMap((l) => (l.lock.template === "allowance" ? [{ ...l, lock: l.lock }] : []));
    put(box, rows(mine.map(({ id, value, lock }) => { const giver = lock.from === now.info?.address;
      return row(`${amount(value)} left`, `${amount(lock.limit)} ${every(lock.period_ms)}`, giver ? `For ${short(lock.to)}` : `From ${short(lock.from)}, ${amount(lock.available_now)} free now`,
        giver ? (lock.revocable ? ask("Take back", "quiet", () => ({ do: "release", note: id, how: { by: "key" } }), o, out) : "Cannot be taken back") : lock.to === now.info?.address && lock.available_now !== "0" ? ask("Take it", "quiet", () => ({ do: "release", note: id, how: { by: "draw", amount: lock.available_now } }), o, out) : null); }), "No limits yet."));
  });
}

/** The backup key inside every set of 24 words: taking a wallet over. */
export function recovery(): void {
  const box = h("div"), out = says(), o = { part: "settings", edit: recovery } as const;
  const STATE: Record<RecoveryView["state"], (r: RecoveryView) => string> = { none: () => "Not on the network yet, or stopped", waiting: (r) => `Yours on ${when(r.at_ms)}`, in_force: (r) => r.mine ? "Yours" : "In force" };
  const w = typed("The 24 words of the other wallet", "They stay in this page and are never stored. That wallet needs a little public money for the fee.", {}, true), from = address("Address of the other wallet", "If the recovery was started somewhere else.");
  page("settings", "Recovery", "Every set of 24 words also holds a backup key that rests on nothing but a hash function. If the normal keys of a wallet are lost or broken, it hands the whole wallet to a new one.", back(() => app.go("settings")),
    section("Recoveries of this wallet", box, out.el),
    h("div", { class: "cols" }, h("div", null, h("h2", { class: "form-title" }, "Take a wallet over"), form("Review", [w.row], async () => { const p = await call("prepare_recovery", w.input.value); w.input.value = ""; await review(p.action, { ...o, ready: p }); }, w, null, "Looking at that wallet…")),
      h("div", null, h("h2", { class: "form-title" }, "Started somewhere else"), form("Look for it", [from.row], async () => { await call("adopt", await publicOnly(from.input.value)); from.input.value = ""; await app.refresh(); }, from, null, "Looking…"))),
    section("How it works", terms(["Seven days", "A recovery takes a week. During that time the owner of the main key can stop it, so a stolen backup key alone takes nothing in silence. This page warns you while it is open."], ["Stolen words", "If your 24 words are stolen, a recovery does not help: the thief has the same keys. Move your coins to a new wallet at once."], ["Without the words", "Nobody can recover the wallet: not us, not the validators. Keep them, or a split backup, in a safe place."])));
  onRefresh(() => put(box, rows(now.taking.map((r) => row(short(r.address), r.left !== "0" ? amount(r.left) : "", STATE[r.state](r), r.mine && r.left !== "0" ? ask("Bring the coins here", "quiet", () => ({ do: "collect", from: r.address }), o, out) : null)), "No recovery is running.")));
}

const item = (title: string, text: string, onclick: () => void): HTMLElement => h("button", { type: "button", class: "row", onclick }, h("b", null, title), h("span"), h("span", null, text));
/** Phones have room for five names; this page holds the others. */
function more(): void { page("more", "More", "", h("div", { class: "after" }, rows(NAV.filter(([r]) => !["home", "send", "receive", "history"].includes(r)).map(([r, name, text]) => item(name, text, () => app.go(r))), "")), trust(() => app.go("more"))); }

function settings(): void {
  const parts = (l: string[]): void => narrow(h("h1", null, "Three parts"), lede("Any two of them bring the wallet back; one alone says nothing. Write each on its own paper and keep them in places that do not meet."), ...l.flatMap((p, i) => [h("h2", { class: "form-title" }, `Part ${i + 1}`), h("p", { class: "share" }, p)]), h("p", { class: "after" }, press("Done", "btn", settings)));
  const out = says();
  page("settings", "Settings", "", section("This wallet", rows([
    item("Lock now", "Locks by itself after 10 minutes without use.", () => void call("lock").then(locked)),
    item("Show my 24 words", "Only when nobody can see your screen.", () => askPassword("Show my words", async (p) => showWords((await call("reveal", p)).split(" "), false))),
    item("Save a backup file", "Encrypted. Holds your words and payment list.", backup),
    item("Split backup", "Three parts; any two bring the wallet back.", () => askPassword("Split backup", async (p) => parts(await call("reveal_shares", p, 2, 3)))),
    item("Recovery", "Take a wallet over with its backup key.", recovery)], "")),
    section("This browser", rows([
      item("What a browser cannot protect", "Read this before you hold more than a little here.", () => browser(settings)),
      item("Change password", "For this browser only.", changePassword),
      item("Read the chain again", "Forgets what was read and asks the node for all of it. Nothing of yours is lost.", () => { out.say("Reading…"); void call("resync").then(() => app.refresh()).then(() => out.say("Read again."), out.bad); }),
      item("Remove from this browser", "Deletes the wallet here.", () => narrow(back(settings), h("h1", null, "Remove wallet"), now.info?.backed_up ? null : h("p", { class: "warn after" }, h("strong", null, "Your words have not been checked. "), "Without them these coins are lost for good."), h("div", { class: "after" }, remove(settings))))], "")), out.el, trust(settings));
}
let locked: () => void = () => undefined;
export const whenLocked = (f: () => void): void => { locked = f; };
function backup(): void {
  const p = field("Wallet password", { type: "password", autocomplete: "current-password" }), pair = twoPasswords();
  pair.first.row.querySelector("label")!.textContent = "Password for the backup file"; pair.second.row.querySelector("label")!.textContent = "Backup password again";
  pair.first.row.querySelector(".hint")!.textContent = "At least 8 characters; a few unrelated words are better. You need it to open the file.";
  narrow(back(settings), h("h1", null, "Backup file"), lede("Keep the file and its password in different places. The 24 words on paper are still the backup that matters most."),
    form("Save file", [p.row, pair.first.row, pair.second.row], async () => {
      let next: string; try { next = pair.value(); } catch (e) { pair.first.bad(words(e)); return; }
      const bytes = await call("export_backup", p.input.value, next), url = URL.createObjectURL(new Blob([bytes as Uint8Array<ArrayBuffer>]));
      const a = h("a", { href: url, download: `bhram-backup-${new Date().toISOString().slice(0, 10)}.bhram` }); a.click(); setTimeout(() => URL.revokeObjectURL(url), 10_000);
      narrow(h("h1", null, "File handed to your browser"), lede("Look in your downloads and make sure it is there. This page cannot see whether it was saved."), press("Done", "btn", settings));
    }, p, null, "Encrypting…"));
}
function changePassword(): void {
  const o = field("Current password", { type: "password", autocomplete: "current-password" }), p = twoPasswords();
  narrow(back(settings), h("h1", null, "Change password"), h("div", { class: "after" }, form("Change password", [o.row, p.first.row, p.second.row], async () => { let next: string; try { next = p.value(); } catch (e) { p.first.bad(words(e)); return; } await call("change_password", o.input.value, next); settings(); }, o, null, SEAL)),
    h("p", { class: "hint after" }, "An old copy of the wallet file still opens with the old password. If somebody may have copied it, move your coins to a new wallet."));
}

export const SCREENS: Partial<Record<Route, () => void>> = { home, send: () => send(), receive, history, private: shielded, offline, zones, budgets: limits, earn: staking, settings, more };

