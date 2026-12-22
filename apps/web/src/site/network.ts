// Live network page and explorer. Works against any node the reader
// chooses. Shows only what that node answered, and says so.
import "./site.ts";
import { LOCAL_NODE, saveNode, savedNode, startNode } from "../lib/chosen-node.ts";
import { byId, h, put, uid, type Child } from "../lib/dom.ts";
import { amount, count, many, short, when } from "../lib/format.ts";
import { isAddress, NodeClient, NodeError, nodeUrl, type BlockView, type Status, type Supply, type TxSummary } from "../lib/rpc.ts";

const root = byId("net");
let client: NodeClient | null = null;
let run = 0; // a newer view cancels an older one

const KIND: Record<string, string> = {
  transfer: "Payment", faucet: "Test coins", bond: "Bond posted", unbond: "Bond on its way back", withdraw: "Bond returned", rotate_key: "Validator key changed",
  evidence: "Proof of cheating", duty_answer: "Node check", stake: "Staked", unstake: "Unstaked", other: "Entry",
};
const why = (e: unknown): string => (e instanceof NodeError ? e.message : "Something went wrong on this page.");
const no = (v: string | null): string => v ?? "not reported";

function txRow(t: TxSummary): HTMLElement {
  return h("li", null, h("a", { class: "row", href: `#/tx/${t.hash}` },
    h("b", null, KIND[t.kind] ?? "Entry"), h("span", { class: "n" }, t.amount === null ? "" : amount(t.amount)),
    h("span", null, short(t.hash, 10, 6)), h("span", { class: "r" }, t.state === "final" ? when(t.timeMs) : t.state)));
}
const txList = (items: TxSummary[], none: string): HTMLElement =>
  items.length ? h("ul", { class: "rows" }, ...items.map(txRow)) : h("p", { class: "empty" }, none);
const pairs = (...p: [string, Child][]): HTMLElement => h("dl", { class: "pairs" }, ...p.map(([k, v]) => h("div", null, h("dt", null, k), h("dd", null, v))));
const addressLink = (a: string | null): Child => (a ? h("a", { href: `#/address/${a}` }, a) : "not reported");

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
    } catch (e) { msg.textContent = `${why(e)}${text === LOCAL_NODE ? " Is the BHRAM app or node running here? Your browser may also ask for permission to reach it." : ""}`; box.setAttribute("aria-invalid", "true"); box.focus(); }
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
      s ? h("span", null, [s.network, s.peers === null ? "" : many(s.peers, "peer", "peers"), s.syncing === true ? "still catching up" : ""].filter(Boolean).join(", ")) : null,
      h("button", { type: "button", class: "quiet", onclick: () => chooseNode() }, "Change node")),
    s && s.network !== __NETWORK_ID__ ? h("p", { class: "warn" }, `This node belongs to another network (${s.network}), not to ${__NETWORK_ID__}.`) : null,
    problem ? h("div", { class: "empty", role: "alert" }, h("p", null, problem), h("button", { type: "button", class: "quiet", onclick: () => show() }, "Try again")) : null,
    ...body);
}

async function overview(c: NodeClient, mine: number): Promise<void> {
  const [st, su, va] = await Promise.allSettled([c.status(), c.supply(), c.validators()]);
  if (mine !== run) return;
  if (st.status === "rejected") { frame(c, null, why(st.reason)); return; }
  const s = st.value, supply: Supply | null = su.status === "fulfilled" ? su.value : null, vals = va.status === "fulfilled" ? va.value : null;
  const heights = s.height === null ? [] : Array.from({ length: Math.min(8, s.height + 1) }, (_, i) => s.height! - i);
  const blocks = (await Promise.allSettled(heights.map((n) => c.block(n)))).flatMap((b) => (b.status === "fulfilled" ? [b.value] : []));
  if (mine !== run) return;
  const latest = blocks.flatMap((b) => b.txs.map((t) => ({ ...t, state: "final" as const, timeMs: t.timeMs ?? b.timeMs }))).slice(0, 10);
  const num = (k: string, v: string, small: string): HTMLElement => h("div", null, h("dt", null, k), h("dd", null, v, small ? h("small", null, small) : null));
  frame(c, s, "",
    h("dl", { class: "numbers" },
      num("Latest block", s.height === null ? "not reported" : count(s.height), s.headTimeMs === null ? "" : when(s.headTimeMs)),
      num("Validators", s.validators === null ? "not reported" : count(s.validators), s.approvalsNeeded === null ? "" : `${s.approvalsNeeded} must agree`),
      num("Coins that exist", supply?.minted ? amount(supply.minted) : "not reported", supply?.cap ? `of ${amount(supply.cap)} at most` : ""),
      num("Destroyed in fees", supply?.burned ? amount(supply.burned) : "not reported", "")),
    h("div", { class: "split" },
      h("section", null, h("h2", null, "Latest payments"), txList(latest, "No payments in the last few blocks."),
        h("h2", { class: "gap" }, "Validators"),
        vals === null ? h("p", { class: "empty" }, "This node did not return the validators.") : vals.length === 0 ? h("p", { class: "empty" }, "No validators reported.")
          : h("ul", { class: "rows" }, ...vals.map((v) => h("li", null, h("a", { class: "row", href: `#/address/${v.address}` },
            h("b", null, short(v.address)), h("span", { class: "n" }, v.bond === null ? "" : `${amount(v.bond)} bond`), h("span", null, v.active === false ? "not voting now" : v.active ? "voting" : "")))))),
      h("section", null, h("h2", null, "Latest blocks"),
        blocks.length ? h("ul", { class: "rows" }, ...blocks.map((b) => h("li", null, h("a", { class: "row", href: `#/block/${b.height}` },
          h("b", null, `Block ${count(b.height)}`), h("span", { class: "r" }, when(b.timeMs)), h("span", null, many(b.txs.length, "entry", "entries")), h("span", { class: "r" }, b.votes === null ? "" : many(b.votes, "vote", "votes")))))) : h("p", { class: "empty" }, "This node did not return any blocks."))));
}

async function blockPage(c: NodeClient, mine: number, height: number): Promise<void> {
  const [s, b] = await Promise.all([c.status().catch(() => null), c.block(height).catch((e: unknown) => e)]);
  if (mine !== run) return;
  if (b instanceof Error || !b) { frame(c, s, why(b)); return; }
  const v = b as BlockView;
  frame(c, s, "", h("section", { class: "one" }, h("h2", null, `Block ${count(v.height)}`),
    pairs(["Time", v.timeMs === null ? "not reported" : `${new Date(v.timeMs).toLocaleString()} (${when(v.timeMs)})`], ["Votes", v.votes === null ? "not reported" : count(v.votes)], ["Made by", addressLink(v.proposer)],
      ["Block number", h("code", null, v.hash)], ["Block before", v.height > 0 ? h("a", { href: `#/block/${v.height - 1}` }, h("code", null, no(v.prevHash))) : "none, this is the first"]),
    h("h3", null, many(v.txs.length, "entry", "entries")), txList(v.txs.map((t) => ({ ...t, state: "final", timeMs: t.timeMs ?? v.timeMs })), "This block is empty. The network makes one now and then to show it is alive."),
    s?.height !== null && s && v.height < s.height ? h("p", { class: "after" }, h("a", { href: `#/block/${v.height + 1}` }, "Next block")) : null));
}

async function txPage(c: NodeClient, mine: number, hash: string): Promise<void> {
  const [s, t] = await Promise.all([c.status().catch(() => null), c.tx(hash).catch((e: unknown) => e)]);
  if (mine !== run) return;
  if (t instanceof Error || !t) { frame(c, s, t instanceof NodeError && t.answered ? "This node does not know that payment. It may be very new, or the number may be wrong." : why(t)); return; }
  const x = t as TxSummary;
  const word = { final: "Final", pending: "Pending, not in a block yet", refused: `Refused${x.reason ? `: ${x.reason}` : ""}`, unknown: "not reported" }[x.state];
  frame(c, s, "", h("section", { class: "one" }, h("h2", null, KIND[x.kind] ?? "Entry"),
    pairs(["State", word], ["Amount", x.amount === null ? "not reported" : amount(x.amount)], ["Fee", x.fee === null ? "not reported" : amount(x.fee)], ["From", addressLink(x.from)], ["To", addressLink(x.to)],
      ["Block", x.height === null ? "none yet" : h("a", { href: `#/block/${x.height}` }, count(x.height))], ["Time", x.timeMs === null ? "not reported" : `${new Date(x.timeMs).toLocaleString()} (${when(x.timeMs)})`], ["Payment number", h("code", null, x.hash)])));
}

async function addressPage(c: NodeClient, mine: number, address: string): Promise<void> {
  const [s, p] = await Promise.all([c.status().catch(() => null), c.history(address, null).catch((e: unknown) => e)]);
  if (mine !== run) return;
  if (p instanceof Error || !p) { frame(c, s, why(p)); return; }
  let page = p as { items: TxSummary[]; next: string | null };
  const items = [...page.items], holder = h("div"), more = h("button", { type: "button", class: "btn line", onclick: async () => {
    (more as HTMLButtonElement).disabled = true;
    try { page = await c.history(address, page.next); items.push(...page.items); draw(); } catch (e) { put(note, why(e)); }
    (more as HTMLButtonElement).disabled = false;
  } }, "Show older"), note = h("p", { class: "hint note-bad", role: "status" });
  const draw = (): void => { put(holder, txList(items, "Nothing has been paid to or from this address, as far as this node knows.")); more.hidden = page.next === null; };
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
