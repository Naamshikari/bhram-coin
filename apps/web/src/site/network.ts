// Live network page and explorer. Works against any node the reader
// chooses. Shows only what that node answered, and says so.
import "./site.ts";
import { LOCAL_NODE, localHelp, saveNode, savedNode, startNode } from "../lib/chosen-node.ts";
import { blockSeal } from "../lib/block-seal.ts";
import { byId, h, put, uid, type Child } from "../lib/dom.ts";
import { amount, change, count, many, short, when } from "../lib/format.ts";
import { isAddress, NodeClient, NodeError, nodeUrl, PLACES, type BlockView, type Coin, type Epoch, type HistoryItem, type Place, type Status, type Supply, type TxSummary, type TxView, type Validator, type Voting } from "../lib/rpc.ts";

const root = byId("net");
let client: NodeClient | null = null;
let run = 0; // a newer view cancels an older one

const KIND: Record<string, string> = {
  transfer: "Payment", faucet: "Faucet", bond: "Bond posted", unbond: "Bond on its way back", withdraw: "Bond returned", rotate_key: "Validator key changed",
  evidence: "Proof of cheating", duty_answer: "Node check", stake: "Staked", unstake: "Unstaked", other: "Entry",
  recover: "Recovery started", cancel_recovery: "Recovery stopped", register_chain: "Validator's keys registered", chain_catch_up: "Validator's keys registered", canary_claim: "Test key opened", emergency_vote: "Vote for the emergency lock", backup_transfer: "Moved with the backup key",
  // Modules name themselves by number (crates/bhram-*/src: SHIELD, DEPOSIT, PUBLISH and the others).
  module_32: "Into the shielded pool", module_33: "Shielded payment", module_34: "Out of the shielded pool", module_35: "Shielded pool stopped",
  module_40: "Offline deposit", module_41: "Offline device registered", module_42: "Offline note made", module_43: "Offline note settled", module_44: "Copied offline note", module_45: "Offline deposit taken back",
  module_56: "Contract published", module_57: "Contract or asset used", module_58: "Contract changed",
  module_64: "Island opened", module_65: "Island keeper joined", module_66: "Island keeper left", module_67: "Island keeper paid", module_68: "Locked for an island", module_69: "Island payment settled", module_70: "Copied island note", module_71: "Island keeper cheated",
};
const nameOf = (k: string): string => KIND[k] ?? (/^module_(3[89]|4[7-9]|5[0-5])$/.test(k) ? "Zone" : "Entry");
const WHERE: Record<Place, string> = { in_notes: "In wallets", in_stakes: "Staked", in_bonds: "Validators' bonds", in_private_pool: "In the shielded pool", in_offline: "Set aside for offline payments", in_programs: "Held by contracts", in_islands: "In island notes and keepers' bonds", in_zones: "In zones", insurance: "Insurance", fees: "Fees of this epoch" };
const voters = (v: Voting | null): Validator[] => v?.list.filter((x) => x.weight !== null && x.weight !== "0") ?? [];
/** Part of the whole, in percent. Display only. */
const part = (a: string | null, all: string | null): string => (a && all && all !== "0" ? `${(Number(BigInt(a) * 1000n / BigInt(all)) / 10).toFixed(1)}%` : "");
const why = (e: unknown): string => (e instanceof NodeError ? e.message : "Something went wrong on this page.");
const no = (v: string | null): string => v ?? "not reported";

function txRow(t: TxSummary & { timeMs?: number | null }): HTMLElement {
  return h("li", null, h("a", { class: "row", href: `#/tx/${t.hash}` },
    h("b", null, nameOf(t.kind)), h("span", { class: "n" }, t.amount === null || t.amount === "0" ? "" : amount(t.amount)),
    h("span", null, short(t.hash, 10, 6)), h("span", { class: "r" }, t.timeMs === undefined ? "" : when(t.timeMs))));
}
const txList = (items: (TxSummary & { timeMs?: number | null })[], none: string): HTMLElement =>
  items.length ? h("ul", { class: "rows" }, ...items.map(txRow)) : h("p", { class: "empty" }, none);
const pairs = (...p: [string, Child][]): HTMLElement => h("dl", { class: "pairs" }, ...p.map(([k, v]) => h("div", null, h("dt", null, k), h("dd", null, v))));

function searchForm(): HTMLElement {
  const id = uid(), msg = h("p", { class: "hint note-bad", role: "status" });
  const box = h("input", { id, type: "search", autocomplete: "off", spellcheck: "false", placeholder: "Block, payment or address" });
  return h("form", { role: "search", onsubmit: (e: Event) => {
    e.preventDefault();
    const q = box.value.trim().toLowerCase();
    if (/^[\d,]{1,12}$/.test(q)) location.hash = `#/block/${Number(q.replaceAll(",", ""))}`;
    else if (/^[0-9a-f]{64}$/.test(q)) location.hash = `#/tx/${q}`;
    else if (isAddress(q)) location.hash = `#/address/${q}`;
    else { msg.textContent = q ? "Enter a block number, a payment number of 64 characters, or an address that starts with bhr1." : "Enter something to look for."; box.setAttribute("aria-invalid", "true"); return; }
    msg.textContent = ""; box.removeAttribute("aria-invalid");
  } }, h("label", { class: "sr", for: id }, "Look up a block, payment or address"), h("div", { class: "find" }, box, h("button", { class: "btn line" }, "Look up")), msg);
}

function chooseNode(problem = ""): void {
  run++;
  const id = uid(), msg = h("p", { class: "hint note-bad", role: "alert" }, problem);
  const box = h("input", { id, inputmode: "url", autocomplete: "off", autocapitalize: "none", spellcheck: "false", placeholder: "https://node.example", value: savedNode() ?? "" });
  const go = async (text: string): Promise<void> => {
    msg.textContent = "";
    try {
      const url = nodeUrl(text), c = new NodeClient(url);
      put(msg, "Asking the node…");
      await c.status();
      saveNode(url); client = c; show();
    } catch (e) { msg.textContent = `${why(e)}${text === LOCAL_NODE ? ` ${localHelp()}` : ""}`; box.setAttribute("aria-invalid", "true"); box.focus(); }
  };
  put(root, h("div", { class: "net-head" }, h("h1", null, "Network")),
    h("section", { class: "choose" }, h("h2", null, "Choose a node to look through"),
      h("p", { class: "lede" }, __PUBLIC_NODES__.length ? "Every node holds the whole history. Pick any one you trust, best of all your own." : "Every node holds the whole history, so any one will do. No public node is listed yet: run your own, or enter the address of one you trust."),
      h("form", { onsubmit: (e: Event) => { e.preventDefault(); void go(box.value); } },
        h("div", { class: "field" }, h("label", { for: id }, "Node address"), box, msg),
        h("div", { class: "acts" }, h("button", { class: "btn" }, "Use this node"), h("button", { type: "button", class: "quiet", onclick: () => void go(LOCAL_NODE) }, "Use the node on this computer")))));
}

function frame(c: NodeClient, s: Status | null, problem: string, ...body: Child[]): void {
  put(root, h("div", { class: "net-head" }, h("h1", null, h("a", { href: "#/" , class: "plain" }, "Network")), searchForm()),
    h("p", { class: "nodebar" }, h("span", null, "Seen through ", h("b", null, c.url.replace("https://", ""))),
      s ? h("span", null, [s.network, s.peers === null ? "" : many(s.peers, "peer", "peers"), s.health !== null && s.health !== "ok" ? s.message ?? s.health : ""].filter(Boolean).join(", ")) : null,
      h("button", { type: "button", class: "quiet", onclick: () => chooseNode() }, "Change node")),
    s && s.network !== __NETWORK_ID__ ? h("p", { class: "warn" }, `This node belongs to another network (${s.network}), not to ${__NETWORK_ID__}.`) : null,
    s && __GENESIS__ !== null && s.genesis !== null && s.genesis !== __GENESIS__ ? h("p", { class: "warn" }, "This node follows a network with the same name but another beginning.") : null,
    s?.lock ? h("p", { class: "warn", role: "alert" }, s.lock.at === null ? `${many(s.lock.votes, "validator asks", "validators ask")} for the emergency lock${s.lock.opened ? `, and ${many(s.lock.opened, "test key was", "test keys were")} opened` : ""}. More than two thirds of the vote decide.` : `The emergency lock ${s.lock.at > Date.now() ? "begins" : "began"} on ${new Date(s.lock.at).toLocaleString()}. From then on only backup keys count.`) : null,
    s?.poolStopped ? h("p", { class: "warn", role: "alert" }, "The shielded pool is stopped: its two independent checkers disagreed. The coins in it stay where they are.") : null,
    problem ? h("div", { class: "empty", role: "alert" }, h("p", null, problem), h("button", { type: "button", class: "quiet", onclick: () => show() }, "Try again")) : null,
    ...body);
}

async function overview(c: NodeClient, mine: number): Promise<void> {
  const [st, su, va, ep] = await Promise.allSettled([c.status(), c.supply(), c.validators(), c.epoch()]);
  if (mine !== run) return;
  if (st.status === "rejected") { frame(c, null, why(st.reason)); return; }
  const s = st.value, supply: Supply | null = su.status === "fulfilled" ? su.value : null, vote = va.status === "fulfilled" ? va.value : null, epoch: Epoch | null = ep.status === "fulfilled" ? ep.value : null;
  const heights = s.height === null ? [] : Array.from({ length: Math.min(8, s.height + 1) }, (_, i) => s.height! - i);
  const blocks = (await Promise.allSettled(heights.map((n) => c.block(n)))).flatMap((b) => (b.status === "fulfilled" ? [b.value] : []));
  if (mine !== run) return;
  const latest = blocks.flatMap((b) => b.txs.map((t) => ({ ...t, timeMs: b.timeMs }))).slice(0, 10), set = voters(vote);
  const num = (k: string, v: string, small: string): HTMLElement => h("div", null, h("dt", null, k), h("dd", null, v, small ? h("small", null, small) : null));
  const places = supply ? PLACES.filter((p) => supply.places[p] !== null && supply.places[p] !== "0") : [], exists = supply?.issued && supply.burned ? String(BigInt(supply.issued) - BigInt(supply.burned)) : null;
  frame(c, s, "",
    h("dl", { class: "numbers" },
      num("Latest block", s.height === null ? "not reported" : count(s.height), [s.blockTimeMs === null ? "" : when(s.blockTimeMs), s.waiting ? `${many(s.waiting, "payment", "payments")} waiting` : ""].filter(Boolean).join(", ")),
      num("Validators voting", vote === null ? "not reported" : count(set.length), "more than two thirds of the vote must agree"),
      num("Coins created", supply?.issued ? amount(supply.issued) : "not reported", supply?.cap ? `of ${amount(supply.cap)} at most` : ""),
      num("Destroyed in fees", supply?.burned ? amount(supply.burned) : "not reported", "")),
    h("section", { class: "strip" }, h("h2", null, "Latest blocks"),
      blocks.length ? h("ol", { class: "seals" }, ...blocks.map((b) => h("li", null, h("a", { href: `#/block/${b.height}` }, blockSeal(b, set), h("strong", null, count(b.height)), h("span", null, b.signers === null ? "" : `${count(b.signers.length)}${set.length ? ` of ${count(set.length)}` : ""} signed`), h("span", null, many(b.txs.length, "entry", "entries")), h("span", null, when(b.timeMs)))))) : h("p", { class: "empty" }, "This node did not return any blocks."),
      h("p", { class: "hint" }, "Each mark on a seal is one validator, lit where its signature is in the block. The wallet checks these signatures itself; this page shows what the node says.")),
    h("div", { class: "split" },
      h("section", null, h("h2", null, "Latest payments"), txList(latest, "No payments in the last few blocks."),
        h("h2", { class: "gap" }, "Where the coins are"),
        places.length ? h("ul", { class: "rows" }, ...places.map((p) => h("li", null, h("div", { class: "row" }, h("b", null, WHERE[p]), h("span", { class: "n" }, amount(supply!.places[p])), h("span", null, part(supply!.places[p], exists)))))) : h("p", { class: "empty" }, "This node did not say."),
        supply?.balanced === true ? h("p", { class: "hint after" }, "The node added all parts up: they are exactly the coins created less those destroyed.") : supply?.balanced === false ? h("p", { class: "note-bad after", role: "alert" }, "The node says these parts do not add up. Do not trust this network until that is explained.") : null),
      h("section", null, h("h2", null, "Validators"),
        vote === null ? h("p", { class: "empty" }, "This node did not return the validators.") : vote.list.length === 0 ? h("p", { class: "empty" }, "No validators reported.")
          : h("ul", { class: "rows" }, ...vote.list.map((v) => h("li", null, h("a", { class: "row", href: v.owner ? `#/address/${v.owner}` : null },
            h("b", null, short(v.id)), h("span", { class: "n" }, v.bond === null ? "" : `${amount(v.bond)} bond`), h("span", null, v.banned ? "removed for cheating" : v.weight === "0" ? "not voting now" : v.weight === null ? "" : `${part(v.weight, vote.total)} of the vote`))))),
        epoch?.epoch != null ? h("div", null, h("h2", { class: "gap" }, "This epoch"), pairs(["Number", count(epoch.epoch)], ["Ends", epoch.endsMs === null ? "not reported" : new Date(epoch.endsMs).toLocaleString()], ["Stakes taking part", epoch.stakes === null ? "not reported" : count(epoch.stakes)])) : null)));
}

async function blockPage(c: NodeClient, mine: number, height: number): Promise<void> {
  const [s, b, vote] = await Promise.all([c.status().catch(() => null), c.block(height).catch((e: unknown) => e), c.validators().catch(() => null)]);
  if (mine !== run) return;
  if (b instanceof Error || !b) { frame(c, s, s?.firstBlock && height < s.firstBlock ? `This node keeps blocks from ${count(s.firstBlock)} on. Ask one that keeps them all.` : why(b)); return; }
  const v = b as BlockView, names = new Map(vote?.list.map((x) => [x.id, x.owner]) ?? []);
  frame(c, s, "", h("section", { class: "one" }, h("h2", null, `Block ${count(v.height)}`),
    pairs(["Time", v.timeMs === null ? "not reported" : `${new Date(v.timeMs).toLocaleString()} (${when(v.timeMs)})`], ["Signed by", v.signers === null ? "not reported" : many(v.signers.length, "validator", "validators")], ["Round", v.round === null ? "not reported" : v.round === 0 ? "the first try" : `try number ${v.round + 1}`], ["Made by", v.proposer === null ? "not reported" : h("code", null, v.proposer)],
      ["Block ID", h("code", null, v.hash)], ["Block before", v.height > 0 ? h("a", { href: `#/block/${v.height - 1}` }, h("code", null, no(v.parent))) : "none, this is the first"]),
    h("h3", null, many(v.txs.length, "entry", "entries")), txList(v.txs, "This block is empty. The network makes one now and then to show it is alive."),
    v.signers?.length ? h("details", { class: "after" }, h("summary", null, "Who signed it"), h("ul", { class: "rows after" }, ...v.signers.map((id) => { const owner = names.get(id); return h("li", null, h("a", { class: "row", href: owner ? `#/address/${owner}` : null }, h("b", null, short(id)), h("span"), h("span", null, owner ? short(owner) : "no longer a validator"))); }))) : null,
    s?.height !== null && s && v.height < s.height ? h("p", { class: "after" }, h("a", { href: `#/block/${v.height + 1}` }, "Next block")) : null));
}

async function txPage(c: NodeClient, mine: number, hash: string): Promise<void> {
  const [s, t] = await Promise.all([c.status().catch(() => null), c.tx(hash).catch((e: unknown) => e)]);
  if (mine !== run) return;
  if (t instanceof Error || !t) { frame(c, s, t instanceof NodeError && t.answered ? "This node does not know that payment. It may be very new, or the number may be wrong." : why(t)); return; }
  const x = t as TxView;
  const word = { final: "Final", pending: "Pending, not in a block yet", refused: `Refused${x.reason ? `: ${x.reason}` : ""}`, unknown: "not reported" }[x.state];
  const coins = (list: Coin[], none: string): HTMLElement => list.length ? h("ul", { class: "rows" }, ...list.map((o) => h("li", null, h("div", { class: "row" },
    o.owner ? h("a", { href: `#/address/${o.owner}` }, short(o.owner)) : h("span", null, "owner not reported"), h("span", { class: "n" }, o.value === null ? "" : amount(o.value)), o.locked ? h("span", null, "with a condition") : null)))) : h("p", { class: "empty" }, none);
  frame(c, s, "", h("section", { class: "one" }, h("h2", null, nameOf(x.kind)),
    pairs(["State", word], ["Fee", x.fee === null ? "not reported" : amount(x.fee)], ["Block", x.height === null ? "none yet" : h("a", { href: `#/block/${x.height}` }, count(x.height))], ["Time", x.timeMs === null ? "not reported" : `${new Date(x.timeMs).toLocaleString()} (${when(x.timeMs)})`], ["Payment number", h("code", null, x.hash)]),
    h("h3", null, "Notes used up"), coins(x.inputs, "None."), h("h3", null, "Notes created"), coins(x.outputs, "None."), h("p", { class: "hint after" }, "Change goes back to the payer, so not every note here went to someone else.")));
}

async function addressPage(c: NodeClient, mine: number, address: string): Promise<void> {
  const [s, p] = await Promise.all([c.status().catch(() => null), c.history(address, null).catch((e: unknown) => e)]);
  if (mine !== run) return;
  if (p instanceof Error || !p) { frame(c, s, why(p)); return; }
  let page = p as { items: HistoryItem[]; next: string | null };
  const items = [...page.items], holder = h("div"), note = h("p", { class: "hint note-bad", role: "status" });
  const more = h("button", { type: "button", class: "btn line", onclick: async () => {
    more.disabled = true;
    try { page = await c.history(address, page.next); items.push(...page.items); draw(); } catch (e) { note.textContent = why(e); }
    more.disabled = false;
  } }, "Show older");
  const row = (i: HistoryItem): HTMLElement => {
    const kids = [h("b", null, i.kind === "tx" ? (BigInt(i.received) >= BigInt(i.spent) ? "Came in" : "Went out") : i.kind === "vote_reward" ? "Reward for votes" : i.kind === "module_payout" ? "Paid out by the network" : "Reward for staking"), h("span", { class: "n" }, change(i.received, i.spent)), h("span", null, i.height === null ? "" : `Block ${count(i.height)}`), h("span", { class: "r" }, when(i.timeMs))];
    return h("li", null, i.kind === "tx" ? h("a", { class: "row", href: `#/tx/${i.id}` }, ...kids) : h("div", { class: "row" }, ...kids));
  };
  const draw = (): void => { put(holder, items.length ? h("ul", { class: "rows" }, ...items.map(row)) : h("p", { class: "empty" }, "Nothing has been paid to or from this address, as far as this node knows.")); more.hidden = page.next === null; };
  draw();
  frame(c, s, "", h("section", { class: "one" }, h("h2", null, "Address"), pairs(["Address", h("code", null, address)]), h("h3", null, "History"), holder, h("p", { class: "after" }, more), note));
}

function show(): void {
  if (!client) { chooseNode(); return; }
  const c = client, mine = ++run, [, what, id = ""] = location.hash.split("/");
  frame(c, null, "", h("p", { class: "wait", role: "status" }, "Asking the node…"));
  if (what === "block" && /^\d{1,12}$/.test(id)) void blockPage(c, mine, Number(id));
  else if (what === "tx" && /^[0-9a-f]{64}$/.test(id)) void txPage(c, mine, id);
  else if (what === "address" && isAddress(id)) void addressPage(c, mine, id);
  else void overview(c, mine);
}

addEventListener("hashchange", () => { show(); scrollTo(0, 0); });
// Refresh the overview quietly while it is being looked at.
setInterval(() => { if (client && !document.hidden && location.hash.length < 3 && !root.contains(document.activeElement)) void overview(client, ++run); }, 10_000);

try { const u = startNode(); if (u) client = new NodeClient(u); } catch { saveNode(null); }
show();
