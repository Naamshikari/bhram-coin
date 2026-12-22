// The web wallet's screens. Thin: every decision comes from the worker.
import { watchUpdates } from "../site/site.ts";
import { LOCAL_NODE, localHelp, saveNode, savedNode, startNode } from "../lib/chosen-node.ts";
import { byId, h, put, svg, uid, type Child } from "../lib/dom.ts";
import { amount, count, groups, short, when, type Micro } from "../lib/format.ts";
import { NodeClient, NodeError, nodeUrl } from "../lib/rpc.ts";
import { ring } from "../lib/ring.ts";
import { call } from "./client.ts";
import { WalletError, type Action, type Balance, type Info, type Payment, type Position, type Preview, type TxFact, type LockedNote, type Unlock } from "./engine.ts";

const root = byId("wallet");
type Tab = "home" | "send" | "receive" | "stake" | "more";
let tab: Tab = "home";
let info: Info | null = null;
let balance: Balance | null = null;
let payments: Payment[] = [], facts: TxFact[] = [], positions: Position[] = [];
let node: string | null = null, nodeSays = "", synced = false;
let redraw: (() => void) | null = null; // refreshes the visible numbers, never a form

const words = (e: unknown): string => (e instanceof WalletError || e instanceof NodeError ? e.message : "Something went wrong on this page. Reload it.");
const lede = (t: string): HTMLElement => h("p", { class: "lede" }, t);

/** Show a screen and move the reader to its heading. */
function screen(...kids: Child[]): void {
  redraw = null;
  put(root, __DEMO__ ? h("p", { class: "demo-line" }, "Demo with made-up coins. This is not a real wallet.") : null, h("div", { class: "w" }, ...kids));
  const title = root.querySelector("h1");
  if (title) { title.tabIndex = -1; title.focus({ preventScroll: true }); }
  scrollTo(0, 0);
}
interface Field { row: HTMLElement; input: HTMLInputElement | HTMLTextAreaElement; bad(text: string): void }
function field(label: string, props: Record<string, unknown> = {}, hint: Child = null, multi = false): Field {
  const id = uid(), note = h("p", { class: "hint", id: `${id}-n` }, hint), wrong = h("p", { class: "hint note-bad", role: "alert", id: `${id}-w` });
  const input = multi ? h("textarea", { id, rows: "4", "aria-describedby": `${id}-n ${id}-w`, ...props }) : h("input", { id, "aria-describedby": `${id}-n ${id}-w`, ...props });
  input.addEventListener("input", () => { wrong.textContent = ""; input.removeAttribute("aria-invalid"); });
  return { input, row: h("div", { class: "field" }, h("label", { for: id }, label), input, hint ? note : null, wrong), bad(t) { wrong.textContent = t; input.setAttribute("aria-invalid", "true"); input.focus(); } };
}
/** A form that can be sent once at a time and says why it did not work. */
function form(button: string, fields: Child[], go: () => Promise<void>, blame: Field | null, extra: Child = null, busyText = "Working…"): HTMLFormElement {
  const b = h("button", { class: "btn" }, button), msg = h("p", { class: "msg", role: "alert" });
  return h("form", { class: "stack", novalidate: true, onsubmit: (e: Event) => {
    e.preventDefault();
    if (b.disabled) return;
    b.disabled = true; b.textContent = busyText; msg.textContent = ""; delete msg.dataset["kind"];
    void go().catch((err: unknown) => { if (blame) blame.bad(words(err)); else { msg.textContent = words(err); msg.dataset["kind"] = "bad"; } })
      .finally(() => { b.disabled = false; b.textContent = button; });
  } }, ...fields, h("div", { class: "acts" }, b, extra), msg);
}
const back = (to: () => void, label = "Back"): HTMLElement => h("button", { type: "button", class: "quiet back", onclick: to }, label);
const NEW = { type: "password", autocomplete: "new-password" }, OLD = { type: "password", autocomplete: "current-password" };

// ---- before a wallet is open ----

function enter(): void {
  info = null;
  screen(h("div", { class: "enter" },
    h("div", null, h("h1", null, "Web wallet"),
      lede("Hold a small amount of test coins in this browser. Nothing to install and no account."),
      h("div", { class: "acts" }, h("button", { class: "btn", onclick: create }, "Create a wallet"), h("button", { class: "btn line", onclick: restore }, "I have 24 words")),
      h("p", null, h("button", { class: "quiet", onclick: fromFile }, "Open a backup file")),
      trust()),
    h("div", { class: "coinlet" }, h("div", { class: "ring", "aria-hidden": "true" }, ring(0)), h("img", { src: "/coin-460.webp", alt: "", width: "460", height: "460" }))));
}
const trust = (): HTMLElement => h("p", { class: "warn after" }, h("strong", null, "You trust the site that sends you this page. "), "Whoever controls it could send a changed page and take your words. For larger amounts use the ", h("a", { href: "/run/" }, "desktop app"), ".");

function twoPasswords(): { first: Field; second: Field; value(): string } {
  const first = field("Password for this browser", NEW, "At least 8 characters; a few unrelated words are better. It locks the wallet here. It cannot replace your 24 words."), second = field("Password again", NEW);
  return { first, second, value() {
    if (first.input.value !== second.input.value) throw new WalletError("DIFFERENT", "The two passwords are not the same.");
    return first.input.value;
  } };
}
const seal = "Locking the wallet file…";

function create(): void {
  const p = twoPasswords();
  screen(h("div", { class: "narrow" }, back(enter), h("h1", null, "Create a wallet"), lede("Choose a password first. Then you will see 24 words to write on paper."),
    form("Create wallet", [p.first.row, p.second.row], async () => {
      const password = p.value();
      info = await call("create", password);
      showWords((await call("reveal", password)).split(" "), true);
    }, p.first, null, seal)));
}
function restore(): void {
  const w = field("Your 24 words", { autocomplete: "off", autocapitalize: "none", spellcheck: "false" }, "In the right order, with a space between them. They stay in this browser.", true), p = twoPasswords();
  screen(h("div", { class: "narrow" }, back(enter), h("h1", null, "Restore from words"), lede("The same words open the same wallet anywhere."),
    form("Restore wallet", [w.row, p.first.row, p.second.row], async () => {
      try { info = await call("restore", p.value(), w.input.value); }
      catch (e) { if (e instanceof WalletError && e.code !== "BAD_WORDS") { p.first.bad(e.message); return; } throw e; }
      w.input.value = ""; opened();
    }, w, null, seal)));
}
function fromFile(): void {
  const f = field("Backup file", { type: "file", accept: ".bhram,application/octet-stream" }), b = field("Password of the backup", OLD), p = twoPasswords();
  screen(h("div", { class: "narrow" }, back(enter), h("h1", null, "Open a backup file"),
    form("Open backup", [f.row, b.row, p.first.row, p.second.row], async () => {
      const file = (f.input as HTMLInputElement).files?.[0];
      if (!file) { f.bad("Choose the backup file first."); return; }
      if (file.size > 20_000_000) { f.bad("This file is too large to be a BHRAM backup."); return; }
      await call("import_backup", new Uint8Array(await file.arrayBuffer()), b.input.value, p.value());
      info = await call("info"); opened();
    }, null, null, seal)));
}
function locked(): void {
  info = null; balance = null; payments = []; facts = []; positions = []; locks = []; hidden = null;
  const p = field("Password", OLD);
  screen(h("div", { class: "narrow" }, h("h1", null, "Locked"), lede("Your wallet is on this device. Enter its password to open it."),
    form("Unlock", [p.row], async () => { info = await call("open", p.input.value); opened(); }, p, h("button", { type: "button", class: "quiet", onclick: forgot }, "Forgot the password"), "Checking…")));
  p.input.focus();
}
function forgot(): void {
  screen(h("div", { class: "narrow" }, back(locked), h("h1", null, "Forgot the password"),
    lede("Nobody can reset it. With your 24 words you can remove the wallet from this browser and restore it with a new password. Without the words the coins stay out of reach."), remove(locked)));
}
function remove(no: () => void): HTMLElement {
  const t = field("Type REMOVE to confirm", { autocomplete: "off", autocapitalize: "characters", spellcheck: "false" }, "This deletes the wallet from this browser. It does not touch the coins, but only the 24 words or a backup file bring it back.");
  return form("Remove from this browser", [t.row], async () => {
    if (t.input.value.trim().toUpperCase() !== "REMOVE") { t.bad("Type the word REMOVE."); return; }
    await call("erase"); enter();
  }, null, h("button", { type: "button", class: "quiet", onclick: no }, "Keep it"));
}

function showWords(list: string[], first: boolean): void {
  const done = h("input", { type: "checkbox" });
  screen(h("h1", null, "Your 24 words"), h("div", { class: "narrow" }, lede("Write them on paper, in this order. They are the wallet. Anyone who has them has the coins, and nobody can replace them."), h("p", { class: "warn" }, h("strong", null, "No photo, no screenshot, no cloud. "), "Those copies end up in places you do not control.")),
    h("ol", { class: "words after" }, ...list.map((w, i) => h("li", null, h("span", null, String(i + 1)), w))),
    first ? h("div", { class: "narrow after stack" }, h("label", { class: "check" }, done, h("span", null, "I wrote all 24 words on paper.")),
      h("div", { class: "acts" }, h("button", { class: "btn", onclick: () => { if (done.checked) quiz(list); else done.focus(); } }, "Check my copy"), h("button", { class: "quiet", onclick: () => opened() }, "Do this later")))
      : h("p", { class: "after" }, h("button", { class: "btn", onclick: () => go("more") }, "Done")));
}
function quiz(list: string[]): void {
  const ask = [...new Set(Array.from(crypto.getRandomValues(new Uint32Array(32)), (n) => n % 24))].slice(0, 3).sort((a, b) => a - b);
  const f = ask.map((i) => field(`Word ${i + 1}`, { autocomplete: "off", autocapitalize: "none", spellcheck: "false" }));
  screen(h("div", { class: "narrow" }, back(() => showWords(list, true), "Show the words again"), h("h1", null, "Check your paper"), lede("Type these three words from what you wrote down."),
    form("Finish", f.map((x) => x.row), async () => { await call("confirm_backup", ask.map((i, k) => [i + 1, f[k]!.input.value])); info = await call("info"); opened(); }, null)));
}

// ---- the open wallet ----

function opened(): void { tab = "home"; synced = false; go("home"); void navigator.storage?.persist?.().catch(() => false); void refresh(); touch(); }
function go(t: Tab): void { tab = t; ({ home, send, receive, stake, more })[t](); }

function purse(title: string, ...kids: Child[]): void {
  const names: [Tab, string][] = [["home", "Wallet"], ["send", "Send"], ["receive", "Receive"], ["stake", "Stake"], ["more", "More"]];
  screen(h("div", { class: "purse" },
    h("nav", { class: "tabs", "aria-label": "Wallet" }, ...names.map(([t, n]) => h("button", { type: "button", "aria-current": t === tab ? "page" : null, onclick: () => go(t) }, n))),
    h("div", null, h("h1", { class: tab === "home" ? "sr" : null }, title), ...kids)));
}

interface Line { id: string; title: string; sum: string; state: string; when: number | null; who: string }
const KIND: Record<string, [string, string]> = { transfer: ["Sent", "Received"], faucet: ["Test coins", "Test coins"], stake: ["Staked", "Staked"], unstake: ["Unstaked", "Unstaked"], bond: ["Bond posted", "Bond posted"], unbond: ["Bond returning", "Bond returning"], withdraw: ["Taken back", "Taken back"], duty_answer: ["Node check", "Reward"] };
const DONE: Partial<Record<Action["do"], string>> = { lock_up: "Budget set", release: "From a budget", combine: "Notes combined", cancel: "Cancelled a payment", private_in: "Made private", private_send: "Sent privately", private_out: "Made public" };
/** What an entry did to this wallet. `sent` in the core counts change that came straight back, so only the difference says something. */
function effect(f: TxFact): { sum: Micro; out: boolean } {
  const d = BigInt(f.received) - BigInt(f.sent), own = payments.find((p) => p.id === f.id)?.action;
  if (own && own.do !== "send" && "amount" in own) return { sum: own.amount, out: d < 0n };
  return d < 0n ? { sum: String(-d > BigInt(f.fee) ? -d - BigInt(f.fee) : 0n), out: true } : { sum: String(d), out: false };
}
const DOING: Record<Action["do"], string> = { send: "Sending", stake: "Staking", unstake: "Unstaking", withdraw: "Taking back", faucet: "Test coins", lock_up: "Setting a budget", release: "Taking from a budget", private_in: "Making private", private_send: "Sending privately", private_out: "Making public", combine: "Combining notes", cancel: "Cancelling" };
function lines(): Line[] {
  const open = payments.filter((p) => p.state !== "final").map((p): Line => ({ id: p.id, title: p.state === "refused" ? "Did not happen" : DOING[p.action.do], sum: "amount" in p.action ? amount(p.action.amount) : "", state: p.state, when: p.created_ms, who: p.action.do === "send" ? short(p.action.to) : "" }));
  const done = facts.map((f): Line => {
    const { sum, out } = effect(f), own = payments.find((p) => p.id === f.id)?.action.do, sign = f.kind === "transfer" && !(own && own !== "send" && own !== "release");
    return { id: f.id, title: (own && DONE[own]) ?? KIND[f.kind]?.[out ? 0 : 1] ?? "Entry", sum: sum === "0" ? "" : `${sign ? (out ? "−" : "+") : ""}${amount(sum)}`, state: "final", when: f.time_ms, who: f.with?.[0] ? short(f.with[0]) : "" };
  });
  return [...open, ...done];
}
const list = (rows: Line[]): HTMLElement => h("ul", { class: "rows" }, ...rows.map((l) => h("li", null, h("button", { type: "button", class: "row", onclick: () => detail(l.id) },
  h("b", null, l.title), h("span", { class: "n" }, l.sum), h("span", null, l.who || (l.state === "final" ? "" : "")), h("span", { class: "r tag", "data-state": l.state }, l.state === "pending" ? "Pending" : l.state === "refused" ? "Refused" : when(l.when))))));

function nodeLine(): HTMLElement {
  return h("p", { class: "say-node", role: "status" }, h("span", null, node === null ? "No node chosen, so this wallet cannot see its coins." : nodeSays || "Asking the node…"),
    h("button", { type: "button", class: "quiet", onclick: chooseNode }, node === null ? "Choose a node" : "Change node"));
}
function home(): void {
  const sum = h("p", { class: "total" }), under = h("p"), rows = h("div"), say = h("div"), words24 = h("div");
  let shown = 8;
  const draw = (): void => {
    sum.textContent = balance && synced ? amount(balance.available) : "…";
    under.textContent = !balance || !synced ? (node === null ? "Balance unknown" : "Reading your coins") : ["test coins you can spend", balance.pending !== "0" ? `${amount(balance.pending)} tied up in pending payments` : "", balance.staked !== "0" ? `${amount(balance.staked)} staked` : "", balance.reported !== "0" ? `${amount(balance.reported)} more in rewards that only your node vouches for` : "", balance.locked !== "0" ? `${amount(balance.locked)} set aside in budgets and locks` : "", hidden !== null && hidden !== "0" ? `${amount(hidden)} private` : ""].filter(Boolean).join(", ");
    put(say, nodeLine());
    put(words24, info && !info.backed_up ? h("p", { class: "warn after" }, h("strong", null, "Your words are not checked yet. "), "If this browser loses its data, the coins are gone. ", h("button", { type: "button", class: "quiet", onclick: () => askPassword("Show my words", async (p) => showWords((await call("reveal", p)).split(" "), true), () => go("home")) }, "Write them down now")) : null);
    const all = lines();
    put(rows, all.length ? list(all.slice(0, shown)) : h("p", { class: "empty" }, synced ? "Nothing here yet. Get test coins, or give someone your address." : "Your payments appear here once a node has answered."),
      all.length > shown ? h("p", { class: "after" }, h("button", { type: "button", class: "btn line", onclick: () => { shown += 40; draw(); } }, "Show older")) : null);
  };
  const msg = h("p", { class: "msg", role: "status" });
  purse("Wallet", sum, under, h("div", { class: "two" }, h("button", { type: "button", class: "btn", onclick: () => go("send") }, "Send"), h("button", { type: "button", class: "btn line", onclick: () => go("receive") }, "Receive")), say, words24,
    h("section", null, h("h2", null, "Payments"), rows), faucet ? h("section", null, h("h2", null, "Test coins"), h("p", { class: "hint" }, "The test network gives out a few coins for free. They have no value."), h("p", { class: "after" }, h("button", { type: "button", class: "btn line", onclick: async (e: Event) => {
      const b = e.currentTarget as HTMLButtonElement; b.disabled = true; msg.textContent = "Asking for coins…";
      try { await call("faucet"); msg.textContent = "On their way. They appear when a block contains them."; await refresh(); } catch (err) { msg.textContent = words(err); }
      b.disabled = false;
    } }, "Get test coins")), msg) : null);
  redraw = draw; draw();
}

function detail(id: string): void {
  const draw = (): void => {
    const p = payments.find((x) => x.id === id), f = facts.find((x) => x.id === id);
    const state = f ? "final" : p?.state ?? "pending";
    const what = { pending: "Sent, with no final answer yet. The wallet keeps repeating the same signed payment. It can only count once, so do not pay again.", final: "In a block that enough validators signed. It cannot be taken back.", refused: "This payment can never happen: its coins went into another final payment, or its time ran out before a block took it. It cost no fee." }[state];
    const e = f ? effect(f) : null, sum = e ? (e.sum === "0" ? null : e.sum) : p && "amount" in p.action ? p.action.amount : null, to = f?.with?.[0] ?? (p?.action.do === "send" ? p.action.to : null);
    put(box, h("p", { class: "lede" }, what), p?.node_said && state === "pending" ? h("p", { class: "warn after" }, `The node said: ${p.node_said}`) : null,
      h("dl", { class: "pairs after" }, ...([["Amount", sum === null ? null : amount(sum)], ["Fee", amount(f?.fee ?? p?.fee ?? null)], [e && !e.out ? "From" : "To", to], ["Block", f ? count(f.height) : null], ["Time", f ? new Date(f.time_ms).toLocaleString() : p ? new Date(p.created_ms).toLocaleString() : null], ["Payment number", h("code", null, id)]] as [string, Child][]).filter(([, v]) => v).map(([k, v]) => h("div", null, h("dt", null, k), h("dd", null, v)))),
      h("div", { class: "acts after" }, state === "pending" && p?.action.do !== "cancel" ? h("button", { type: "button", class: "btn line", onclick: () => void review({ do: "cancel", payment: id }) }, "Cancel this payment") : null, state === "pending" ? h("button", { type: "button", class: "quiet", onclick: () => void call("resend", true).then(refresh) }, "Send it again now") : null));
    title.textContent = { pending: "Pending", final: "Final", refused: "Refused" }[state];
  };
  const box = h("div"), title = h("h1");
  tab = "home";
  purse("", back(() => go("home")), title, box);
  root.querySelector("h1.sr")?.remove();
  redraw = draw; draw();
}

function send(prefill?: { to: string; amount: Micro | null }): void {
  const to = field("To", { autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "bhr1… or a payment link", value: prefill?.to ?? "" });
  const sum = field("Amount", { inputmode: "decimal", autocomplete: "off", class: "big-in", placeholder: "0", value: prefill?.amount ? amount(prefill.amount) : "" }, h("button", { type: "button", class: "quiet", onclick: async () => { sum.input.value = amount(await call("max_sendable")).replaceAll(",", ""); } }, "Use everything"));
  to.input.addEventListener("change", () => { if (/^bhram:/i.test(to.input.value.trim())) void call("read_request", to.input.value).then((r) => { to.input.value = r.to; if (r.amount) sum.input.value = amount(r.amount); }).catch((e: unknown) => to.bad(words(e))); });
  purse("Send", h("div", { class: "narrow after" }, form("Review payment", [to.row, sum.row], async () => {
    let target: string;
    try { target = await payee(to.input.value); } catch (e) { to.bad(words(e)); return; }
    let micro: Micro;
    try { micro = await call("parse_amount", sum.input.value); } catch (e) { sum.bad(words(e)); return; }
    await review({ do: "send", to: target, amount: micro }, () => send({ to: target, amount: micro }));
  }, sum, null, "Preparing…")));
}

const TITLE: Record<Action["do"], [string, string]> = { send: ["Check and send", "Send now"], stake: ["Check and stake", "Stake now"], unstake: ["Check and unstake", "Unstake now"], withdraw: ["Take back", "Take back"], faucet: ["Get test coins", "Get them"], lock_up: ["Check the budget", "Set this budget"], release: ["Take the coins", "Take them"], private_in: ["Make coins private", "Make private"], private_send: ["Check and send privately", "Send privately"], private_out: ["Make coins public", "Make public"], combine: ["Combine notes", "Combine now"], cancel: ["Cancel a payment", "Cancel it"] };
async function review(action: Action, edit: () => void = () => go("home")): Promise<void> {
  let p: Preview;
  try { p = await call("prepare", action); } catch (e) { if (action.do === "cancel") { screen(h("div", { class: "narrow" }, back(() => go("home")), h("h1", null, "Not possible"), lede(words(e)))); return; } throw e; }
  const whom = action.do === "send" || action.do === "private_send" ? action.to : action.do === "lock_up" ? action.template.to : null;
  const [title, button] = TITLE[action.do], self = action.do === "send" && action.to === info?.address;
  purse(title, h("div", { class: "narrow after stack" },
    action.do === "cancel" ? lede("The wallet spends the same coins back to you. Only one of the two can ever become final, so if the first payment is already through, this one does nothing.") : null,
    action.do === "lock_up" ? lede(`This address may take up to ${amount(action.template.limit)} ${every(action.template.period_ms)}. The network enforces it.${action.template.revocable ? " You can take the rest back at any time." : " You cannot take it back."}`) : null,
    action.do === "private_in" ? lede("Everyone can see that you move this amount in. What you do with it afterwards is hidden.") : action.do === "private_out" ? lede("Everyone can see this amount arrive at your address. Moving the same amount in and out soon after each other gives you away.") : null,
    whom !== null ? h("div", null, h("p", { class: "label" }, "To"), h("p", { class: "addr" }, ...groups(whom).map((g) => h("span", null, g))), h("p", { class: "hint" }, "Compare the first and last letters with what you were given.")) : null,
    self ? h("p", { class: "warn" }, "This is your own address. The only effect is the fee.") : null,
    p.same_as_pending ? h("p", { class: "warn" }, h("strong", null, "You already have a pending payment like this. "), "If you send this one too, you pay twice.") : null,
    h("dl", { class: "pairs" }, ...([["Amount", p.amount !== "0" ? amount(p.amount) : null], ["Network fee", amount(p.fee)], p.receives !== "0" ? ["You receive", amount(p.receives)] : [action.do === "stake" || action.do === "lock_up" ? "Leaves your balance" : "Total", amount(p.total)]] as [string, string | null][]).filter(([, v]) => v).map(([k, v]) => h("div", null, h("dt", null, k), h("dd", null, v)))),
    form(button, [], async () => { const paid = await call("confirm", p.draft); payments = await call("payments"); detail(paid.id); void refresh(); }, null, h("button", { type: "button", class: "quiet", onclick: edit }, action.do === "send" ? "Change something" : "Back"), "Signing…")));
}

function receive(): void {
  const me = info!.address, qr = h("div", { class: "qr" }), copy = h("p", { class: "msg", role: "status" });
  const sum = field("Ask for an amount (optional)", { inputmode: "decimal", autocomplete: "off", placeholder: "0" });
  let link = "";
  const draw = async (): Promise<void> => {
    let micro: Micro | null = null;
    if (sum.input.value.trim()) try { micro = await call("parse_amount", sum.input.value); } catch (e) { sum.bad(words(e)); return; }
    link = await call("write_request", { to: me, amount: micro, note: null });
    const q = await call("qr", link);
    let d = "";
    for (let i = 0; i < q.dark.length; i++) if (q.dark[i] === "1") d += `M${i % q.size} ${Math.floor(i / q.size)}h1v1h-1z`;
    put(qr, svg("svg", { viewBox: `0 0 ${q.size} ${q.size}`, role: "img", "aria-label": micro ? `QR code asking for ${amount(micro)} coins` : "QR code of your address", "shape-rendering": "crispEdges" }, svg("path", { d, fill: "#000" })));
  };
  sum.input.addEventListener("input", () => void draw());
  const put2 = async (what: string, text: string): Promise<void> => { try { await navigator.clipboard.writeText(text); copy.textContent = `${what} copied.`; } catch { copy.textContent = "This browser did not allow copying. Select the address and copy it by hand."; } };
  purse("Receive", h("div", { class: "give" }, qr, h("div", { class: "stack" }, h("div", null, h("p", { class: "label" }, "Your address"), h("p", { class: "addr" }, ...groups(me).map((g) => h("span", null, g)))),
    h("div", { class: "acts" }, h("button", { type: "button", class: "btn", onclick: () => void put2("Address", me) }, "Copy address"), h("button", { type: "button", class: "quiet", onclick: () => void put2("Payment link", link) }, "Copy payment link")), copy, sum.row,
    h("p", { class: "hint" }, "Addresses are public. Anyone who knows yours can see what it receives and spends."))));
  void draw();
}

function stake(): void {
  const have = h("div"), sum = field("Amount to stake", { inputmode: "decimal", autocomplete: "off", class: "big-in", placeholder: "0" });
  const draw = (): void => put(have, positions.length ? h("ul", { class: "rows" }, ...positions.map((p) => h("li", null, h("div", { class: "row" }, h("b", null, amount(p.amount)), h("span", { class: "r" }, p.kind === "stake" ? h("button", { type: "button", class: "quiet", onclick: () => void review({ do: "unstake", position: p.id }, () => go("stake")).catch((e: unknown) => sum.bad(words(e))) }, "Unstake") : p.ready_ms && p.ready_ms > Date.now() ? `Ready ${new Date(p.ready_ms).toLocaleString()}` : h("button", { type: "button", class: "quiet", onclick: () => void review({ do: "withdraw", position: p.id }, () => go("stake")).catch((e: unknown) => sum.bad(words(e))) }, "Take back")))))) : h("p", { class: "empty" }, "Nothing is staked."));
  purse("Stake", h("div", { class: "narrow after" }, lede("Staked coins are locked. They earn a share of new coins only while a node with this wallet is running and answers a check once per epoch. This web page is not a node: to earn, use the desktop app."),
    form("Review", [sum.row], async () => { await review({ do: "stake", amount: await call("parse_amount", sum.input.value) }, () => go("stake")); }, sum, null, "Preparing…")), h("section", null, h("h2", null, "Staked now"), have));
  redraw = draw; draw();
}

const PERIODS: [string, number][] = [["an hour", 3_600_000], ["a day", 86_400_000], ["a week", 604_800_000], ["30 days", 2_592_000_000]];
const every = (ms: number): string => { const p = PERIODS.find(([, n]) => n === ms); return p ? (p[0].startsWith("a") ? p[0] : `every ${p[0]}`) : `every ${count(Math.round(ms / 60_000))} minutes`; };

/** Allowances: the network lets one address take a set amount per period. */
function budgets(): void {
  const list = h("div"), msg = h("p", { class: "msg", role: "alert" });
  const act = (note: string, how: Unlock) => () => void review({ do: "release", note, how }, budgets).catch((e: unknown) => { msg.textContent = words(e); msg.dataset["kind"] = "bad"; });
  const draw = (): void => {
    const mine = locks.flatMap((l) => (l.lock.template === "allowance" ? [{ ...l, lock: l.lock }] : []));
    put(list, mine.length ? h("ul", { class: "rows" }, ...mine.map(({ id, value, lock }) => { const giver = lock.from === info?.address; return h("li", null, h("div", { class: "row" },
      h("b", null, `${amount(value)} left`), h("span", { class: "n" }, `${amount(lock.limit)} ${every(lock.period_ms)}`),
      h("span", null, giver ? `For ${short(lock.to)}` : `From ${short(lock.from)}, ${amount(lock.available_now)} free now`),
      h("span", { class: "r" }, giver ? (lock.revocable ? h("button", { type: "button", class: "quiet", onclick: act(id, { by: "key" }) }, "Take back") : "Cannot be taken back")
        : lock.to === info?.address && lock.available_now !== "0" ? h("button", { type: "button", class: "quiet", onclick: act(id, { by: "draw", amount: lock.available_now }) }, "Take it") : ""))); }))
      : h("p", { class: "empty" }, "No budgets yet."));
  };
  const to = field("Who may spend", { autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "bhr1…" }, "The address of the program's own wallet. Never give a program your 24 words.");
  const all = field("Coins to set aside", { inputmode: "decimal", autocomplete: "off", placeholder: "0" }), limit = field("At most", { inputmode: "decimal", autocomplete: "off", placeholder: "0" });
  const from = field("Whose budget", { autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "bhr1…" }, "The address that set it up for you.");
  const id = "budget-period", period = h("select", { id }, ...PERIODS.map(([n, ms]) => h("option", { value: String(ms) }, n))); period.value = "86400000";
  const undo = h("input", { type: "checkbox" }); undo.checked = true;
  const micro = async (f: Field): Promise<Micro | null> => { try { return await call("parse_amount", f.input.value); } catch (e) { f.bad(words(e)); return null; } };
  purse("Budgets", back(() => go("more")), h("div", { class: "narrow after" }, lede("Let a software agent or a person spend a little at a time. The network itself refuses more than you allow, even if the program goes wrong."), h("h2", { class: "form-title" }, "New budget"),
    form("Review budget", [to.row, all.row, h("div", { class: "pair" }, limit.row, h("div", { class: "field" }, h("label", { for: id }, "In"), period)), h("label", { class: "check" }, undo, h("span", null, "I can take the rest back at any time."))], async () => {
      let target: string;
      try { target = await payee(to.input.value); } catch (e) { to.bad(words(e)); return; }
      const sum = await micro(all), max = sum === null ? null : await micro(limit);
      if (sum === null || max === null) return;
      await review({ do: "lock_up", amount: sum, template: { template: "allowance", to: target, limit: max, period_ms: Number(period.value), revocable: undo.checked } }, budgets);
    }, all, null, "Preparing…")), h("section", null, h("h2", null, "Budgets now"), list, msg),
    h("section", null, h("h2", null, "Someone gave you a budget"), h("div", { class: "narrow" }, form("Look for budgets", [from.row], async () => { try { await call("watch", await payee(from.input.value)); } catch (e) { from.bad(words(e)); return; } await refresh(); }, from, null, "Looking…"))));
  redraw = draw; draw();
}

function privately(): void {
  if (!hasPrivate) {
    purse("Private coins", back(() => go("more")), h("div", { class: "narrow after stack" }, lede("The private pool is being built. In it you can pay without showing who paid whom or how much."),
      h("p", { class: "warn" }, h("strong", null, "Not in this version yet. "), "Every payment you make here today is public.")));
    return;
  }
  const sum = h("p", { class: "total" }), to = field("To", { autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "bhr1…" }), pay = field("Amount to send", { inputmode: "decimal", autocomplete: "off", placeholder: "0" }), move = field("Amount to move", { inputmode: "decimal", autocomplete: "off", placeholder: "0" });
  const shift = (kind: "private_in" | "private_out") => async (): Promise<void> => { await review({ do: kind, amount: await call("parse_amount", move.input.value) }, privately); };
  purse("Private coins", back(() => go("more")), sum, h("p", null, "private coins you can spend"), h("div", { class: "narrow after" },
    h("h2", { class: "form-title" }, "Send privately"), form("Review payment", [to.row, pay.row], async () => { let target: string; try { target = await payee(to.input.value); } catch (e) { to.bad(words(e)); return; } await review({ do: "private_send", to: target, amount: await call("parse_amount", pay.input.value) }, privately); }, pay, null, "Preparing…"),
    h("h2", { class: "form-title" }, "Move coins in or out"), form("Make private", [move.row], shift("private_in"), move, h("button", { type: "button", class: "btn line", onclick: () => void shift("private_out")().catch((e: unknown) => move.bad(words(e))) }, "Make public"), "Preparing…"),
    h("p", { class: "hint after" }, "Moving in and out is public, with the amount. The node you use still sees your internet address.")));
  redraw = () => { sum.textContent = hidden === null ? "…" : amount(hidden); }; redraw();
}

/** An address, or the address inside a payment link. The core checks both. */
async function payee(text: string): Promise<string> {
  const t = text.trim();
  if (/^bhram:/i.test(t)) return (await call("read_request", t)).to;
  if (!await call("valid_address", t)) throw new WalletError("BAD_ADDRESS", "Not a valid address: check it for a missing or wrong letter.");
  return t;
}

function askPassword(title: string, then: (p: string) => Promise<void>, no: () => void = () => go("more")): void {
  const p = field("Password", OLD);
  screen(h("div", { class: "narrow" }, back(no), h("h1", null, title), lede("Enter your password to continue."), form("Continue", [p.row], () => then(p.input.value), p, null, "Checking…")));
  p.input.focus();
}
function more(): void {
  const item = (title: string, text: string, onclick: () => void): HTMLElement => h("li", null, h("button", { type: "button", class: "row", onclick }, h("b", null, title), h("span"), h("span", null, text)));
  purse("More", h("ul", { class: "rows after" },
    item("Budgets", "Let a program or a person spend up to a limit.", budgets),
    item("Private coins", hasPrivate ? "Pay without showing who, whom or how much." : "Not in this version yet.", privately),
    item("Lock now", "Locks by itself after 10 minutes without use.", () => void call("lock").then(locked)),
    item("Save a backup file", "Encrypted. Holds your words and payment list.", backup),
    item("Show my 24 words", "Only when nobody can see your screen.", () => askPassword("Show my words", async (p) => showWords((await call("reveal", p)).split(" "), false))),
    item("Node", node === null ? "None chosen" : node.replace("https://", ""), chooseNode),
    item("Change password", "For this browser only.", changePassword),
    item("Remove from this browser", "Deletes the wallet here.", () => screen(h("div", { class: "narrow" }, back(() => go("more")), h("h1", null, "Remove wallet"), info?.backed_up ? null : h("p", { class: "warn after" }, h("strong", null, "Your words have not been checked. "), "Without them these coins are lost for good."), h("div", { class: "after" }, remove(() => go("more"))))))), h("p", { class: "hint after" }, "Payments without internet are not possible here: a browser has no security chip and cannot talk to a phone next to you. They are planned for the phone and desktop apps."), trust());
}
function backup(): void {
  const p = field("Wallet password", OLD), n1 = field("Password for the backup file", NEW, "At least 8 characters; a few unrelated words are better. You need it to open the file."), n2 = field("Backup password again", NEW);
  screen(h("div", { class: "narrow" }, back(() => go("more")), h("h1", null, "Backup file"), lede("Keep the file and its password in different places. The 24 words on paper are still the backup that matters most."),
    form("Save file", [p.row, n1.row, n2.row], async () => {
      if (n1.input.value !== n2.input.value) { n1.bad("The two passwords are not the same."); return; }
      const bytes = await call("export_backup", p.input.value, n1.input.value), url = URL.createObjectURL(new Blob([bytes as Uint8Array<ArrayBuffer>]));
      const a = h("a", { href: url, download: `bhram-backup-${new Date().toISOString().slice(0, 10)}.bhram` }); a.click(); setTimeout(() => URL.revokeObjectURL(url), 10_000);
      screen(h("div", { class: "narrow" }, h("h1", null, "File handed to your browser"), lede("Look in your downloads and make sure it is there. This page cannot see whether it was saved."), h("button", { class: "btn", onclick: () => go("more") }, "Done")));
    }, p, null, "Encrypting…")));
}
function changePassword(): void {
  const o = field("Current password", OLD), p = twoPasswords();
  screen(h("div", { class: "narrow" }, back(() => go("more")), h("h1", null, "Change password"), h("div", { class: "after" }, form("Change password", [o.row, p.first.row, p.second.row], async () => { await call("change_password", o.input.value, p.value()); go("more"); }, o, null, seal))));
}
function chooseNode(): void {
  const u = field("Node address", { inputmode: "url", autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "https://node.example", value: savedNode() ?? node ?? "" }, "A node sees your IP address and which address you ask about. It never gets your keys. It could hide payments from you, so pick one you trust.");
  const use = async (text: string): Promise<void> => {
    const url = nodeUrl(text), s = await new NodeClient(url).status();
    if (s.network !== __NETWORK_ID__) throw new NodeError("OTHER_NETWORK", `This node belongs to another network (${s.network}).`, true);
    saveNode(url); node = url; synced = false; nodeSays = ""; await call("set_node", url); go("home"); void refresh();
  };
  screen(h("div", { class: "narrow" }, back(() => go(tab)), h("h1", null, "Choose a node"), lede("The wallet asks one node about your coins and hands your payments to it. A web page cannot hide your internet address through Tor or Nym."),
    form("Use this node", [u.row], () => use(u.input.value), u, h("button", { type: "button", class: "quiet", onclick: () => void use(LOCAL_NODE).catch((e: unknown) => u.bad(`${words(e)} ${localHelp()}`)) }, "Use the node on this computer"), "Asking the node…")));
}

// ---- keeping up ----

let faucet = false, busy = false, hasPrivate = false, hidden: Micro | null = null, locks: LockedNote[] = [];
async function refresh(): Promise<void> {
  if (busy || !info) return;
  busy = true;
  try {
    if (node !== null) {
      try { const r = await call("sync"); synced = true; nodeSays = `Up to block ${count(r.height)}, through ${node.replace("https://", "")}`; }
      catch (e) { if (e instanceof WalletError && e.code === "LOCKED") return; nodeSays = `${words(e)} ${synced ? "What you see may be old." : ""}`.trim(); }
      await call("resend", false);
    }
    [info, balance, payments, facts, positions, locks, hidden] = await Promise.all([call("info"), call("balance"), call("payments"), call("history", 0, 200), call("positions"), call("locks"), hasPrivate ? call("private_balance") : null]);
    redraw?.();
  } catch (e) { if (!(e instanceof WalletError && e.code === "LOCKED")) { nodeSays = `The wallet could not be read: ${words(e)}`; redraw?.(); } }
  finally { busy = false; }
}
setInterval(() => { if (!document.hidden) void refresh(); }, 4000);

let last = Date.now();
const touch = (): void => { last = Date.now(); };
for (const e of ["pointerdown", "keydown"]) addEventListener(e, touch, { passive: true });
const lockIfIdle = (): void => { if (info && Date.now() - last > 600_000) void call("lock").then(locked); };
setInterval(lockIfIdle, 15_000);
document.addEventListener("visibilitychange", () => { if (!document.hidden) { lockIfIdle(); void refresh(); } });

function bar(text: string, button: string, act: () => void): void {
  document.querySelector(".update")?.remove();
  document.body.append(h("div", { class: "update", role: "status" }, h("span", null, text), h("button", { type: "button", class: "quiet", onclick: act }, button)));
}
/** The stored copy never pretends to be current: ask the host, and say so. */
async function sayIfOld(): Promise<void> {
  const sw = navigator.serviceWorker?.controller;
  if (!sw) return;
  const mine = await new Promise<string>((ok) => { const c = new MessageChannel(); c.port1.onmessage = (e: MessageEvent<string>) => ok(e.data); sw.postMessage("which-version", [c.port2]); });
  try {
    const now = (await (await fetch("/version.json", { cache: "no-store" })).json()) as { build?: unknown };
    if (typeof now.build === "string" && now.build !== mine && !document.querySelector(".update")) bar("This wallet page is older than the one on the site.", "Reload", () => location.reload());
  } catch { bar("You are offline. This is the stored copy of the wallet page.", "Hide", () => document.querySelector(".update")?.remove()); }
}

void (async () => {
  if (!("indexedDB" in window) || !("Worker" in window)) { screen(h("div", { class: "narrow" }, h("h1", null, "Web wallet"), lede("This browser is too old for the wallet. Update it, or use the desktop app."))); return; }
  screen(h("p", { class: "wait", role: "status" }, "Starting the wallet…"));
  try {
    if (!await call("ready")) {
      screen(h("div", { class: "narrow" }, h("h1", null, "Web wallet"), lede("The wallet program is not part of this site yet. When it is, it will appear here. Until then, use the desktop app."), h("a", { class: "btn", href: "/run/" }, "Get the app")));
      return;
    }
    try { node = startNode(); if (node) await call("set_node", node); } catch { node = null; saveNode(null); }
    ({ faucet, private: hasPrivate } = await call("features"));
    const p = await call("presence");
    if (p === "none") enter(); else locked();
  } catch (e) { screen(h("div", { class: "narrow" }, h("h1", null, "The wallet could not start"), lede(words(e)))); }
  void watchUpdates((apply) => bar("A new version of the wallet is ready.", "Update now", () => { if (payments.some((p) => p.sends === 0 && p.state === "pending")) return; apply(); }));
  void sayIfOld();
})();
