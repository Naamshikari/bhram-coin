// Contracts on the network: look at one, use it, start one, publish your own.
// What a call would do is worked out by the core and shown in full before
// anything is signed (pay.ts). Also coins that wait for a condition.
import { h, put, uid, type Child } from "../lib/dom.ts";
import { amount, count, short } from "../lib/format.ts";
import { call } from "./client.ts";
import { NATIVE, writeValue } from "./values.ts";
import type { ActionView, AssetBalance, ContractView, Id, LockedNote, Named, PackageView } from "./engine.ts";
import { ask, assetName, review, units } from "./pay.ts";
import { playground } from "./programs.ts";
import { app, now, words } from "./state.ts";
import { address, back, copy, field, form, lede, money, onRefresh, page, pairs, press, row, rows, says, section, terms, typed, type Field } from "./ui.ts";

/** "least_a" reads as "Least a". */
const plain = (name: string): string => { const s = name.replace(/_/g, " "); return s.charAt(0).toUpperCase() + s.slice(1); };
/** Values come as BHRAM Script writes them; times and addresses read better this way. */
function readable(v: string | undefined): string {
  if (v === undefined) return "";
  const at = /^(\d{12,14}) ms$/.exec(v);
  if (at) return new Date(Number(at[1])).toLocaleString();
  return /^[@#][\w]{40,}$/.test(v) ? short(v.slice(1)) : v.replace(/^(\d+)\.0+(?= |$)/, "$1");
}
const named = (all: Named[]): HTMLElement => pairs(...all.map((x): [string, Child] => [plain(x.name), readable(x.value) || x.type]));
const changing = (can: boolean): string => (can ? "Its rules can be replaced after a public waiting time." : "Its rules can never change.");
const promises = (list: string[]): Child => list.length ? h("div", null, h("h2", { class: "form-title" }, "It promises"), h("p", { class: "hint" }, "The network checks these at every use and refuses whatever breaks them."), h("ul", { class: "claims" }, ...list.map((x) => h("li", null, h("code", null, x))))) : null;
const id64 = (f: Field): Id | null => { const t = f.input.value.trim().toLowerCase(); if (/^[0-9a-f]{64}$/.test(t)) return t; f.bad("A number has 64 letters and digits, 0 to 9 and a to f."); return null; };
const up = (): HTMLElement => back(programs);

/** The assets a person chose for the names in the code. */
type Given = Map<string, Id>;
const placesOf = (given: Given) => (name: string): number | null | undefined => { const id = given.get(name); return id === undefined ? undefined : id === NATIVE ? 6 : now.assets.find((a) => a.asset === id)?.decimals ?? null; };

/** One entry for each value an action needs. */
function values(needs: Named[], given: () => Given): { rows: HTMLElement[]; read(): string[] | null } {
  const all = needs.map(({ name, type }) => {
    const of = /^(?:Coin|Amount)<(.+)>$/.exec(type)?.[1], label = plain(name);
    if (type === "Bool") { const id = uid(), box = h("input", { type: "checkbox", id }); return { row: h("label", { class: "check", for: id }, box, h("span", null, label)), read: (): string | null => String(box.checked) }; }
    const f = type === "Time" ? field(label, { type: "datetime-local" }) : type === "Key" ? address(label) : of ? money(label, `An amount of ${of}`) : typed(label, `Written as in BHRAM Script: ${type}`);
    return { row: f.row, read: (): string | null => {
      const t = f.input.value.trim();
      if (!t) { f.bad("This is needed."); return null; }
      if (type === "Time") { const at = new Date(t).getTime(); if (!Number.isFinite(at)) { f.bad("Choose a date and time."); return null; } return `${at} ms`; }
      return writeValue(type, t, placesOf(given()));
    } };
  });
  return { rows: all.map((x) => x.row), read() { const out: string[] = []; for (const x of all) { const v = x.read(); if (v === null) return null; out.push(v); } return out; } };
}
const mayUse = (): Field => money("BHRAM it may use at most", "Leave empty to let the wallet work it out. What is not used comes straight back.");
const budget = async (f: Field): Promise<{ budget?: string }> => (f.input.value.trim() ? { budget: await call("parse_amount", f.input.value) } : {});

function use(c: ContractView, a: ActionView): void {
  const v = values(a.params, () => new Map(c.assets.map(([n, x]) => [n, x ?? NATIVE]))), b = mayUse(), id = uid();
  const slip = h("select", { id }, ...[["0", "Not at all"], ["50", "0.5%"], ["100", "1%"], ["300", "3%"]].map(([n, t]) => h("option", { value: n }, t)));
  page("programs", plain(a.name), "", back(() => void open(c.contract)), h("div", { class: "narrow after" }, lede(`${c.name}, contract ${short(c.contract)}. The next step shows what this would change for you; nothing happens before you confirm.`),
    form("Review", [...v.rows, h("details", null, h("summary", null, "More"), b.row, h("div", { class: "field" }, h("label", { for: id }, "It may turn out worse than shown by"), slip))], async () => {
      const given = v.read(); if (!given) return;
      await review({ do: "program_call", contract: c.contract, call: a.name, values: given, slip_bps: Number(slip.value), ...await budget(b) }, { part: "programs", title: plain(a.name), edit: () => use(c, a) });
    }, null, null, "Trying it out…")));
}

async function open(id: Id): Promise<void> {
  const c = await call("contract", id), out = says(), next = c.pending, code = typed("Number of the new code");
  const upgrade = (label: string, change: { change: "withdraw" } | { change: "activate" }, note: string): HTMLElement => ask(label, "btn line", () => ({ do: "program_upgrade", contract: c.contract, change }), { part: "programs", title: label, verb: label, note, edit: () => void open(id) }, out);
  page("programs", c.name, changing(c.can_change), up(),
    next ? h("p", { class: "warn after" }, h("strong", null, "New rules are announced. "), `They can take effect from ${new Date(next.from_ms).toLocaleString()}. Take your coins out before then if you do not agree.`) : null,
    c.holds.length ? section("It holds", named(c.holds)) : null, c.terms.length + c.state.length ? section("Its data", named([...c.terms, ...c.state])) : null, promises(c.promises),
    section("What you can do", h("div", { class: "acts" }, ...c.actions.map((a) => press(plain(a.name), "btn line", () => use(c, a))))), out.el,
    h("details", { class: "after" }, h("summary", null, "Numbers and rules"), pairs(["Contract", h("code", null, c.contract)], ["Code", h("code", null, c.package)], ["Changes so far", count(c.changes_so_far)]),
      h("div", { class: "acts after" }, press("Copy contract number", "quiet", () => copy("Contract number", c.contract, out)), press("Copy code number", "quiet", () => copy("Code number", c.package, out))),
      !c.can_change ? null : next ? h("div", { class: "acts after" }, next.from_ms <= Date.now() ? upgrade("Use the new rules", { change: "activate" }, "Everyone who uses this contract gets the new rules.") : null, upgrade("Take the announcement back", { change: "withdraw" }, "Only whoever may change the contract can do this."))
        : h("div", { class: "narrow after" }, form("Announce new rules", [code.row], async () => { const n = id64(code); if (n) await review({ do: "program_upgrade", contract: c.contract, change: { change: "announce", package: n } }, { part: "programs", title: "Announce new rules", verb: "Announce", note: "Only whoever may change the contract can do this. The waiting time begins once it is final.", edit: () => void open(id) }); }, code, null, "Preparing…"))));
}

/** Fill in and start a contract from code that is on the network. */
async function start(code: Id): Promise<void> {
  const p: PackageView = await call("package", code), names = p.open_assets ?? [], b = mayUse();
  const assets = names.map((n) => typed(`Asset ${n}`, "Empty for BHRAM, or the number of an asset.", { placeholder: "BHRAM" }));
  const v = values(p.create.params, () => new Map(names.map((n, i) => { const t = assets[i]!.input.value.trim().toLowerCase(); return [n, /^[0-9a-f]{64}$/.test(t) ? t : NATIVE]; })));
  page("programs", `Start ${p.name}`, changing(p.can_change), up(), h("div", { class: "narrow after" }, form("Review", [...assets.map((a) => a.row), ...v.rows, h("details", null, h("summary", null, "More"), b.row)], async () => {
    const ids: Id[] = [];
    for (const a of assets) if (/^(bhram)?$/i.test(a.input.value.trim())) ids.push(NATIVE); else { const x = id64(a); if (!x) return; ids.push(x); }
    const given = v.read(); if (!given) return;
    await review({ do: "program_start", package: p.package, ...(ids.length ? { assets: ids } : {}), values: given, ...await budget(b) }, { part: "programs", title: `Start ${p.name}`, verb: "Start", edit: () => void start(code) });
  }, null, null, "Trying it out…"), promises(p.promises)));
}
/** Code is published once for everyone; after that anyone can start it. */
async function publish(hex: string): Promise<void> {
  const bytes = new Uint8Array((hex.match(/../g) ?? []).map((x) => parseInt(x, 16))), p = await call("read_package", bytes);
  if (await call("package", p.package).then(() => true, () => false)) { await start(p.package); return; }
  await review({ do: "program_publish", package: hex }, { part: "programs", title: `Publish ${p.name}`, note: `This contract is not on the network yet. ${count(p.bytes)} bytes. Once it is final it is public and can never be removed; then you and everyone else can start it. Keep its code number: ${p.package}` });
}
function write(): void {
  const box = h("div", { class: "after" });
  page("programs", "Write a contract", "Start from one of these or write your own, check it, and run its tests. Until you publish, everything stays in this page.", up(), box);
  playground(box, publish);
}

function sendAsset(a: AssetBalance): void {
  const to = address("To"), sum = money("Amount", `You have ${units(a.units, a.decimals)}.`);
  page("programs", `Send ${a.symbol || "an asset"}`, `Number ${short(a.asset)}. Names can be copied, numbers cannot.`, up(), h("div", { class: "narrow after" }, form("Review", [to.row, sum.row], async () => {
    if (!await call("valid_address", to.input.value.trim())) { to.bad("Not a valid address: check it for a missing or wrong letter."); return; }
    const n = await call("parse_units", sum.input.value, a.decimals), who = to.input.value.trim();
    await review({ do: "asset_send", asset: a.asset, units: n, to: who }, { part: "programs", title: "Send an asset", note: `${units(n, a.decimals)} ${assetName(a.asset, a.symbol)}. This cannot be taken back.`, edit: () => sendAsset(a) });
  }, sum, null, "Preparing…")));
}

const LOCK: Record<string, string> = { timelock: "Not before a date", hashlock: "Against a secret", multi_key: "Several approvals", allowance: "Limit" };
function lockRow(l: LockedNote, out: ReturnType<typeof says>): HTMLElement {
  const k = l.lock, me = now.info?.address, past = (ms: number): boolean => ms <= Date.now(), at = (ms: number): string => new Date(ms).toLocaleString();
  const line = k.template === "timelock" ? `For ${k.to === me ? "you" : short(k.to)}, from ${at(k.unlock_at_ms)}` : k.template === "hashlock" ? `For ${k.to === me ? "you, against its secret" : short(k.to)}, back after ${at(k.refund_at_ms)}` : k.template === "multi_key" ? `${k.needed} of ${k.members.length} must sign` : "";
  const take = (how: Parameters<typeof review>[0] & { do: "release" }): HTMLElement => ask("Take it", "quiet", () => how, { part: "programs", edit: programs }, out);
  return row(LOCK[k.template] ?? "Lock", amount(l.value), `${line}${l.proven ? "" : ". Only your node vouches for this one"}`,
    k.template === "timelock" && k.to === me && past(k.unlock_at_ms) ? take({ do: "release", note: l.id, how: { by: "key" } }) : k.template === "hashlock" && k.refund_to === me && past(k.refund_at_ms) ? take({ do: "release", note: l.id, how: { by: "refund" } })
      : k.template === "hashlock" && k.to === me ? press("Give the secret", "quiet", () => secret(l), out) : null);
}
function secret(l: LockedNote): void {
  const s = typed("Its secret", "Letters and digits, 0 to 9 and a to f, as the sender gave it to you.");
  page("programs", "Take coins with a secret", "", up(), h("div", { class: "narrow after" }, form("Review", [s.row], () => review({ do: "release", note: l.id, how: { by: "claim", preimage: s.input.value.trim() } }, { part: "programs", edit: () => secret(l) }), s, null, "Preparing…")));
}
function lockUntil(): void {
  const to = address("To", "Leave empty to lock coins for yourself."), sum = money("Amount"), date = field("Can be spent from", { type: "datetime-local" });
  page("programs", "Lock until a date", "", up(), h("div", { class: "narrow after" }, form("Review", [to.row, sum.row, date.row], async () => {
    const t = to.input.value.trim(), at = new Date(date.input.value).getTime();
    if (t && !await call("valid_address", t)) { to.bad("Not a valid address: check it for a missing or wrong letter."); return; }
    const micro = await call("parse_amount", sum.input.value);
    if (!Number.isFinite(at)) { date.bad("Choose a date and time."); return; }
    await review({ do: "lock_up", amount: micro, template: { template: "timelock", to: t || now.info!.address, unlock_at_ms: at } }, { part: "programs", title: "Lock until a date", verb: "Lock", edit: lockUntil });
  }, sum, null, "Preparing…")));
}
function watch(): void {
  const from = address("Their address", "Coins they locked or set aside for you then appear in the list.");
  page("programs", "Find coins locked for you", "", up(), h("div", { class: "narrow after" }, form("Look for them", [from.row], async () => { await call("watch", from.input.value.trim()); await app.refresh(); app.go("programs"); }, from, null, "Looking…")));
}
function find(): void {
  const c = typed("Contract number", "Whoever made the contract can give it to you. It joins your list once you use it.", { placeholder: "64 letters and digits" }), p = typed("Or the number of published code", "To start a contract of your own from it.", { placeholder: "64 letters and digits" });
  page("programs", "Open a contract", "", up(), h("div", { class: "narrow after" },
    form("Open", [c.row], async () => { const n = id64(c); if (n) await open(n); }, c, null, "Looking for it…"), h("div", { class: "after" }, form("Start from this code", [p.row], async () => { const n = id64(p); if (n) await start(n); }, p, null, "Looking for it…"))));
}

export function programs(): void {
  const mine = h("div"), assets = h("div"), locks = h("div"), out = says(), names = new Map<Id, ContractView | string>();
  const drawMine = (): void => put(mine, rows(now.contracts.map((id) => { const c = names.get(id);
    return h("button", { type: "button", class: "row", onclick: () => void open(id).catch(out.bad) }, h("b", null, c && typeof c !== "string" ? c.name : `Contract ${short(id)}`), h("span", { class: "n" }, c && typeof c !== "string" ? c.holds.map((x) => readable(x.value)).join(", ") : ""), h("span", null, typeof c === "string" ? c : c?.pending ? "New rules are announced" : short(id)), h("span")); }), "None yet."));
  let last = "";
  page("programs", "Contracts", "Coins that follow rules written in BHRAM Script. Every computer on the network enforces them; nobody can waive them, not even you.",
    h("div", { class: "acts after" }, press("Write a contract", "btn", write), press("Open a contract", "btn line", find)), section("Your contracts", mine), assets,
    section("Coins with a condition", locks, out.el, h("div", { class: "acts after" }, press("Lock until a date", "btn line", lockUntil), press("Find coins locked for you", "quiet", watch))),
    section("What a contract can do", terms(["It can", "Hold coins, pay by its rules, make its own tokens and remember its own data. Its rules are public and read the same for everyone."], ["It cannot", "Create or copy BHRAM, reach your balance, or change its rules unless it said so from the start, with a waiting time you can see."], ["Before you use one", "Read what it says about itself. The network enforces a bad rule as strictly as a good one."])));
  onRefresh(() => {
    const key = JSON.stringify([now.contracts, now.assets, now.locks]);
    if (key === last) return;
    last = key; drawMine();
    // Ten at a time are asked about; the rest keep their number as a name.
    for (const id of now.contracts.slice(0, 10)) if (!names.has(id)) void call("contract", id).then((c) => { names.set(id, c); }, (e: unknown) => { names.set(id, words(e)); }).then(drawMine);
    put(assets, now.assets.length ? section("Assets from contracts", h("p", { class: "hint" }, "Anybody can give an asset any name. The number is what counts."), rows(now.assets.map((a) => row(a.symbol || "No name", units(a.units, a.decimals), short(a.asset), press("Send", "quiet", () => sendAsset(a)))), "")) : null);
    put(locks, rows(now.locks.filter((l) => l.lock.template !== "allowance").map((l) => lockRow(l, out)), "None. Limits have a page of their own."));
  });
}
