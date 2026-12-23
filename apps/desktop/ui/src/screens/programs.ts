// Programs written in BHRAM Script, and coins that wait for a condition.
import { type AssetView, type CodeView, type LockView, type ProgramAct, type ProgramAction, type ProgramView, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, count, fullDate, lockLine, short } from "../format.ts";
import { type Ctx, type Screen, amountField, button, copy, dialog, field, head, onEnter, problem, say, terms, unconnected } from "../ui.ts";
import { ask, review } from "./payments.ts";

const NAMES: Record<LockView["template"], string> = {
  timelock: "Not before a date", hashlock: "Against a secret", multi_key: "Several approvals", allowance: "Limit for you",
};

function lockDialog(): void {
  dialog("Lock until a date", (close) => {
    const bad = problem(), to = field("To", { placeholder: "bhr1…", class: "address-in" }, "Leave empty to lock coins for yourself.");
    const sum = amountField("Amount"), date = field("Can be spent from", { type: "datetime-local" });
    const go = button("Review", "primary", async () => {
      const at = new Date(date.input.value).getTime();
      if (!Number.isFinite(at)) throw new Error("Choose a date and time.");
      const d = await call("prepare", { act: { do: "lock", to: to.input.value, amount: sum.input.value, untilMs: at } });
      close(); review("Lock until a date", d, "Lock", `Nobody can move these coins before ${fullDate(at)}, not even you.`);
    }, bad);
    const form = h("div", null, to.el, sum.el, date.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}
function watchDialog(): void {
  dialog("Find coins locked for you", (close) => {
    const bad = problem(), from = field("Their address", { placeholder: "bhr1…", class: "address-in" }, "Coins they locked or set aside for you then appear in the list.");
    const go = button("Look for them", "primary", async () => {
      await call("watch", { address: from.input.value });
      close(); say("This wallet now looks at that address too");
    }, bad);
    const form = h("div", null, from.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

/** Ready contracts that come with the app: name in the app, what it is. */
const READY: [string, string][] = [
  ["escrow", "Escrow: a purchase with a referee"], ["subscription", "Subscription: a fixed sum per period"], ["loyalty", "Loyalty: points of a shop"],
  ["vault", "Shared vault: several owners must agree"], ["savings", "Vault: savings with a day to say no"], ["pocket", "Pocket and vault: a daily limit, a day to say no, an heir"], ["safe", "Guarded vault: the same with a third key"], ["auction", "Auction: the highest bid wins"],
  ["pool", "Swap pool: exchange two assets"], ["lending", "Lending: borrow against a deposit"], ["clearing", "Clearing: settle debts in a circle"], ["flip", "Coin flip: a fair bet between two"],
];
/** "least_a" reads as "Least a". */
const plain = (name: string): string => { const s = name.replace(/_/g, " "); return s.charAt(0).toUpperCase() + s.slice(1); };
const pairs = (rows: [string, string][]): HTMLElement => h("dl", { class: "facts" }, ...rows.map(([k, v]) => h("div", null, h("dt", null, plain(k)), h("dd", { title: v }, readable(v)))));
/** Values come as BHRAM Script writes them; times and addresses read better this way. */
function readable(v: string): string {
  const at = /^(\d{12,14}) ms$/.exec(v);
  if (at) return fullDate(Number(at[1]));
  return /^[@#][\w]{40,}$/.test(v) ? short(v.slice(1)) : v.replace(/^(\d+)\.0+(?= |$)/, "$1");
}
const act = (a: ProgramAct): { do: "program"; act: ProgramAct } => ({ do: "program", act: a });

/** One entry for each value an action needs. */
function values(needs: [string, string][]): { els: HTMLElement[]; read(): string[] } {
  const all = needs.map(([name, kind]) => {
    const of = /^(?:Coin|Amount)<(.+)>$/.exec(kind)?.[1];
    if (kind === "Time") {
      const f = field(plain(name), { type: "datetime-local" });
      return { el: f.el, read: () => { const at = new Date(f.input.value).getTime(); if (!Number.isFinite(at)) throw new Error(`Choose a date for "${plain(name)}".`); return `${at} ms`; } };
    }
    if (kind === "Bool") {
      const f = field(plain(name), { type: "checkbox", class: "tick" });
      return { el: f.el, read: () => String(f.input.checked) };
    }
    const f = kind === "Key" ? field(plain(name), { placeholder: "bhr1…", class: "address-in" }) : field(plain(name), of ? { inputmode: "decimal", placeholder: "0" } : {}, of ? `An amount of ${of}` : `Written as in BHRAM Script: ${kind}`);
    return { el: f.el, read: () => { if (!f.input.value.trim()) throw new Error(`Fill in "${plain(name)}".`); return f.input.value; } };
  });
  return { els: all.map((x) => x.el), read: () => all.map((x) => x.read()) };
}
const more = (...inside: (Node | null)[]): HTMLElement => h("details", { class: "more" }, h("summary", null, "More"), ...inside);
const budgetField = (): ReturnType<typeof field> => amountField("BHRAM it may use at most", "Leave empty to let BHRAM work it out. What is not used comes straight back.");

function use(p: ProgramView, a: ProgramAction): void {
  dialog(plain(a.name), (close) => {
    const bad = problem(), v = values(a.needs), budget = budgetField();
    const slip = h("select", { id: "slip" }, ...[["0", "Not at all"], ["50", "0.5%"], ["100", "1%"], ["300", "3%"]].map(([n, t]) => h("option", { value: n }, t)));
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: act({ do: "call", program: p.id, name: a.name, values: v.read(), budget: budget.input.value, slipBps: Number(slip.value) }) });
      close(); review(plain(a.name), d, "Confirm");
    }, bad, "Trying it out");
    const form = h("div", null, h("p", null, `${p.name}, contract ${short(p.id)}. The next step shows what this would change for you; nothing happens before you confirm.`),
      ...v.els, more(budget.el, h("div", { class: "field" }, h("label", { for: "slip" }, "It may turn out worse than shown by"), slip)), bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

const promised = (list: string[]): Node[] => (list.length ? [h("h3", null, "It promises"), h("p", { class: "hint" }, "The network checks these at every use and refuses whatever breaks them."), h("ul", { class: "plain code" }, ...list.map((x) => h("li", null, h("code", null, x))))] : []);
const changing = (can: boolean): string => (can ? "Its rules can be replaced after a public waiting time." : "Its rules can never change.");

function open(p: ProgramView): void {
  const bad = problem();
  dialog(p.name, (close) => {
    const upgrade = (title: string, a: ProgramAct, note: string): HTMLButtonElement =>
      button(title, "plain", async () => { const d = await call("prepare", { act: act(a) }); close(); review(title, d, title, note); }, bad);
    const code = field("Number of the new code");
    const next = p.next;
    return [
      h("p", null, changing(p.canChange)),
      ...(p.holds.length ? [h("h3", null, "It holds"), pairs(p.holds)] : []),
      ...(p.rows.length ? [h("h3", null, "Its data"), pairs(p.rows)] : []),
      ...promised(p.promises),
      ...(next ? [h("div", { class: "notice", role: "status" }, h("p", null, `New rules are announced. They can take effect from ${fullDate(next.fromMs)}. Take your coins out before then if you do not agree.`))] : []),
      h("h3", null, "What you can do"),
      h("div", { class: "actions" }, ...p.actions.map((a) => button(plain(a.name), "plain", () => { close(); use(p, a); }))),
      bad.el,
      more(h("div", { class: "actions" }, button("Copy contract number", "quiet", () => copy(p.id, "Contract number copied")), button("Copy code number", "quiet", () => copy(p.code, "Code number copied"))),
        ...(!p.canChange ? [] : next ? [h("div", { class: "actions" },
          next.fromMs <= Date.now() ? upgrade("Use the new rules", { do: "activate", program: p.id }, "Everyone who uses this contract gets the new rules.") : null,
          upgrade("Take the announcement back", { do: "unannounce", program: p.id }, "Only whoever may change the contract can do this."))]
          : [code.el, h("div", { class: "actions" }, button("Announce new rules", "plain", async () => {
            const d = await call("prepare", { act: act({ do: "announce", program: p.id, code: code.input.value }) });
            close(); review("Announce new rules", d, "Announce", "Only whoever may change the contract can do this. The waiting time begins once it is final.");
          }, bad))])),
    ];
  });
}

/** Fill in and start a contract from published code. */
function start(c: CodeView): void {
  dialog(`Start ${c.name}`, (close) => {
    const bad = problem(), v = values(c.create.needs), budget = budgetField();
    const assets = c.openAssets.map((n) => field(`Asset ${n}`, { placeholder: "BHRAM" }, "Empty for BHRAM, or the number of an asset."));
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: act({ do: "start", code: c.id, assets: assets.map((a) => a.input.value), values: v.read(), budget: budget.input.value }) });
      close(); review(`Start ${c.name}`, d, "Start", changing(c.canChange));
    }, bad, "Trying it out");
    const form = h("div", null, ...assets.map((a) => a.el), ...v.els, more(...promised(c.promises), budget.el), bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

/** Code is published once for everyone; after that anyone can start it. */
async function begin(c: CodeView): Promise<void> {
  try { start(await call("code_look", { number: c.id })); return; } catch { /* not published yet */ }
  const bad = problem();
  dialog(`Publish ${c.name}`, (close) => [
    h("p", null, "This contract is not on the network yet. Publish it once; then you and everyone else can start it. It cannot be taken back."),
    h("dl", { class: "facts" }, ...([["Size", `${count(c.bytes)} bytes`], ["Fee for publishing", `${amount(c.publishFee)} BHRAM`], ["Actions", c.actions.map((a) => plain(a.name)).join(", ")]] as const).map(([k, t]) => h("div", null, h("dt", null, k), h("dd", null, t)))),
    ...promised(c.promises), h("p", { class: "hint" }, changing(c.canChange)), bad.el,
    h("div", { class: "actions" }, button("Review", "primary", async () => {
      const d = await call("prepare", { act: act({ do: "publish", code: c.id }) });
      close(); review(`Publish ${c.name}`, d, "Publish", "Once it is final, it appears under your published code, ready to start.");
    }, bad), button("Copy code number", "quiet", () => copy(c.id, "Code number copied")))]);
}

function newDialog(): void {
  dialog("New contract", (close) => {
    const bad = problem(), ready = h("select", { id: "ready" }, ...READY.map(([v, t]) => h("option", { value: v }, t)));
    const number = field("Or the number of published code", { placeholder: "64 letters and digits" });
    const from = (what: () => Promise<CodeView | null>) => async (): Promise<void> => { const c = await what(); if (c) { close(); await begin(c); } };
    const go = button("Continue", "primary", from(() => (number.input.value.trim() ? call("code_look", { number: number.input.value }) : call("code_open", { ready: ready.value }))), bad);
    const form = h("div", null, h("div", { class: "field" }, h("label", { for: "ready" }, "Ready contracts"), ready), number.el, bad.el,
      h("div", { class: "actions" }, go, button("Open a file of your own", "quiet", from(() => call("code_open", { ready: null })), bad)));
    onEnter(form, () => go);
    return [form];
  });
}
function findDialog(): void {
  dialog("Open a contract", (close) => {
    const bad = problem(), n = field("Contract number", { placeholder: "64 letters and digits" }, "Whoever made the contract can give it to you. It joins your list once you use it.");
    const go = button("Open", "primary", async () => { const p = await call("program_look", { number: n.input.value }); close(); open(p); }, bad, "Looking for it");
    const form = h("div", null, n.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}
function sendDialog(a: AssetView): void {
  const name = a.symbol || short(a.id);
  dialog(`Send ${name}`, (close) => {
    const bad = problem(), to = field("To", { placeholder: "bhr1…", class: "address-in" }), sum = field("Amount", { inputmode: "decimal", placeholder: "0" }, `You have ${a.amount}.`);
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: act({ do: "sendasset", asset: a.id, amount: sum.input.value, to: to.input.value }) });
      close(); review(`Send ${name}`, d, "Send", `${sum.input.value} ${name} to ${short(d.to)}. This cannot be taken back.`);
    }, bad);
    const form = h("div", null, to.el, sum.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

export function programs(ctx: Ctx): Screen {
  const bad = problem(), locks = h("div"), mine = h("div");
  bad.el.classList.add("free");
  let last = "?", lastP = "?";
  const on = ctx.view().ready.programs;
  return {
    el: h("section", { "aria-label": "Contracts" }, head("Contracts",
      "Coins that follow rules written in BHRAM Script. Every computer on the network enforces them; nobody can waive them, not even you.", "programs"),
    ...(on ? [h("div", { class: "actions first" }, button("New contract", "primary", newDialog), button("Open a contract", "plain", findDialog)), mine] : [unconnected()]),
    h("h2", null, "Coins with a condition"), locks, bad.el,
    h("div", { class: "actions" }, button("Lock until a date", "plain", lockDialog), button("Find coins locked for you", "quiet", watchDialog)),
    h("h2", null, "What a contract can do"), terms(
      ["It can", "Hold coins, pay by its rules, make its own tokens and remember its own data. Its rules are public and read the same for everyone."],
      ["It cannot", "Create or copy BHRAM, reach your balance, or change its rules unless it said so from the start, with a waiting time you can see."],
      ["Before you use one", "Read what it says about itself. The network enforces a bad rule as strictly as a good one."])),
    update(v) {
      const p = JSON.stringify([v.programs, v.codes, v.assets]);
      if (p !== lastP) {
        lastP = p;
        put(mine, h("h2", null, "Your contracts"), v.programs.length ? h("ul", { class: "locks" }, ...v.programs.map((x) => h("li", null,
          h("div", null, h("strong", null, x.name), h("p", null, x.next ? "New rules are announced" : `Contract ${short(x.id)}`)),
          h("span", { class: "sum" }, x.holds.map(([, t]) => readable(t)).join(", ")), button("Open", "plain", () => open(x))))) : h("p", { class: "quiet" }, "None yet."),
        ...(v.assets.length ? [h("h2", null, "Assets from contracts"), h("ul", { class: "locks" }, ...v.assets.map((a) => h("li", null,
          h("div", null, h("strong", null, a.symbol || "No name"), h("p", { title: a.id }, `Number ${short(a.id)}. Names can be copied, numbers cannot.`)),
          h("span", { class: "sum" }, a.amount), button("Send", "plain", () => sendDialog(a)))))] : []),
        ...(v.codes.length ? [h("h2", null, "Code you published"), h("ul", { class: "locks" }, ...v.codes.map(([id, name]) => h("li", null,
          h("div", null, h("strong", null, name), h("p", { title: id }, `Code ${short(id)}`)),
          button("Copy number", "quiet", () => copy(id, "Code number copied")), button("Start", "plain", async () => start(await call("code_look", { number: id })), bad))))] : []));
      }
      const key = JSON.stringify(v.locks);
      if (key === last) return;
      last = key;
      put(locks, v.locks.length ? h("ul", { class: "locks" }, ...v.locks.map((l) => h("li", null,
        h("div", null, h("strong", null, NAMES[l.template]), h("p", null, lockLine(l))),
        h("span", { class: "sum" }, amount(l.amount)),
        l.claimable ? ask("Claim", () => ({ do: "claim", id: l.id }), "Claim", "The coins move to your balance.", bad) : null)))
        : h("p", { class: "quiet" }, "None."));
    },
  };
}
