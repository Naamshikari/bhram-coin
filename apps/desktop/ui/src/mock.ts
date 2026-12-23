// A stand-in for the Rust side, for previews and screenshots only.
// Never part of the app: scripts/build.ts adds it only with --mock.
// Pick a state with the address, e.g. /?wallet=open&node=synced&pays=1
import type { Act, CodeView, Commands, Island, IslandSale, OfflineStep, Payment, Preview, SafeLeaving, SafeMove, SafeView, Says, Settings, View } from "./api.ts";
import type { Pulse, Step } from "./live.ts";
import { NETWORK, PAYMENT } from "./recorded.ts";
import { ARMED_SAYS, NOTES, SAFE, SLIP, add, armed, asHeir, duty, heir, notices, pocket } from "../../tests/fixtures.ts";

const q = new URLSearchParams(location.search);
const ADDRESS = "bhr1q7m4x9dzt3v0k5wyr8shp2eun6jlacgfqwd4t8rkz3hy5m0vx7cse2ulk9p";
const OTHER = "bhr1p5c8vw3ek0ghzr7td2q9xnm4jl6ysuafy8kqe3xv0wt5hr2dz9mlc7nug4s";
const SHOP = "bhr1m2ytd6kq0e7xw4gc9rz5hv8pn3sjulaf6wk2d0y4e8xq7mtzr5c3h9vnspg";
const WORDS = ("abandon ability able about above absent absorb abstract absurd abuse access accident " +
  "account accuse achieve acid acoustic acquire across act action actor actress actual").split(" ");
const NUMBER = "7C1E 90AB 44D2 F3E8 0B6A 5519 C7D0 2E8F";
const now = Date.now(), min = 60_000;
const pay = (p: Partial<Payment>): Payment => ({ id: crypto.randomUUID().replaceAll("-", "").repeat(2), kind: "sent",
  amount: "0", fee: "1000", other: OTHER, state: "final", timeMs: now, height: 48_000, reason: null, jointUntilMs: null, ...p });

const all = q.get("all") === "1";
const state = q.get("node") ?? "synced";
const KEYS = Array.from({ length: 7 }, (_, i) => `${"0123456"[i]}f`.repeat(32));
const ISLAND: Island = { id: "15".repeat(32), bond: "500000000", cap: "1500000000", locked: "212000000", feePpm: 1000, open: true, approved: true, seats: KEYS.map((keeper, seat) => ({ seat, keeper, taken: true })) };
const SALE: IslandSale = { id: "8a".repeat(32), amount: "12500000", state: "waiting", votes: 3, island: ISLAND.id, atMs: now - 2 * min, claimBeforeMs: now + 2 * 1440 * min, bondUntilMs: now + 20 * min, endsMs: null, copyProof: false, digits: "481 906" };
/** A vault in one of its stages, as its owner or as the recovery wallet ("r-" in front). */
function vault(name: string, daily = false): SafeView {
  const rec = name.startsWith("r-"), at = name.replace("r-", ""), day = 1440 * min;
  const go = (amount: string, to: string, ms: number): SafeLeaving => ({ amount, to, toMe: to === ADDRESS, readyMs: now + ms, over: ms <= 0, askedHere: false, shut: q.get("shut") !== null });
  const [stage, leaving, own, other]: [SafeView["stage"], SafeLeaving | null, SafeMove[], SafeMove[]] =
    at === "ask" ? ["owner", go("250000000", SHOP, 19 * 60 * min), ["putin", "takeback", "agree", "rescue"], ["putin", "refuse", "agree"]]
    : at === "over" ? ["owner", go("250000000", SHOP, -min), ["putin", "takeback", "agree", "finish", "rescue"], ["putin", "refuse", "agree", "finish"]]
    : at === "fetch" ? ["recovery", go("18400000000", rec ? ADDRESS : OTHER, 6 * day), ["refusefetch", "agree", "rescue"], ["agree"]]
    : at === "dispute" ? ["dispute", null, ["agree", "rescue"], ["fetch", "agree"]]
    : ["quiet", null, ["putin", "ask", "agree", "rescue"], ["putin", "fetch", "agree"]];
  return { id: "5a".repeat(32), amount: "18400000000", owner: rec ? SHOP : ADDRESS, recovery: rec ? ADDRESS : OTHER, isOwner: !rec, isRecovery: rec, inherited: null,
    stage, leaving, alarm: leaving !== null && !(rec && at === "fetch"), can: rec ? other : own, waitMs: at === "fetch" ? 7 * day : day, daily, heir: daily && !rec ? heir(q.get("heir") ?? "", now) : null, recoveryEmpty: q.get("empty") !== null };
}
const view: View = {
  wallet: { state: (q.get("wallet") ?? "none") as View["wallet"]["state"], address: ADDRESS,
    others: q.get("others") ? [{ name: "aside-1", address: OTHER, atMs: now - 3 * 1440 * min }] : [] },
  balance: q.get("balance") === "none" ? null : { spendable: q.get("pays") ? "2481506250" : "0", held: q.get("pays") ? "52000000" : "0" },
  payments: q.get("pays") ? [
    pay({ kind: "sent", amount: "40000000", state: "pending", timeMs: now, height: null }),
    pay({ kind: "received", amount: "125500000", other: SHOP, timeMs: now - 42 * min }),
    pay({ kind: "sent", amount: "300000000", state: "refused", height: null, timeMs: now - 3 * 60 * min, reason: "The network refused it because these coins were already spent from another computer." }),
    pay({ kind: "reward", amount: "4181250", other: "", timeMs: now - 26 * 60 * min }),
    pay({ kind: "staked", amount: "1000000000", other: "", timeMs: now - 3 * 1440 * min }),
    pay({ kind: "faucet", amount: "100000000", other: "", timeMs: now - 9 * 1440 * min }),
  ] : [],
  node: {
    phase: state as View["node"]["phase"], helping: q.get("help") !== "0",
    peers: state === "synced" ? (all ? 6 : 8) : state === "syncing" ? 3 : 0, height: state === "syncing" ? 30_934 : 48_211,
    target: state === "syncing" ? 48_211 : state === "synced" ? 48_211 : null, diskBytes: 1_840_000_000,
    lastBlockMs: now - Number(q.get("ago") ?? 2) * 1000, version: "0.2.0",
    message: state === "failed" ? "There is no disk space left. Free some space, then try again." : null,
    address: "7f3c9a5be21d04c86aa1f7e93b5d20c4418e6f7ab9d3c50217e8a4f6bc09d312@203.0.113.5:8644", remote: false, visitors: [], hiddenAddresses: [],
  },
  network: q.get("net") === "none" ? null : { id: "bhram-testnet-4", validators: 7, epoch: 132,
    minted: "1482901337000", burned: "24118500", cap: "369000000000000" },
  earn: { staked: q.get("pays") ? "1000000000" : "0", stakes: q.get("pays") ? [{ id: "s1", amount: "600000000" }, { id: "s2", amount: "400000000" }] : [],
    leaving: q.get("pays") ? [{ id: "w1", amount: "50000000", readyMs: now + 3 * 1440 * min, ready: false }] : [], earned: "18420000", epochEndsMs: now + 5 * 60 * min },
  validator: { state: (q.get("validator") ?? "no") as "no", bond: "5000000000", minBond: "1000000000", waitMs: 4 * 1440 * min, readyMs: null, here: q.get("here") === "1",
    need: { minimum: "1000000000", short: q.get("bond") === "now" ? "400000000" : "0", countsUntilMs: q.get("bond") === "now" ? now + 6 * 1440 * min : null,
      nextMinimum: "10000000000", nextShort: q.get("bond") ? "5000000000" : "0", earliestMs: now + 70 * 1440 * min, aboutMs: now + 120 * 1440 * min, due: q.get("bond") as "now" | "soon" | null },
    lockVote: q.get("voted") ? now + 50 * 60 * min : null, lockAtMs: q.get("validator") === "active" && q.get("here") ? now + 50 * 60 * min : null },
  lockWarning: q.get("lock") ? { locksMs: q.get("lock") === "set" ? now + 26 * 60 * min : null, asks: q.get("lock") === "vote" ? [{ atMs: now + 50 * 60 * min, votes: 1, weight: "1000000000" }] : [], total: "7000000000",
    opened: 0, connected: state === "synced", unclaimed: q.get("wallet") === "locked" ? null : 1, deposit: "1900000000", hearsay: q.get("hearsay") === "1" } : null,
  locks: q.get("pays") ? [
    { id: "a1", template: "timelock", amount: "250000000", claimable: false, atMs: now + 69 * 1440 * min, refund: false, needed: 0, members: 0, now: "0" },
    { id: "b2", template: "multi_key", amount: "80000000", claimable: false, atMs: null, refund: false, needed: 2, members: 3, now: "0" },
    { id: "c3", template: "allowance", amount: "900000000", claimable: true, atMs: now + 8 * 1440 * min, refund: false, needed: 0, members: 0, now: "25000000" }] : [],
  ready: { private: all, offline: all, island: all, zones: all, budgets: true, safe: all, programs: all, recovery: all, nym: all, pocket: all, rules: false, pieces: all, slips: false, armed: all },
  hidden: all ? { balance: "812250000", address: "bhrp2" + "5c1e0d7ab93f42868e1470cbfd26a95338b6e7f2d10c4a9b57ee03d1c8f64a27".repeat(40), problem: null, stopped: q.get("stopped") !== null } : null,
  offline: all ? { opened: q.get("deposit") !== "0", registered: true, free: "1900000000", limit: "25000000", bondTimes: 5, lifeMs: 30 * min, fromMs: now - min, freshUntilMs: q.get("fresh") === "0" ? now - min : now + 1437 * min, flagged: false, notes: [
    { id: "o1", amount: "20000000", role: "ready", state: "draft", with: null, usableUntilMs: now + 24 * min, claimBeforeMs: now + 200 * min, settlesMs: null, contested: false },
    { id: "o2", amount: "10000000", role: "received", state: "bonded", with: OTHER, usableUntilMs: 0, claimBeforeMs: now + 520 * min, settlesMs: null, contested: false },
    { id: "o3", amount: "5000000", role: "received", state: "settling", with: SHOP, usableUntilMs: 0, claimBeforeMs: 0, settlesMs: now + 210 * min, contested: false },
    { id: "o4", amount: "15000000", role: "received", state: "settling", with: OTHER, usableUntilMs: 0, claimBeforeMs: 0, settlesMs: null, contested: true }] } : null,
  island: all ? { islands: [ISLAND], keeper: q.get("keeper") ? { key: KEYS[2] as string, island: ISLAND.id, seat: 2, notes: 418, usedPermille: 37, bond: ISLAND.bond, earned: "4310000", slashed: false, freeMs: null } : null,
    notes: [{ id: "6c".repeat(32), island: ISLAND.id, amount: "25000000", bond: "125000000", state: "ready", bondedUntilMs: now + 30 * min, usableUntilMs: now + 700 * min, backMs: now + 3 * 1440 * min },
      { id: "6d".repeat(32), island: ISLAND.id, amount: "10000000", bond: "0", state: "given", bondedUntilMs: 0, usableUntilMs: now + 100 * min, backMs: now + 2 * 1440 * min }],
    sales: [SALE, { ...SALE, id: "8b".repeat(32), amount: "4500000", state: "final", votes: 5, bondUntilMs: null }, { ...SALE, id: "8c".repeat(32), amount: "90000000", state: "unknown", votes: 5, bondUntilMs: null }] } : null,
  safes: all && q.get("safe") !== "none" ? [...(q.get("vaults") ? [{ ...vault("ask"), id: "5b".repeat(32), inherited: SHOP, amount: "3000000000" }] : []), q.get("heir") === "mine" ? asHeir(vault("quiet", true)) : vault(q.get("safe") ?? "quiet", true)] : [],
  pocket: all ? pocket(q.get("pocket") ?? "", now, q.get("safe") === "none" || q.get("heir") === "mine" || q.get("safe")?.startsWith("r-") ? null : "5a".repeat(32)) : null,
  armed: all ? armed(q.get("armed") ?? "", now) : [],
  programs: all ? [
    { id: "5e".repeat(32), code: "c0".repeat(32), name: "Escrow", holds: [["money", "240.0 BHRAM"]], rows: [["buyer", `@${ADDRESS}`], ["seller", `@${SHOP}`], ["until", "1800000000000 ms"]],
      promises: ["paid(seller) == old(value(money))"], canChange: false, next: null,
      actions: [{ name: "release", needs: [], fee: "2100" }, { name: "refund", needs: [], fee: "2100" }] },
    { id: "7a".repeat(32), code: "d1".repeat(32), name: "Loyalty", holds: [], rows: [["owner", `@${SHOP}`]], promises: ["supply(Point) <= 1000000 Point"], canChange: true, next: { code: "e2".repeat(32), fromMs: now + 5 * 1440 * min },
      actions: [{ name: "give", needs: [["to", "Key"], ["n", "Amount<Point>"]], fee: "2400" }, { name: "redeem", needs: [["points", "Coin<Point>"]], fee: "2600" }] }] : [],
  codes: all ? [["c0".repeat(32), "Escrow"]] : [],
  assets: all ? [{ id: "9b".repeat(32), symbol: "Point", amount: "340", issuer: "7a".repeat(32) }] : [],
  recovery: all ? { waitMs: 7 * 1440 * min, unsure: null,
    against: q.get("taken") ? { address: ADDRESS, to: OTHER, state: q.get("taken") as "waiting" | "done", endsMs: now + 5 * 1440 * min, left: "0" } : null,
    takes: q.get("takes") ? [{ address: OTHER, to: ADDRESS, state: "done", endsMs: now - 60 * min, left: "310000000" },
      { address: "bhr1z8yvc3hr6nju4eflap2g7q9x7m2kd4w0s5tx5kd8w3mz9t4", to: ADDRESS, state: "waiting", endsMs: now + 3 * 1440 * min, left: "0" }] : [] } : null,
  budgets: q.get("pays") ? [
    { id: "g1", name: "Travel assistant", to: "bhr1q9x7m2kd4w0s5tz8yvc3hr6nju4eflap2g7qx5kd8w3mz9t4", limit: "50000000", left: "31600000", total: "412000000", periodMs: 1440 * min, renewsMs: now + 400 * min, endsMs: now + 40 * 1440 * min, ended: false, payees: 0 },
    { id: "g2", name: "Server costs", to: "bhr1z8yvc3hr6nju4eflap2g7q9x7m2kd4w0s5tx5kd8w3mz9t4", limit: "200000000", left: "8500000", total: "608500000", periodMs: 30 * 1440 * min, renewsMs: now + 9000 * min, endsMs: null, ended: false, payees: 2 },
    { id: "g3", name: "", to: "bhr1h6nju4eflap2g7q9x7m2kd4w0s5tx5kd8w3mz9t4z8yvc3r", limit: "20000000", left: "0", total: "14000000", periodMs: 1440 * min, renewsMs: now, endsMs: now - 90 * min, ended: true, payees: 0 }] : [],
  zones: all ? [
    { id: "z1", name: "Victoria market", balance: "120000000", reserve: "90000000000", issued: "61250000000", validators: 9, open: true },
    { id: "z2", name: "Campus", balance: "0", reserve: "10000000000", issued: "0", validators: 4, open: false }] : [],
  stops: q.get("stopped") ? [{ part: "private", why: "itself", height: 48_190 }] : [],
  duty: q.get("pays") ? duty(q.get("duty") ?? "") : null,
  update: { configured: q.get("update") === "1", key: q.get("update") === "1" ? "RWRMOCKKEY" : null, available: null, notes: null, installing: false },
  networkNumber: q.get("net") === "none" ? null : NUMBER, official: null, faucet: true,
};
/** Parts that are not joined yet, with made-up values from the tests. */
const fresh = q.get("new") === "1";
if (fresh) add(view, q, now);
let settings: Settings = { startAtLogin: true, route: "direct", proxy: "", remote: "", openWaiting: false, visitors: [], peers: q.get("pays") ? ["2b90d1f6a47c3e58b01f9d62c7a5e8430d1b6f29e4c78a53f0b2d9e6174ca835@198.51.100.20:8644"] : [], zoom: 100,
  lockAfterMinutes: 15, dataDir: "/home/you/.local/share/org.bhram.desktop", version: "0.2.0", platform: (q.get("os") ?? "linux") as "linux" };

const heard: [string, (e: { payload: unknown }) => void][] = [];
const listeners: ((e: { payload: unknown }) => void)[] = [];
const push = (): void => listeners.forEach((f) => f({ payload: structuredClone(view) }));
const micro = (t: string): bigint => {
  const m = /^(\d+)(?:[.,](\d{1,6}))?$/.exec(t.trim());
  if (!m) throw new Error("Type an amount, for example 12.5.");
  return BigInt(m[1] ?? "0") * 1_000_000n + BigInt((m[2] ?? "").padEnd(6, "0") || "0");
};
const steps = new Map<string, Step[]>();
/** The recorded run, moved to now. Block numbers continue from the view's. */
const BASE = 48_210;
const tell = (name: string, payload: unknown): void => heard.filter(([n]) => n === name).forEach(([, f]) => f({ payload: structuredClone(payload) }));
const play = (id: string, upTo: number): void => {
  const t0 = Date.now(), list: Step[] = [];
  steps.set(id, list);
  for (const x of fresh ? SLIP : PAYMENT) if (x.ms <= upTo) setTimeout(() => {
    const step = { ...x, ms: t0 + x.ms, ...("height" in x && x.height ? { height: BASE + x.height } : {}) } as Step;
    list.push(step); tell("step", { payment: id, step });
  }, x.ms);
};
const network: Pulse[] = [];
const run = (): void => {
  // Begins just before the second block, so that one arrives while you look.
  const lead = Number(q.get("lead") ?? 5000), t0 = Date.now() - lead;
  // Later in the recording computers were stopped on purpose; ?until=60000 shows that too.
  for (const x of NETWORK) {
    if (x.ms > Number(q.get("until") ?? 20_000)) break;
    const pulse = { ...x, ms: t0 + x.ms, ...("height" in x ? { height: BASE + x.height } : {}) } as Pulse;
    const go = (): void => {
      network.push(pulse); tell("pulse", pulse);
      if (pulse.what === "block") { view.node.height = pulse.height; view.node.target = pulse.height; view.node.lastBlockMs = pulse.ms; push(); }
      else if (network.length > 6) { view.node.peers += pulse.what === "joined" ? 1 : -1; push(); }
    };
    if (x.ms <= lead) go(); else setTimeout(go, x.ms - lead);
  }
};
const track = (p: Payment, done?: () => void): Payment => {
  view.payments = [p, ...view.payments];
  const end = q.get("end") ?? "final", known = q.get("steps") !== "0" && end !== "refused", upTo = Number(q.get("upto") ?? (end === "pending" ? 1500 : Infinity));
  if (known) play(p.id, upTo);
  if (end !== "pending") setTimeout(() => {
    p.state = end as Payment["state"]; p.timeMs = Date.now();
    if (end === "final") done?.();
    if (end === "refused") p.reason = "The network refused it because these coins were already spent from another computer.";
    push();
  }, known ? (fresh ? 660 : 2147) : 900);
  push();
  return structuredClone(p);
};
const drafts = new Map<string, Payment>();
/** In the shape of the wallet's own words, without their exactness. */
const TITLE: Record<Act["do"], string> = { send: "Send", stake: "Stake", unstake: "Unstake", withdraw: "Take out", bond: "Post a bond", unbond: "Take the bond back", lock: "Lock until a date", claim: "Take coins out of a lock",
  cancel: "Take coins back", hide: "Make coins private", sendhidden: "Send privately", reveal: "Make coins public", deposit: "Add to the offline deposit", undeposit: "Take out of the offline deposit", register: "Allow offline notes on this device",
  note: "Prepare an offline note", settle: "Settle an offline note", safein: "Put coins into the vault", safeout: "Take coins out of the vault", safemove: "Move the vault", safestart: "Start your vault", safefeed: "Send", heir: "Name an heir", heirmove: "Say that you are here",
  duty: "Let this computer answer", arm: "Lock money for a shop", armedrelease: "Let a customer's money go", armedback: "Take locked money back", budget: "Set a spending limit", stopbudget: "Stop a spending limit", collect: "Bring coins here", stoprecovery: "Stop the recovery of this wallet",
  program: "Ask a contract", island: "Island", zone: "Move coins between zones" };
const words = (title: string, to: string, n: bigint, fee: bigint, left: bigint): Says => {
  const sum = (x: bigint): string => `${Number(x) / 1e6} BHRAM`;
  return { title, warnings: ["This cannot be taken back once it is approved."], lines: [
    { label: "Amount", value: sum(n), kind: "amount" }, ...(to ? [{ label: "To", value: to, kind: "address" as const }] : []),
    { label: "Fee", value: sum(fee), kind: "amount" }, { label: "Left to spend after", value: sum(left), kind: "amount" }] };
};
/** What an action has done once it is final, as far as these pictures go. */
const effects = new Map<string, () => void>();
const day = 1440 * min;
const spendable = (by: bigint): void => { if (view.balance) view.balance.spendable = String(BigInt(view.balance.spendable) + by); };
const act = (a: Act, n: bigint): void => {
  const e = view.earn, stakes = (): void => { if (e) e.staked = String(e.stakes.reduce((x, k) => x + BigInt(k.amount), 0n)); };
  spendable(["send", "stake", "bond", "lock", "arm", "safein", "safestart", "budget", "deposit", "hide"].includes(a.do) ? -n - 1000n : -1000n);
  switch (a.do) {
    case "stake": e?.stakes.push({ id: crypto.randomUUID(), amount: String(n) }); stakes(); break;
    case "unstake": if (e) { e.stakes = e.stakes.filter((k) => k.id !== a.position); e.leaving.push({ id: a.position, amount: String(n), readyMs: Date.now() + 2 * day, ready: false }); } stakes(); break;
    case "withdraw": if (e) e.leaving = e.leaving.filter((k) => k.id !== a.position); spendable(n); break;
    case "stopbudget": spendable(BigInt(view.budgets.find((b) => b.id === a.id)?.total ?? "0")); view.budgets = view.budgets.filter((b) => b.id !== a.id); break;
    case "budget": view.budgets.push({ id: crypto.randomUUID(), name: a.name, to: a.to, limit: String(micro(a.limit)), left: String(micro(a.limit)), total: String(micro(a.total)), periodMs: a.periodMs, renewsMs: Date.now() + a.periodMs, endsMs: a.endsMs, ended: false, payees: 0 }); break;
    case "stoprecovery": if (view.recovery) view.recovery.against = null; break;
    case "claim": view.locks = view.locks.filter((l) => l.id !== a.id); break;
    case "safestart": view.safes.push({ ...vault("quiet", true), amount: String(n), recovery: a.recovery, heir: heir(a.heir ? "" : "none", Date.now()) });
      if (view.pocket) Object.assign(view.pocket, { vault: "5a".repeat(32), address: SAFE, first: "0", rules: { ...view.pocket.rules, limit: String(micro(a.limit)) } }); break;
    case "duty": if (view.duty) { view.duty.silent = view.duty.silent.filter((x) => x !== a.position); view.duty.elsewhere = view.duty.elsewhere.filter((x) => x !== a.position); if (view.duty.pieces) view.duty.pieces.columns = 8; } break;
    case "safefeed": view.safes.forEach((x) => { x.recoveryEmpty = false; }); break;
    case "safeout": case "safemove": case "safein": {
      const x = view.safes.find((y) => y.id === a.vault), step = a.do === "safemove" ? a.step : a.do;
      if (!x) break;
      const next = step === "takeback" ? "quiet" : step === "safeout" ? "ask" : step === "fetch" ? "fetch" : step === "refuse" || step === "refusefetch" ? "dispute" : null;
      if (step === "safein") x.amount = String(BigInt(x.amount) + n);
      else if (next) Object.assign(x, { ...vault((x.isOwner ? "" : "r-") + next, x.daily), amount: x.amount, heir: x.heir, id: x.id });
      else if (step === "rescue") Object.assign(x, { stage: "closed", leaving: null, alarm: false, can: [], amount: "0" });
      else if (step === "finish") Object.assign(x, { ...vault("quiet", x.daily), amount: String(BigInt(x.amount) - BigInt(x.leaving?.amount ?? "0")), id: x.id });
      break;
    }
    case "heir": view.safes.forEach((x) => { if (x.id === a.vault) x.heir = a.heir ? { ...heir("", Date.now()), address: a.heir } : heir("none", Date.now()); }); break;
    case "heirmove": view.safes.forEach((x) => { if (x.id === a.vault && x.heir) x.heir = a.step === "alive" ? { ...heir("", Date.now()), address: x.heir.address, seenMs: Date.now() } : { ...x.heir, readyMs: Date.now() + 30 * day, can: [] }; }); break;
    case "arm": view.armed.push({ ...(armed("", Date.now())[0] as View["armed"][number]), id: crypto.randomUUID(), other: a.to, amount: String(n), endMs: Date.now() + a.lastsMs, takeUntilMs: Date.now() + a.lastsMs - 60 * min }); break;
    case "armedrelease": case "armedback": view.armed = view.armed.filter((x) => x.id !== a.id); break;
    default: break;
  }
};
const prepare = (a: Act): Preview => {
  const have = BigInt(view.balance?.spendable ?? "0"), fee = 1000n;
  const kinds = { send: "sent", stake: "staked", unstake: "unstaked", withdraw: "withdrawn", bond: "bonded",
    unbond: "unbonded", lock: "locked", claim: "received", cancel: "other",
    hide: "other", sendhidden: "sent", reveal: "other", deposit: "locked", undeposit: "other", register: "other", note: "locked", settle: "other", safein: "locked", safeout: "other", safemove: "contract", duty: "other", safestart: "contract", safefeed: "sent", arm: "locked", armedrelease: "contract", armedback: "contract", heir: "contract", heirmove: "contract", budget: "locked", stopbudget: "other", program: "contract", island: "island", collect: "collected", stoprecovery: "recoverystopped", zone: "other" } as const;
  let to = "to" in a ? a.to.trim().replace(/^bhram:/, "").split("?")[0] ?? "" : "";
  if (a.do === "lock" && !to) to = ADDRESS;
  if ("to" in a && !(a.do === "safemove" && a.step !== "agree") && !(a.do === "safeout" && !to) && a.do !== "sendhidden" && a.do !== "zone" && !(a.do === "send" ? /^bhrv?1[02-9ac-hj-np-z]{40,}$/ : /^bhr1[02-9ac-hj-np-z]{40,}$/).test(to)) throw new Error("This is not a BHRAM address. One starts with bhr1. Check for a missing character.");
  let n = 0n;
  if ("amount" in a) {
    n = a.amount === "max" ? have - fee : micro(a.amount);
    if (n <= 0n) throw new Error("Type an amount above zero.");
    if (n + fee > have) throw new Error("That is more than you have, including the fee of 0.001.");
  } else if (a.do === "unstake") n = BigInt(view.earn?.stakes.find((x) => x.id === a.position)?.amount ?? "0");
  else if (a.do === "withdraw") n = BigInt(view.earn?.leaving.find((x) => x.id === a.position)?.amount ?? "0");
  else if (a.do === "safestart") n = BigInt(view.pocket?.first ?? "0");
  else if (a.do === "claim") n = BigInt(view.locks.find((x) => x.id === a.id)?.amount ?? "0");
  const draft = crypto.randomUUID();
  drafts.set(draft, pay({ kind: kinds[a.do], amount: String(n), other: a.do === "send" ? to : "", state: "pending", height: null, jointUntilMs: a.do === "safemove" && a.step === "agree" ? now + 1440 * min : null }));
  effects.set(draft, () => act(a, n));
  const out = "amount" in a || a.do === "safestart" ? n + fee : fee;
  return { draft, notices: a.do === "send" ? notices(n, to, Date.now()) : [], amount: String(n), total: String(out), left: String(have - out), says: a.do === "arm" ? { ...words(TITLE.arm, to, n, fee, have - out), warnings: ARMED_SAYS }   : words(TITLE[a.do], to, n, fee, have - out) };
};
const open = (): null => { view.wallet.state = "open"; push(); return null; };

const joined = (): null => { view.networkNumber = NUMBER; view.node.phase = "synced"; view.node.message = null; push(); return null; };
const square = (): { size: number; dark: string } => {
    let dark = "", seed = 7;
    for (let y = 0; y < 41; y++) for (let x = 0; x < 41; x++) {
      const f = (cx: number, cy: number): boolean | null => {
        const d = Math.max(Math.abs(x - cx), Math.abs(y - cy)); return d <= 4 ? d !== 2 && d !== 4 : null; };
      const fixed = f(3, 3) ?? f(37, 3) ?? f(3, 37);
      seed = (seed * 1103515245 + 12345) & 0x7fffffff;
      if (fixed ?? ((seed >> 16) & 1) === 1) dark += `M${x} ${y}h1v1h-1z`;
    }
    return { size: 41, dark };
};
const step = (text: string): OfflineStep => {
  const base = { amount: "20000000", with: OTHER, digits: "481 906", claimBeforeMs: now + 180 * min, warned: false, reply: [] };
  if (text.includes("request")) return { ...base, step: "joined", reply: [{ text: "bhrn1hello", ...square() }] };
  if (text.includes("offer")) return { ...base, step: "offered" };
  if (text.includes("copy")) return { ...base, step: "offered", warned: true };
  if (text.includes("answer")) return { ...base, step: "accepted" };
  if (text.includes("money")) return { ...base, step: "received", reply: [{ text: "bhrn1receipt", ...square() }] };
  if (text.includes("receipt")) return { ...base, step: "delivered" };
  throw new Error("This is not a message for this payment. Copy all of it and try again.");
};
if (all && state === "synced" && q.get("steps") !== "0") run();
const CODE: CodeView = { id: "c0".repeat(32), name: "Escrow", bytes: 1840, promises: ["paid(seller) == old(value(money))"], canChange: false,
  create: { name: "create", needs: [["buyer", "Key"], ["seller", "Key"], ["until", "Time"], ["money", "Coin<BHRAM>"]], fee: "5200" },
  actions: [{ name: "release", needs: [], fee: "2100" }, { name: "refund", needs: [], fee: "2100" }], openAssets: [], publishFee: "184000" };
/** Older than what the view holds. */
const OLD: Payment[] = q.get("pays") ? Array.from({ length: 14 }, (_, i) => pay({ kind: i % 3 === 2 ? "received" : "sent", other: i % 2 ? OTHER : SHOP, amount: String((i * 7 + 3) * 1_250_000), timeMs: now - (12 + i * 5) * day, height: 40_000 - i * 1300 })) : [];
const commands: { [K in keyof Commands]: (a: Commands[K]["args"]) => Commands[K]["result"] } = {
  view: () => view, settings: () => settings,
  settings_save: (a) => {
    settings = { ...settings, ...a.change };
    view.node.visitors = settings.visitors;
    view.node.hiddenAddresses = settings.visitors.includes("tor") ? [["tor", `${"k7q2".repeat(14)}.onion`]] : [];
    push();
    return settings;
  },
  wallet_words: () => ({ words: WORDS, ask: [3, 11, 19] }),
  wallet_check: (a) => {
    [3, 11, 19].forEach((i, n) => {
      if (a.answers[n]?.trim().toLowerCase() !== WORDS[i]) throw new Error(`Word ${i + 1} does not match. Look at your paper again.`);
    });
    return null;
  },
  wallet_create: (a) => { if (a.password.length < 8) throw new Error("The password must have at least 8 characters."); view.wallet.state = "open"; return null; },
  wallet_cancel: () => null, wallet_restore: open, wallet_join: open,
  wallet_unlock: (a) => { if (a.password !== "correct horse") throw new Error("That password is not right."); return open(); },
  wallet_lock: () => { view.wallet.state = "locked"; return null; },
  wallet_reveal: () => WORDS, wallet_password: () => null,
  wallet_split: (a) => Array.from({ length: a.total }, (_, i) => `${WORDS.slice(i, i + 20).join(" ")}`),
  wallet_backup: () => "/tmp/x", wallet_import: () => { open(); return true; },
  recovery_prepare: (a) => {
    if (a.words.trim().split(/\s+/).length !== 24) throw new Error("There must be 24 words.");
    const draft = crypto.randomUUID();
    drafts.set(draft, pay({ kind: "recovery", amount: "0", state: "pending", height: null }));
    return { draft, amount: "0", total: "0", left: view.balance?.spendable ?? "0", notices: [], says: words("Recover a wallet", OTHER, 0n, 1000n, 0n) };
  },
  prepare: (a) => prepare(a.act), confirm: (a) => track(drafts.get(a.draft) as Payment, effects.get(a.draft)),
  joint_text: () => ({ text: "BHRAM-JOINT:MZXW6YTBOI", parts: [{ size: 3, dark: "M0 0h1v1h-1z" }, { size: 3, dark: "M1 1h1v1h-1z" }], sent: null }),
  joint_look: (a) => {
    if (!a.text.startsWith("BHRAM-JOINT:")) throw new Error("The transaction is damaged; copy all of it again.");
    return { says: words("Move a vault with both keys", SHOP, 18_400_000_000n, 2100n, 0n), complete: false, wanted: true, expired: false, refused: null };
  },
  joint_sign: (a) => ({ text: a.text, parts: [], sent: pay({ kind: "contract", state: "pending", other: "", height: null }) }),
  lock_vote: (a) => {
    if (a.atMs !== 0 && a.word !== "LOCK") throw new Error("Type LOCK in capital letters if you mean it.");
    if (view.validator) view.validator.lockVote = a.atMs;
    push(); return null;
  },
  validator_key: () => { if (view.validator) view.validator.here = true; push(); return null; },
  offline_invite: () => ({ text: "bhrn1request", ...square() }),
  offline_message: (a) => step(a.text),
  offline_answer: () => ({ text: "bhrn1answer", ...square() }),
  offline_give: () => ({ text: "bhrn1money", size: 0, dark: "" }),
  offline_stop: () => null,
  receive_code: (a) => {
    if (a.amount.trim()) micro(a.amount);
    const { size, dark } = square();
    return { uri: `bhram:${ADDRESS}`, size, dark };
  },
  history: (a) => {
    const from = a.before === null ? 0 : OLD.findIndex((p) => p.id === a.before) + 1;
    return { items: OLD.slice(from, from + 8), more: from + 8 < OLD.length };
  },
  faucet: () => track(pay({ kind: "faucet", amount: "100000000", other: "", state: "pending" })),
  live_steps: (a) => steps.get(a.payment) ?? [], live_pulse: () => network,
  island_look: () => ({ ...ISLAND, approved: false }), island_approve: () => null, island_key: () => KEYS[2] as string, island_admit: () => "approval",
  island_sell: () => ({ digits: "481 906", request: { text: "bhram-island-ask:AAAA", ...square() } }), island_pay: () => ({ text: "bhram-island:BBBB", ...square() }), island_meet: () => ({ text: "bhram-island:CCCC", size: 0, dark: "" }),
  island_round: () => ({ seats: ISLAND.seats.slice(3), message: { text: "bhram-island:DDDD", ...square() } }), island_accept: () => null,
  island_message: (a) => a.text.startsWith("bhram-island-ask:") ? { step: "asked", amount: "12500000", to: SHOP, digits: "481 906", sale: null, reply: null } : a.text.startsWith("bhram-island:") ? { step: "sale", amount: SALE.amount, to: null, digits: null, sale: { ...SALE, state: "final", votes: 5 }, reply: null } : (() => { throw new Error("This is not a message for this payment. Copy all of it and try again."); })(),
  program_look: (a) => { const p = view.programs.find((x) => x.id === a.number.trim()); if (!p) throw new Error("That is not a contract number. One has 64 letters and digits."); return p; },
  code_look: () => CODE, code_open: () => CODE,
  node_help: (a) => { view.node.helping = a.on; push(); return null; },
  watch: (a) => { if (!a.address.startsWith("bhr1")) throw new Error("This is not a BHRAM address. One starts with bhr1. Check for a missing or wrong letter."); return null; },
  node_retry: () => null, network_look: (a) => { if (a.invitation !== null && !a.invitation.startsWith("bhram-join:")) throw new Error("This is not an invitation for this version of BHRAM. Copy all of it and try again."); return { number: NUMBER, official: null, beganMs: now - 9 * 1440 * min, founders: 1, invitation: a.invitation ?? "bhram-join:FILE.X" }; }, words_shown: () => null, wallet_switch: () => null,
  network_start: () => joined(),
  network_join: (a) => { if (!a.invitation.startsWith("bhram-join:")) throw new Error("This is not an invitation for this version of BHRAM. Copy all of it and try again."); return joined(); },
  network_invite: () => "bhram-join:AAAA.BBBB", network_invite_save: () => "/tmp/x", open_data_dir: () => null, touch: () => null,
  update_check: () => ({ configured: true, key: "RWRMOCKKEY", available: q.get("newer") ? "0.3.0" : null, notes: q.get("newer") ? NOTES : null, installing: false }), update_install: () => null,
  wait_start: (a) => {
    const p = drafts.get(a.draft) as Payment, t = Date.now(), day = BigInt(p.amount) > 50_000_000n;
    view.pocket?.waits.push({ id: a.draft, to: p.other, amount: p.amount, why: day ? "over_pocket" : "stranger", sinceMs: t, untilMs: t + (day ? 1440 : 30) * min, over: false });
    push(); return null;
  },
  wait_stop: (a) => { if (view.pocket) view.pocket.waits = view.pocket.waits.filter((w) => w.id !== a.id); push(); return null; },
  wait_send: (a) => { const w = view.pocket?.waits.find((x) => x.id === a.id); if (!w) throw new Error("This payment was stopped."); return { ...prepare({ do: "send", to: w.to, amount: String(Number(w.amount) / 1e6) }), notices: [] }; },
  pocket_set: (a) => {
    const p = view.pocket;
    if (!p) return null;
    const to = { limit: String(micro(a.limit)), large: String(micro(a.large)), waitMs: a.waitMs }, looser = BigInt(to.limit) > BigInt(p.rules.limit) || BigInt(to.large) > BigInt(p.rules.large) || to.waitMs < p.rules.waitMs;
    const same = to.limit === p.rules.limit && p.next === null, set = (): void => { if (looser) p.next = { ...to, fromMs: Date.now() + day }; else { p.rules = to; p.next = null; } push(); };
    if (!p.vault || same) { set(); return null; }
    const d = prepare({ do: "heirmove", vault: "", step: "alive" });
    effects.set(d.draft, set);
    return { ...d, says: { title: "Change your pocket", lines: [{ label: "Can leave in 24 hours at once", value: `${a.limit} BHRAM`, kind: "amount" }, { label: "Counts", value: looser ? "after 24 hours; you can put it back until then" : "at once", kind: "text" }], warnings: [] } };
  },
  safe_words: () => ({ words: [...WORDS].reverse(), ask: [3, 11, 19] }),
  safe_words_check: (a) => {
    [3, 11, 19].forEach((i, n) => { if (a.answers[n]?.trim().toLowerCase() !== [...WORDS].reverse()[i]) throw new Error("One of these words does not match. Look at your paper again."); });
    return OTHER;
  },
  safe_follow: (a) => { if (!a.address.startsWith("bhrv1")) throw new Error("This is not the address of a vault. One starts with bhrv1."); view.safes.push(asHeir({ ...vault("quiet", true), id: "5c".repeat(32), owner: SHOP, heir: heir("mine", now) })); push(); return null; },
  armed_ask: (a) => ({ title: "Pay from locked money", lines: [{ label: "Price", value: `${Number(micro(a.price)) / 1e6} BHRAM`, kind: "amount" }, { label: "To", value: OTHER, kind: "address" }], warnings: ["You can sign one price only."] }),
  armed_promise: (a) => {
    const x = view.armed.find((y) => y.id === a.id);
    if (x) Object.assign(x, { state: "promised", price: String(micro(a.price)), can: ["show"] });
    push(); return { text: "BHRAM-ARMED:AAAA", ...square() };
  },
  armed_show: () => ({ text: "BHRAM-ARMED:AAAA", ...square() }),
  armed_check: (a) => {
    if (!a.text.startsWith("BHRAM-ARMED:")) throw new Error("This is not a payment for this shop. Ask the customer to show it again.");
    const x = view.armed.find((y) => y.id === a.id), n = String(micro(a.price));
    if (x) Object.assign(x, { state: "promised", price: n, can: [] });
    push(); return { title: "Paid", lines: [{ label: "The customer showed", value: `${Number(n) / 1e6} BHRAM`, kind: "amount" }], warnings: ["It is yours only when it is collected."] };
  },
  rules_vote: (a) => {
    if (a.password !== "correct horse") throw new Error("That password is not right.");
    for (const c of view.rules?.changes ?? []) c.mine = a.change === "" ? "none" : c.id === a.change ? (a.ready ? "ready" : "wants") : c.mine;
    if (view.rules) view.rules.againMs = Date.now() + 300 * min;
    push(); return null;
  },
};
window.__TAURI__ = {
  core: { invoke: async (cmd, args) => {
    await new Promise((r) => setTimeout(r, 40));
    return structuredClone((commands[cmd as keyof Commands] as (a: unknown) => unknown)(args ?? {}));
  } },
  event: { listen: async (n, fn) => { if (n === "view") listeners.push(fn); else heard.push([n, fn]); return () => { const i = heard.findIndex(([, f]) => f === fn); if (i >= 0) heard.splice(i, 1); }; } },
};
