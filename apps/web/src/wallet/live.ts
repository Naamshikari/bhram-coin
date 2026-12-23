// What really happened to a payment and to the network, one entry at a time.
// The pictures draw only these. A node on this computer tells every step
// (`/v1/events`); a public node does not, so then the page only learns that
// the payment stands in a block and whose signatures are under it. What
// nobody told stays missing: no step is ever made up here.
import { NodeClient, readEvents, type NodeEvent, type Voting } from "../lib/rpc.ts";
import { count } from "../lib/format.ts";
import { call } from "./client.ts";

export type Step = { ms: number } & (
  | { what: "proving" | "proved" }
  | { what: "signed" }
  /** The chosen node answered that it has it. It does not say who else. */
  | { what: "node" }
  /** quiet: first through one computer only. */
  | { what: "handed"; peers: number; quiet: boolean }
  /** It came back from someone else, so it is known everywhere. */
  | { what: "open" }
  | { what: "included"; height: number; round: number; proposer: string; validators?: Voter[]; needed?: number }
  /** stage 1: accepts the block. 2: signs it for good. */
  | { what: "vote"; who: string; weight: number; stage: 1 | 2 }
  | { what: "passed"; weight: number; needed: number; total: number }
  | { what: "again"; round: number }
  | { what: "final"; height: number; tookMs: number | null; signers?: Voter[] }
  | { what: "refused"; reason: string });
export interface Voter { who: string; weight: number }
export interface Beat { ms: number; height: number; signers: number; total: number; txs: number }

export const people = (n: number): string => (n === 1 ? "1 computer" : `${count(n)} computers`);
export const calm = (): boolean => matchMedia("(prefers-reduced-motion: reduce)").matches;
/** Runs `fn` at most every `ms` while the page can be seen. */
export function ticker(ms: number, fn: () => void): () => void {
  const t = window.setInterval(() => { if (!document.hidden) fn(); }, ms);
  return () => window.clearInterval(t);
}

const KEPT = 200;
/** Asks the chosen node through the worker, and sorts its answers by payment. */
class Live {
  client: NodeClient | null = null;
  /** The node tells every step. null: not known yet. */
  detailed: boolean | null = null;
  #run = 0;
  #steps = new Map<string, Step[]>();
  #hear = new Map<string, Set<(s: Step) => void>>();
  #set: Voting | null = null;
  #setAt = 0;
  #offers: { height: number; round: number; block: string; txs: string[] }[] = [];
  #votes: Extract<NodeEvent, { kind: "vote" }>[] = [];

  use(url: string | null): void {
    this.#run++; this.detailed = null; this.#set = null; this.#offers = []; this.#votes = [];
    this.client = url === null ? null : new NodeClient(url, (path) => call("look", path));
    if (this.client) void this.#follow(this.#run);
  }
  /** The wallet was locked: which payments were made here is nobody's business. */
  forget(): void { this.#steps.clear(); this.#hear.clear(); this.#offers = []; }

  signed(id: string, begun: number, private_: boolean): void {
    if (this.#steps.get(id)?.some((s) => s.what === "signed")) return;
    const ms = Date.now(), first: Step[] = [...(private_ ? [{ ms: begun, what: "proving" } as const, { ms, what: "proved" } as const] : []), { ms, what: "signed" }];
    this.#steps.set(id, [...first, ...(this.#steps.get(id) ?? [])]);
    while (this.#steps.size > KEPT) this.#steps.delete(this.#steps.keys().next().value!);
  }
  known(id: string): boolean { return (this.#steps.get(id)?.length ?? 0) > 0; }
  add(id: string, s: Step): void {
    const all = this.#steps.get(id) ?? [], over = all.some((x) => x.what === "final" || x.what === "refused");
    if (over || (s.what === "node" && all.some((x) => x.what === "node" || x.what === "handed"))) return;
    this.#steps.set(id, [...all, s]);
    for (const f of this.#hear.get(id) ?? []) f(s);
  }
  follow(id: string, fn: (s: Step) => void): () => void {
    const set = this.#hear.get(id) ?? new Set(); set.add(fn); this.#hear.set(id, set);
    for (const s of this.#steps.get(id) ?? []) fn(s);
    // Without events the page asks about this one payment while it is looked at.
    const stop = ticker(1000, () => { if (this.detailed !== true) void this.#ask(id); });
    return () => { stop(); set.delete(fn); };
  }

  async voters(): Promise<{ list: Voter[]; needed: number | null }> {
    if (!this.client) return { list: [], needed: null };
    if (!this.#set || Date.now() - this.#setAt > 30_000) { this.#set = await this.client.validators().catch(() => null); this.#setAt = Date.now(); }
    return { list: (this.#set?.list ?? []).filter((v) => v.weight !== null && v.weight !== "0").map((v) => ({ who: v.id, weight: Number(v.weight) })), needed: this.#set?.needed ? Number(this.#set.needed) : null };
  }
  async #signers(height: number): Promise<{ list: Voter[]; needed: number | null; signed: Voter[]; round: number; proposer: string }> {
    const [v, b] = await Promise.all([this.voters(), this.client?.block(height).catch(() => null) ?? null]);
    // Someone who has left the set since then is not weighed.
    return { ...v, signed: (b?.signers ?? []).flatMap((id) => v.list.filter((x) => x.who === id)), round: b?.round ?? 0, proposer: b?.proposer ?? "" };
  }
  /** The end of a payment that was final before anybody looked. */
  async settled(id: string, height: number): Promise<Step[]> {
    void id;
    const s = await this.#signers(height), ms = Date.now();
    return s.list.length ? [{ ms, what: "included", height, round: s.round, proposer: s.proposer, validators: s.list, ...(s.needed === null ? {} : { needed: s.needed }) }, { ms, what: "final", height, tookMs: null, signers: s.signed }] : [];
  }

  #asking = false;
  async #ask(id: string): Promise<void> {
    const all = this.#steps.get(id) ?? [], c = this.client;
    if (this.#asking || !c || all.some((x) => x.what === "final" || x.what === "refused")) return;
    this.#asking = true;
    try {
      const t = await c.tx(id);
      if (t.state === "pending") this.add(id, { ms: Date.now(), what: "node" });
      else if (t.state === "final" && t.height !== null) await this.#final(id, t.height, Date.now());
    } catch { /* no answer says nothing about the payment */ } finally { this.#asking = false; }
  }
  async #final(id: string, height: number, ms: number): Promise<void> {
    const s = await this.#signers(height), all = this.#steps.get(id) ?? [], signed = all.find((x) => x.what === "signed")?.ms;
    if (!all.some((x) => x.what === "included")) this.add(id, { ms, what: "included", height, round: s.round, proposer: s.proposer, ...(s.list.length ? { validators: s.list } : {}), ...(s.needed === null ? {} : { needed: s.needed }) });
    this.add(id, { ms, what: "final", height, tookMs: signed === undefined ? null : Math.max(0, ms - signed), signers: s.signed });
  }

  /** Listens to a node that tells. One that does not is asked once and never again. */
  async #follow(run: number): Promise<void> {
    let after = 0, first = true;
    for (;;) {
      if (document.hidden) { await new Promise((ok) => setTimeout(ok, 1000)); if (run !== this.#run) return; continue; }
      const r = await call("look", `/v1/events?after=${after}&wait=${first ? 0 : 10}`).catch(() => null);
      if (run !== this.#run) return;
      if (r && r.status === 404) { this.detailed = false; return; }
      let e = null;
      if (r?.status === 200) try { e = readEvents(JSON.parse(r.text)); } catch { /* not a list of events */ }
      if (!e) { this.detailed = r ? false : null; await new Promise((ok) => setTimeout(ok, 5000)); if (run !== this.#run) return; continue; }
      this.detailed = true;
      const set = await this.voters();
      if (run !== this.#run) return;
      for (const x of e.events) this.#event(x, set);
      after = e.next; first = false;
    }
  }
  #event(x: NodeEvent, set: { list: Voter[]; needed: number | null }): void {
    const tell = (o: { txs: string[] }, s: Step): void => { for (const t of o.txs) if (this.#steps.has(t)) this.add(t, s); };
    switch (x.kind) {
      case "tx_handed": tell({ txs: [x.tx] }, { ms: x.ms, what: "handed", peers: x.peers, quiet: x.quiet }); break;
      case "tx_seen_back": tell({ txs: [x.tx] }, { ms: x.ms, what: "open" }); break;
      case "proposed": {
        const o = { height: x.height, round: x.round, block: x.block, txs: x.txs };
        this.#offers = [...this.#offers.filter((p) => p.height >= x.height - 1), o];
        tell(o, { ms: x.ms, what: "included", height: x.height, round: x.round, proposer: x.proposer, ...(set.list.length ? { validators: set.list } : {}), ...(set.needed === null ? {} : { needed: set.needed }) });
        // Votes can be here before the block they are for.
        for (const v of this.#votes.filter((v) => v.block === x.block && v.round === x.round)) tell(o, { ms: x.ms, what: "vote", who: v.validator, weight: v.weight, stage: v.last ? 2 : 1 });
        break;
      }
      case "vote":
        this.#votes = [...this.#votes.filter((v) => v.height >= x.height), x];
        for (const o of this.#offers) if (o.block === x.block && o.round === x.round) tell(o, { ms: x.ms, what: "vote", who: x.validator, weight: x.weight, stage: x.last ? 2 : 1 });
        break;
      case "quorum": for (const o of this.#offers) if (o.height === x.height && o.round === x.round) tell(o, { ms: x.ms, what: "passed", weight: x.weight, needed: x.needed, total: x.total }); break;
      case "round_failed": for (const o of this.#offers) if (o.height === x.height && o.round === x.round) tell(o, { ms: x.ms, what: "again", round: x.round }); break;
      case "final": for (const t of x.txs) if (this.#steps.has(t)) void this.#final(t, x.height, x.ms); break;
    }
  }
}
export const live = new Live();
export const steps = (payment: string, fn: (s: Step) => void): (() => void) => live.follow(payment, fn);
