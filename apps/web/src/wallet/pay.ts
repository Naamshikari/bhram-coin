// The list of payments, one payment on its way, and the second step before
// anything is signed: the exact cost.
import { h, put, type Child } from "../lib/dom.ts";
import { amount, count, short, when, type Micro } from "../lib/format.ts";
import { call } from "./client.ts";
import type { Action, AssetChange, CallPreview, Id, Payment, Preview, TxFact } from "./engine.ts";
import { seal } from "./engrave.ts";
import { handOver } from "./joint.ts";
import { live } from "./live.ts";
import { passage } from "./passage.ts";
import { app, now, words } from "./state.ts";
import { addr, back, form, lede, narrow, onLeave, onRefresh, page, pairs, press, says } from "./ui.ts";

interface Line { id: string; title: string; sum: string; state: string; when: number | null; who: string }
const KIND: Record<string, [string, string]> = {
  transfer: ["Sent", "Received"], faucet: ["Coins from the network", "Coins from the network"], stake: ["Staked", "Staked"], unstake: ["Unstaked", "Unstaked"], bond: ["Bond posted", "Bond posted"], unbond: ["Bond returning", "Bond returning"],
  withdraw: ["Taken back", "Taken back"], dutyanswer: ["Node check", "Reward"], duty_reward: ["Reward", "Reward"], vote_reward: ["Reward for votes", "Reward for votes"], module_payout: ["Paid out by the network", "Paid out by the network"],
  private_send: ["Sent privately", "Sent privately"], private_received: ["Received privately", "Received privately"], private_in: ["Made private", "Made private"], private_out: ["Made public", "Made public"],
  recovery_started: ["Recovery started", "Recovery started"], recovery_of_this_wallet: ["Someone started to take this wallet over", "Someone started to take this wallet over"], cancelrecovery: ["Recovery stopped", "Recovery stopped"], backuptransfer: ["Moved with the backup key", "Moved with the backup key"],
  program_published: ["Contract published", "Contract published"], program_called: ["Contract used", "Contract used"], program_changed: ["Contract changed", "Contract changed"], asset_sent: ["Asset sent", "Asset received"], island_locked: ["Locked for an island", "Locked for an island"], island_claimed: ["From an island", "From an island"],
};
const DONE: Partial<Record<Action["do"], string>> = { lock_up: "Set aside", release: "From a lock", combine: "Notes combined", cancel: "Cancelled a payment", private_in: "Made private", private_send: "Sent privately", private_out: "Made public", private_combine: "Private notes combined", cancel_recovery: "Recovery stopped", collect: "Brought here", recover: "Recovery started", program_publish: "Contract published", program_start: "Contract started", program_call: "Contract used", program_upgrade: "Contract changed", asset_send: "Asset sent" };
const DOING: Record<Action["do"], string> = { bond: "Posting a bond", unbond: "Ending a bond", offline_deposit: "Setting coins aside for offline", offline_withdraw: "Taking an offline deposit back", offline_register: "Registering an offline device", offline_make: "Making an offline note", offline_claim: "Claiming an offline note", island_open: "Opening an island", island_join: "Joining an island", island_leave: "Leaving an island", island_collect: "Collecting from an island", island_lock: "Locking for an island", island_claim: "Claiming an island payment", island_report: "Reporting a copied note", send: "Sending", stake: "Staking", unstake: "Unstaking", withdraw: "Taking back", faucet: "Coins from the network", lock_up: "Setting coins aside", release: "Taking from a lock", private_in: "Making private", private_send: "Sending privately", private_out: "Making public", private_combine: "Combining private notes", combine: "Combining notes", cancel_recovery: "Stopping the recovery", collect: "Bringing coins here", recover: "Starting a recovery", cancel: "Cancelling", program_publish: "Publishing a contract", program_start: "Starting a contract", program_call: "Using a contract", program_upgrade: "Changing a contract", asset_send: "Sending an asset" };
const sends = (a: Action | undefined): a is Extract<Action, { do: "send" | "private_send" | "asset_send" }> => a?.do === "send" || a?.do === "private_send" || a?.do === "asset_send";

/** What an entry did to this wallet. `sent` in the core counts change that came straight back, so only the difference says something. */
function effect(f: TxFact): { sum: Micro; out: boolean } {
  const own = now.payments.find((p) => p.id === f.id)?.action, moved = f.kind === "private_in" || f.kind === "private_out";
  const i = BigInt(f.private_received), o = BigInt(f.private_sent), hidden = !moved && (i > 0n || o > 0n);
  if (moved && !(own && "amount" in own)) return { sum: String(i > o ? i - o : BigInt(f.received)), out: false };
  const d = hidden ? i - o : BigInt(f.received) - BigInt(f.sent);
  if (own && own.do !== "send" && own.do !== "private_send" && "amount" in own) return { sum: own.amount, out: d < 0n };
  return d < 0n ? { sum: String(-d > BigInt(f.fee) ? -d - BigInt(f.fee) : 0n), out: true } : { sum: String(d), out: false };
}
export function lines(): Line[] {
  const open = now.payments.filter((p) => p.state !== "final").map((p): Line => ({ id: p.id, title: p.state === "refused" ? "Did not happen" : DOING[p.action.do], sum: "amount" in p.action ? amount(p.action.amount) : "", state: p.joint?.waits ? "waits" : p.state, when: p.created_ms, who: sends(p.action) ? short(p.action.to) : "" }));
  const done = now.facts.map((f): Line => {
    const { sum, out } = effect(f), own = now.payments.find((p) => p.id === f.id)?.action.do, sign = own ? own === "send" || own === "release" || own === "private_send" : ["transfer", "private_send", "private_received", "module_payout"].includes(f.kind);
    return { id: f.id, title: (own && DONE[own]) ?? KIND[f.kind]?.[out ? 0 : 1] ?? "Entry", sum: sum === "0" ? "" : `${sign ? (out ? "−" : "+") : ""}${amount(sum)}`, state: "final", when: f.time_ms, who: f.with[0] ? short(f.with[0]) : "" };
  });
  return [...open, ...done];
}
const STATE: Record<string, string> = { pending: "Pending", refused: "Refused", waits: "Needs another signature" };
export const list = (all: Line[]): HTMLElement => h("ul", { class: "rows" }, ...all.map((l) => h("li", null, h("button", { type: "button", class: "row", onclick: () => detail(l.id) },
  h("b", null, l.title), h("span", { class: "n" }, l.sum), h("span", null, l.who), h("span", { class: "r tag", "data-state": l.state === "waits" ? "pending" : l.state }, STATE[l.state] ?? when(l.when))))));

const WHAT = {
  pending: "Sent, with no final answer yet. The wallet keeps repeating the same signed payment. It can only count once, so do not pay again.",
  final: "In a block that enough validators signed. It cannot be taken back.",
  refused: "This payment can never happen: its coins went into another final payment, or its time ran out before a block took it. It cost no fee.",
};
const NAME = { pending: "Pending", final: "Final", refused: "Refused" };

/** One payment: the picture of its way, drawn from what the node really said, and the facts. */
export function detail(id: string): void {
  const box = h("div"), title = h("span"), acts = says();
  const own = now.payments.find((x) => x.id === id), fact = now.facts.find((x) => x.id === id), a = own?.action;
  // Drawn for payments from one person to another; the rest has no far side.
  const far = a && (a.do === "send" || a.do === "private_send") ? a.to : fact?.with[0] ?? null;
  const e = fact ? effect(fact) : null, sum = a && "amount" in a ? a.amount : e?.sum ?? null, inward = e !== null && !e.out && !a;
  const old = fact !== undefined && !live.known(id) ? fact.height : null, me = now.info?.address ?? "";
  const way = far && sum && sum !== "0" && !own?.joint?.waits ? passage(id, sum, inward ? far : me, inward ? me : far, old) : null;
  now.route = "history";
  page("history", "", "", back(() => app.go("history")), h("h1", null, title), box, way ? h("section", { class: "way-box", "aria-label": "Where the payment is" }, way.el) : null, h("div", { class: "facts-box" }), acts.el);
  if (way) onLeave(way.stop);
  document.querySelector(".part > .head")?.remove();
  const facts = document.querySelector<HTMLElement>(".facts-box")!;
  onRefresh(() => {
    const p = now.payments.find((x) => x.id === id), f = now.facts.find((x) => x.id === id), state = f ? "final" : p?.state ?? "pending";
    const r = f ? effect(f) : null, value = r ? (r.sum === "0" ? null : r.sum) : p && "amount" in p.action ? p.action.amount : null, to = f?.with[0] ?? (sends(p?.action) ? p.action.to : null);
    title.textContent = p?.joint?.waits ? "Needs another signature" : NAME[state];
    put(box, h("p", { class: "lede" }, p?.joint?.waits ? `Nothing was sent. Another wallet has to sign it before ${new Date(p.joint.until_ms).toLocaleString()}. Until then its coins are set aside.` : WHAT[state]), p?.node_said && state === "pending" ? h("p", { class: "warn after" }, `The node said: ${p.node_said}`) : null);
    way?.set(state);
    put(facts, pairs(["Amount", value === null ? null : amount(value)], ["Fee", amount(f?.fee ?? p?.fee ?? null)], [r && !r.out ? "From" : "To", to ? short(to) : null], ["Block", f ? count(f.height) : null], ["Time", f ? new Date(f.time_ms).toLocaleString() : p ? new Date(p.created_ms).toLocaleString() : null], ["Payment number", h("code", null, id)]),
      h("div", { class: "acts after" },
        p?.joint?.waits ? press("Show it for the other wallet", "btn", () => handOver(id), acts) : null,
        state === "pending" && p?.action.do !== "cancel" ? press("Cancel this payment", "btn line", () => review({ do: "cancel", payment: id }), acts) : null,
        state === "pending" && !p?.joint?.waits ? press("Send it again now", "quiet", async () => { await call("resend", true); await app.refresh(); }, acts) : null));
  });
}

const TITLE: Partial<Record<Action["do"], [string, string]>> = { send: ["Check and send", "Send now"], stake: ["Check and stake", "Stake now"], unstake: ["Check and unstake", "Unstake now"], withdraw: ["Take back", "Take back"], faucet: ["Coins from the network", "Get them"], lock_up: ["Check the lock", "Set them aside"], release: ["Take the coins", "Take them"], private_in: ["Make coins private", "Make private"], private_send: ["Check and send privately", "Send privately"], private_out: ["Make coins public", "Make public"], private_combine: ["Combine private notes", "Combine now"], cancel_recovery: ["Stop the recovery", "Stop it now"], collect: ["Bring the coins here", "Bring them here"], recover: ["Take the wallet over", "Start the recovery"], combine: ["Combine notes", "Combine now"], cancel: ["Cancel a payment", "Cancel it"], program_publish: ["Publish a contract", "Publish it"], program_start: ["Start a contract", "Start it"], program_call: ["Use a contract", "Confirm"], program_upgrade: ["Change a contract", "Confirm"], asset_send: ["Send an asset", "Send now"] };
const PERIOD: [number, string][] = [[3_600_000, "an hour"], [86_400_000, "a day"], [604_800_000, "a week"], [2_592_000_000, "every 30 days"]];
export const every = (ms: number): string => PERIOD.find(([n]) => n === ms)?.[1] ?? `every ${count(Math.round(ms / 60_000))} minutes`;

/** What the person has to know about this one action, before the numbers. */
function meaning(a: Action): string | null {
  switch (a.do) {
    case "cancel": return "The wallet spends the same coins back to you. Only one of the two can ever become final, so if the first payment is already through, this one does nothing.";
    case "lock_up": return a.template.template === "allowance" ? `This address may take up to ${amount(a.template.limit)} ${every(a.template.period_ms)}. The network enforces it.${a.template.revocable ? " You can take the rest back at any time." : " You cannot take it back."}`
      : a.template.template === "timelock" ? `Nobody can move these coins before ${new Date(a.template.unlock_at_ms).toLocaleString()}, not even you.` : null;
    case "private_in": return "Everyone can see that you move this amount in. What you do with it afterwards is hidden.";
    case "private_out": return "Everyone can see this amount arrive at your address. Moving the same amount in and out soon after each other gives you away.";
    case "private_send": return "Nobody but the two of you sees this payment. This page makes the proof when you confirm; keep it open until it is done.";
    case "recover": return `In seven days every right of ${short(a.from)} passes to this wallet: its coins, stakes, limits and locks. Until then its own keys still work, and whoever has them can stop this.`;
    case "cancel_recovery": return "The recovery ends at once. Whoever started it has your 24 words and can start again, so move your coins to a new wallet afterwards.";
    case "program_publish": return "Once it is final it is public and can never be removed. Then you and everyone else can start it.";
    default: return null;
  }
}
/** What a contract does to this wallet at worst. */
function effects(c: CallPreview): Child[] {
  const side = (gives: boolean, title: string): Child => {
    const all = c.changes.filter((x) => x.gives === gives);
    return all.length ? h("div", null, h("h2", { class: "form-title" }, title), h("ul", { class: "rows" }, ...all.map((x) => h("li", null, h("div", { class: "row" }, h("b", null, assetName(x.asset, x.symbol)), h("span", { class: "n" }, units(x.units, x.decimals))))))) : null;
  };
  return [side(true, "You give at most"), side(false, "You get at least"), c.changes.length ? h("p", { class: "hint" }, "The network refuses it if it would turn out worse than this.") : null,
    c.signs_inside ? h("p", { class: "warn" }, "This contract sees your signature and may act in your name, within its rules, for this one use.") : null,
    c.promises.length ? h("details", null, h("summary", null, "What it promises"), h("ul", { class: "claims" }, ...c.promises.map((x) => h("li", null, h("code", null, x))))) : null,
    h("p", { class: "hint" }, c.can_change ? "Its rules can be replaced after a public waiting time." : "Its rules can never change.")];
}
/** Names can be copied, numbers cannot: the number is always there too. */
export const assetName = (id: Id | null, symbol: string): string => (id === null ? "BHRAM" : `${symbol || "No name"} (${short(id, 6, 4)})`);
/** Smallest units as a number with its decimals. Display only. */
export function units(u: AssetChange["units"], decimals: number): string {
  if (!/^\d{1,40}$/.test(u)) return "unknown";
  const s = u.padStart(decimals + 1, "0"), whole = (decimals ? s.slice(0, -decimals) : s).replace(/^0+(?=\d)/, "").replace(/\B(?=(\d{3})+(?!\d))/g, ","), part = decimals ? s.slice(-decimals).replace(/0+$/, "") : "";
  return part ? `${whole}.${part}` : whole;
}

export interface Review { edit?: () => void; ready?: Preview; title?: string; verb?: string; note?: string; part?: Parameters<typeof page>[0]; /** What to do after it was signed; else its own page. */ then?: (p: Payment) => void }
export async function review(action: Action, o: Review = {}): Promise<void> {
  const edit = o.edit ?? (() => app.go("home")), begun = Date.now();
  let p: Preview;
  try { p = o.ready ?? await call("prepare", action); } catch (e) { if (action.do === "cancel" || action.do === "cancel_recovery") { narrow(back(() => app.go("home")), h("h1", null, "Not possible"), lede(words(e))); return; } throw e; }
  const whom = sends(action) ? action.to : action.do === "lock_up" && "to" in action.template ? action.template.to : null;
  const [title, verb] = TITLE[action.do] ?? ["Check", "Confirm"], self = action.do === "send" && action.to === now.info?.address, about = o.note ?? meaning(action), private_ = action.do.startsWith("private_") && action.do !== "private_in";
  page(o.part ?? (action.do.startsWith("private_") ? "private" : now.route === "more" ? "home" : now.route), o.title ?? title, "", h("div", { class: "narrow after stack" },
    about ? lede(about) : null,
    whom !== null ? h("div", { class: "payee" }, h("div", null, h("p", { class: "label" }, "To"), addr(whom), h("p", { class: "hint" }, "Compare the first and last letters with what you were given. The seal belongs to this address alone; one wrong letter draws another.")), h("div", { class: "payee-seal" }, seal(whom))) : null,
    self ? h("p", { class: "warn" }, "This is your own address. The only effect is the fee.") : null,
    p.same_as_pending ? h("p", { class: "warn" }, h("strong", null, "You already have a pending payment like this. "), "If you send this one too, you pay twice.") : null,
    ...(p.call ? effects(p.call) : []),
    pairs(["Amount", p.amount !== "0" && !p.call ? amount(p.amount) : null], ["Network fee", amount(p.fee)], p.call ? null : p.receives !== "0" ? ["You receive", amount(p.receives)] : [action.do === "stake" || action.do === "lock_up" ? "Leaves your balance" : "Total", amount(p.total)]),
    now.pays ? null : h("p", { class: "warn" }, "Your node lets this website read, but not pay. The payment would be signed and wait here. Choose another node first, or ask its owner to allow this site."),
    form(o.verb ?? verb, [], async () => {
      const signing = Date.now(), paid = await call("confirm", p.draft);
      if (!paid.joint?.waits) live.signed(paid.id, private_ ? signing : begun, private_);
      now.payments = await call("payments");
      if (o.then) o.then(paid); else detail(paid.id);
      void app.refresh();
    }, null, h("button", { type: "button", class: "quiet", onclick: edit }, action.do === "send" ? "Change something" : "Back"), private_ ? "Making the proof…" : "Signing…")));
}
/** For a button outside a form. */
export const ask = (label: string, kind: "btn" | "btn line" | "quiet", action: () => Action | Promise<Action>, o: Review, out: ReturnType<typeof says>): HTMLButtonElement => press(label, kind, async () => review(await action(), o), out);
