// The vault: savings behind two keys. No single one can take everything at
// once; each can say no to the other. The contract decides, `can` says what is
// possible now, and this only words it.
import { h, put, type Child } from "../lib/dom.ts";
import { amount, short } from "../lib/format.ts";
import { call } from "./client.ts";
import { door } from "./door.ts";
import type { VaultAct, VaultMove, VaultView } from "./engine.ts";
import { handOver, takeOver } from "./joint.ts";
import { detail, review, type Review } from "./pay.ts";
import { app, now, Said, words } from "./state.ts";
import { addr, address, back, form, lede, money, onLeave, onRefresh, page, press, says, section, terms, type Field } from "./ui.ts";

type Leaving = NonNullable<VaultView["leaving"]>;
const over = (l: Leaving): boolean => l.ready_ms <= Date.now();
const left = (l: Leaving): string => { const m = Math.max(1, Math.round((l.ready_ms - Date.now()) / 60_000)); return m < 120 ? `${m} minutes` : m < 2880 ? `${Math.round(m / 60)} hours` : `${Math.round(m / 1440)} days`; };

/** What is happening in one vault, for its page and every other screen. */
function alarmLine(s: VaultView, l: Leaving): string {
  const sum = `${amount(l.amount)} BHRAM`;
  if (over(l)) return `The wait is over: ${sum} can leave the vault at any moment. You can still say no.`;
  if (s.stage === "recovery") return s.is_owner ? `Your recovery key wants to take everything from the vault, ${sum}, in ${left(l)}. Not you? Say no now.` : `The recovery key takes everything from the vault, ${sum}, in ${left(l)}.`;
  if (s.stage === "both") return `Both keys sent ${sum} from the vault to ${short(l.to)}. They leave in ${left(l)}.`;
  return s.is_owner ? `${sum} leave the vault for ${short(l.to)} in ${left(l)}. Not you? Say no now.` : `The owner's key takes ${sum} from the vault to ${short(l.to)} in ${left(l)}. Not the owner? Say no now.`;
}
/** For every screen, of all vaults: until the coins are gone or stopped, also after the wait. */
export function leaving(): string {
  const all = now.vaults.filter((s) => s.alarm && s.leaving).sort((a, b) => a.leaving!.ready_ms - b.leaving!.ready_ms), s = all[0];
  return s?.leaving ? alarmLine(s, s.leaving) + (all.length > 1 ? ` Coins are leaving ${all.length} vaults.` : "") : "";
}

/** The exact cost of one act, then the confirmation. */
async function prepared(act: VaultAct, o: Review): Promise<void> { const p = await call("prepare_vault", act); await review(p.action, { edit: safe, part: "safe", ...o, ready: p }); }
/** A page that asks for what an act needs. */
function sheet(title: string, lead: string, fields: Field[], more: Child[], go: () => Promise<void>, verb = "Review"): void {
  page("safe", title, "", back(safe), h("div", { class: "narrow after" }, lede(lead), ...more, h("div", { class: "after" }, form(verb, fields.map((f) => f.row), go, fields[0] ?? null, null, "Preparing…"))));
}
const sum = (f: Field): Promise<string> => call("parse_amount", f.input.value);
/** An address typed into a field that is not the first: the mistake is said there. */
async function who(f: Field, empty: boolean): Promise<string | undefined> {
  const t = f.input.value.trim();
  if (empty && !t) return undefined;
  if (await call("valid_address", t)) return t;
  f.bad("Not a valid address: check it for a missing or wrong letter."); return undefined;
}

let chosen: string | null = null;
export function safe(): void {
  const out = says(), body = h("div"), wheel = door(), rules = h("div"), start = h("div", { class: "acts after" });
  onLeave(wheel.stop);
  let published: boolean | null = null;
  const pick = h("select", { "aria-label": "Vault", onchange: () => { chosen = pick.value; draw(); } });

  const move = (s: VaultView, act: "take_back" | "refuse_fetch" | "refuse" | "fetch" | "finish", label: string, note: string, kind: "btn" | "btn line" | "quiet" = "btn line"): HTMLElement => press(label, kind, () => prepared({ act, vault: s.vault }, { title: label, verb: label, note }), out);
  const actions = (s: VaultView): Child[] => {
    const can = (m: VaultMove): boolean => s.can.includes(m), l = s.leaving;
    return [
      can("take_back") ? move(s, "take_back", l?.asked_here ? "Keep them in" : "No, keep them in", "The request ends and the coins stay in the vault.", "btn") : null,
      can("refuse_fetch") ? move(s, "refuse_fetch", "No, this was not me", "The coins stay. After this the two keys count as in disagreement: you alone cannot take coins out any more, only both keys together can. If the recovery key was stolen, move the coins with both keys next.", "btn") : null,
      can("refuse") ? move(s, "refuse", "No, this was not the owner", "The coins stay. After this the owner's key alone cannot take coins out any more, only both keys together can.", "btn") : null,
      can("finish") ? move(s, "finish", l?.to_me ? "Take them now" : "Let them go", `They leave the vault for ${short(l?.to ?? "")}.`) : null,
      can("put_in") ? press("Put coins in", s.stage === "quiet" ? "btn" : "btn line", () => { const a = money("Amount"); sheet("Put coins in", "They join the coins in the vault.", [a], [], async () => prepared({ act: "put_in", vault: s.vault, amount: await sum(a) }, { title: "Put coins in", verb: "Put in", note: "From now on they leave only after a day." })); }) : null,
      can("ask") ? press("Take coins out", "btn line", () => { const a = money("Amount"), to = address("To", "Leave empty for your own balance.");
        sheet("Take coins out", "They arrive after 24 hours. You can say no at any time before.", [a, to], [], async () => { const x = await who(to, true); if (to.input.value.trim() && !x) return; await prepared({ act: "ask", vault: s.vault, amount: await sum(a), ...(x ? { to: x } : {}) }, { title: "Take coins out", verb: "Start the day", note: "Both wallets of this vault show that coins are leaving." }); }); }) : null,
      can("fetch") ? move(s, "fetch", "I lost my main wallet", `Everything goes to this wallet in ${s.stage === "dispute" ? "30" : "7"} days, unless the owner's key says no.`) : null,
      can("agree") ? press("Move with both keys", "btn line", () => { const to = address("To", "Everything in the vault goes there after 24 hours.");
        sheet("Move with both keys", "One key alone cannot do this. It is the way to a new vault, and out of a dispute.", [to], [], async () => { const x = await who(to, false); if (!x) return; await prepared({ act: "agree", vault: s.vault, to: x }, { title: "Move with both keys", verb: "Sign", note: `All ${amount(s.amount)} BHRAM go to ${short(x)}. The other wallet of this vault has to sign as well, on its own device, within 24 hours.`, then: (p) => { if (p.joint) void handOver(p.id); else detail(p.id); } }); }); }) : null,
      // Never as the answer to a fetch: it would give that key everything now.
      can("rescue") && s.stage !== "recovery" ? press("Send everything to the recovery wallet", "quiet", () => rescue(s)) : null,
    ];
  };
  const rescue = (s: VaultView): void => {
    const sure = h("input", { type: "checkbox" });
    sheet("Send everything to the recovery wallet", "Do you still have the recovery wallet, and only you?", [], [h("p", null, "If its words were stolen or lost, do not do this: the coins would be gone. Say no instead."), addr(s.recovery), h("label", { class: "check after" }, sure, h("span", null, "I can open that wallet, and nobody else can."))],
      async () => { if (!sure.checked) throw new Said("Tick the box if this is true."); await prepared({ act: "rescue", vault: s.vault }, { title: "Send everything to the recovery wallet", verb: "Send everything", note: `All ${amount(s.amount)} BHRAM go to the recovery wallet at once and the vault closes.` }); });
  };
  const fresh = (): void => {
    const a = money("Amount"), r = address("Recovery address", "A second wallet with its own 24 words, kept somewhere else. It cannot be changed later.");
    sheet("Fill a new vault", "The coins stay yours. From now on they leave only after a day, and you can say no until then.", [a, r], [
      h("p", null, "Keep the recovery words away from this device. Nobody can take everything at once with one key, but each key can block the vault."), h("p", { class: "after" }, "Put a little BHRAM into the recovery wallet too. Without it that wallet cannot pay the small fee for saying no.")],
      async () => { const x = await who(r, false); if (!x) return; await prepared({ act: "start", amount: await sum(a), recovery: x }, { title: "Fill a new vault", verb: "Put in", note: "The recovery address cannot be changed later. Be sure you can open that wallet." }); });
  };
  const drawRules = (): void => {
    put(rules, published === false ? h("div", { class: "after" }, h("p", { class: "warn" }, "The vault is a contract, and it is not on this network yet. One person publishes it once, for everyone."), h("div", { class: "acts after" }, press("Publish the vault", "btn line", () => prepared({ act: "rules" }, { title: "Publish the vault", verb: "Publish", note: "Once this is final you can put coins in." }), out))) : null);
    put(start, published && !now.vaults.some((x) => x.is_owner && x.stage !== "closed") ? press("Fill a new vault", "btn", fresh) : null, press("Sign with this key", "quiet", takeOver));
  };
  let last = "";
  const draw = (): void => {
    const key = JSON.stringify([now.vaults, now.synced, chosen, now.balance?.available, Math.floor(Date.now() / 60_000)]);
    if (key === last) return;
    last = key;
    const all = now.vaults, s = all.find((x) => x.vault === chosen) ?? all[0] ?? null, l = s?.leaving ?? null;
    pick.hidden = all.length < 2;
    put(pick, ...all.map((x) => h("option", { value: x.vault }, `${amount(x.amount)} BHRAM${x.is_owner ? "" : ", as recovery"} (${short(x.vault, 6, 4)})`)));
    if (s) pick.value = s.vault;
    wheel.set(s); drawRules();
    put(body, h("p", { class: "total" }, now.synced ? amount(s?.amount ?? "0") : "…"), h("p", null, s ? `in the vault. ${s.is_owner ? `Recovery wallet ${short(s.recovery)}` : `You hold the recovery key. The owner is ${short(s.owner)}`}${s.inherited ? `. Through the wallet ${short(s.inherited)} that you recovered` : ""}` : now.synced ? "No vault of this wallet." : "Waiting for the node."),
      s && s.stage !== "closed" && now.balance?.available === "0" ? h("p", { class: "warn after" }, "This wallet has no BHRAM to spend, so it could not pay the small fee for saying no. Send it a little.") : null,
      s && l ? h("div", { class: "after stack" }, h("p", { class: s.alarm ? "warn stopper" : "lede" }, alarmLine(s, l)), s.stage === "recovery" && s.is_owner ? null : h("div", null, h("p", { class: "label" }, "They go to"), addr(l.to)), h("p", { class: "hint" }, `${new Date(l.ready_ms).toLocaleString()}${l.asked_here ? ". Asked for on this device." : ". Not asked for on this device."}`)) : null,
      s?.stage === "dispute" ? h("p", { class: "lede after" }, "The two keys disagree. The coins are safe, but only both keys together can move them.") : null,
      s?.stage === "closed" ? h("p", { class: "hint after" }, "The network knows this vault no more: it has paid everything out.") : null,
      s ? h("div", { class: "acts after" }, ...actions(s)) : null);
  };
  page("safe", "Vault", "For savings. They leave only after 24 hours, and until then you can say no, even if a thief has this computer.",
    h("div", { class: "hall" }, h("div", null, pick, body, rules, out.el, start), wheel.el),
    h("p", { class: "warn after" }, h("strong", null, "This page warns you only while it is open. "), "A closed browser tab watches nothing. Look here once a day while coins are in a vault, or keep the desktop app running."),
    section("How it protects you", terms(["Two keys", "This wallet and a recovery wallet that you keep somewhere else. No single key can take everything at once."], ["The wait", "It helps only if you look: once a day here, once a week for the recovery key."], ["Main wallet lost", "The recovery wallet fetches everything. That takes 7 days, so that you can say no if it was not you."],
      ["One key stolen", "Say no. After that only both keys together move the coins, so the thief gets nothing. If you have both, move them to a new vault."], ["What it cannot do", "If both keys are stolen, or both are lost, nothing helps. Nor if one is lost and the other stolen."])));
  onRefresh(draw);
  void call("vault_rules").then((x) => { published = x; drawRules(); }).catch((e: unknown) => { rules.replaceChildren(h("p", { class: "hint after" }, `The node could not say whether the vault is on this network: ${words(e)}`)); });
}
