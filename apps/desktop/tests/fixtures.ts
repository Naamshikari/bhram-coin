// MADE UP. Values for the tests and pictures of parts that are not joined to
// the app yet. ui/src/mock.ts takes them with ?new=1; the app itself never
// contains this file (tests/contract.test.ts builds it and looks).
import type { DutyView, SafeView, StopView, View } from "../ui/src/api.ts";
import type { ArmedView, Coming, HeirView, Notice, RuleChange } from "../ui/src/coming.ts";
import type { Step } from "../ui/src/live.ts";

export const MARK = "made-up-fixture";
const MIN = 60_000, DAY = 1440 * MIN;
export const STRANGER = "bhr1n3wpa7ee5x0qk2vz8l4sjy6mr9tcfgh2ud5kwx3q7ze0v4pt8sjn6hly2ra";
export const HEIR = "bhr1h3e7rk9q2mx5z0vw8n4slt6cyjf2apgdu7qkw3zx5e0r9hv4mt8n2sly6jc";

type Now = NonNullable<Coming["View"]["pocket"]>;
export function pocket(kind: string, now: number): Now {
  const rules = { limit: "50000000", large: "10000000", waitMs: 30 * MIN };
  return { rules, next: kind === "raise" ? { ...rules, limit: "900000000", fromMs: now + 20 * 60 * MIN } : null, left: "31500000", reach: "46500000", offline: "15000000",
    spare: kind === "spare" ? "120000000" : null,
    waits: kind === "over" ? [{ id: "w1", to: STRANGER, amount: "40000000", why: "stranger", sinceMs: now - 31 * MIN, untilMs: now - MIN, over: true }] : [] };
}
/** What the wallet says before a payment, by amount: small, large, too much. */
export function notices(amount: bigint, to: string, now: number): Notice[] {
  if (to !== STRANGER) return [];
  if (amount > 50_000_000n) return [{ code: "over_pocket", level: "wait", text: "This is more than your pocket of 50 BHRAM for 24 hours. It waits 24 hours, and you can stop it until then.", untilMs: now + DAY }];
  if (amount > 10_000_000n) return [{ code: "stranger", level: "wait", text: "You have never paid this address before. A first payment this large waits 30 minutes, and you can stop it until then. If somebody is on the phone telling you to hurry, hang up.", untilMs: now + 30 * MIN },
    { code: "looks_alike", level: "confirm", text: "This address looks like one which you have paid, but it is another one.", untilMs: null }];
  return [{ code: "new_payee", level: "info", text: "You have never paid this address before.", untilMs: null }];
}

export function heir(kind: string, now: number): HeirView {
  const seenMs = now - 40 * DAY, base: HeirView = { address: HEIR, mine: false, seenMs, asksFromMs: seenMs + 365 * DAY, readyMs: null, can: ["name", "alive"] };
  switch (kind) {
    case "none": return { ...base, address: "", can: ["name"] };
    case "asked": return { ...base, seenMs: now - 370 * DAY, asksFromMs: now - 5 * DAY, readyMs: now + 25 * DAY };
    case "mine": return { ...base, mine: true, seenMs: now - 370 * DAY, asksFromMs: now - 5 * DAY, can: ["inherit"] };
    default: return base;
  }
}
export const asHeir = (s: SafeView): SafeView => ({ ...s, isOwner: false, isRecovery: false, can: [] });

const change = (now: number, c: Partial<RuleChange>): RuleChange => ({ id: "a7".repeat(32), repair: false, text: "Contracts may hold up to 64 kinds of coins.\nNothing else changes.", parts: [{ part: "contracts", from: 1, to: 2, open: true }],
  publishedMs: now - 9 * DAY, wants: "3000000000", ready: "1000000000", all: "7000000000", sinceMs: null, supportMs: 14 * DAY, noticeMs: 90 * DAY, fromMs: null, known: true, mine: "none", ...c });
export function rules(kind: string, now: number): NonNullable<Coming["View"]["rules"]> {
  return { traps: { parts: ["private", "offline", "contracts", "island"], prize: "2150000000" }, voter: kind !== "watch", againMs: null,
    trial: kind === "trial" ? { change: "b8".repeat(32), endsMs: now + 21 * DAY } : null,
    changes: kind === "unknown" ? [change(now, { known: false, wants: "5600000000", ready: "4000000000", sinceMs: now - 20 * DAY, fromMs: now + 84 * DAY })]
      : kind === "repair" ? [change(now, { repair: true, text: null, parts: [{ part: "private", from: 2, to: 3, open: true }], wants: "5600000000", sinceMs: now - DAY, supportMs: 3 * DAY, noticeMs: 14 * DAY })]
        : kind === "trial" ? [] : [change(now, {})] };
}
export const trapped = (height: number): StopView => ({ part: "private", why: "trap", height, room: "812000000" });
export const duty = (kind: string, now: number): DutyView => ({ asked: 1, answered: 1, able: 0,
  pieces: { columns: 8, needed: 1144, held: 1144, bytes: 93_000_000, earned: "3250000", check: kind === "wrong" ? "wrong" : "done", unpaidUntilMs: kind === "wrong" ? now + 2 * DAY : null } });

/** docs/SLIPS.md 7.5. In the app they come from the wallet. */
export const ARMED_SAYS = ["Everyone can see this: who pays, which shop, how much you lock, what you spend, and when. For a private payment, pay the normal way.",
  "Until the shop finishes or the time runs out, you cannot use this money for anything else."];
export function armed(kind: string, now: number): ArmedView[] {
  const a: ArmedView = { id: "3c".repeat(32), role: "payer", other: STRANGER, amount: "50000000", grain: "10000", endMs: now + 120 * MIN, takeUntilMs: now + 60 * MIN, state: "ready", price: null, forgotten: false, can: ["pay"] };
  switch (kind) {
    case "shop": return [{ ...a, role: "shop", can: ["take", "release"] }];
    case "late": return [{ ...a, role: "shop", endMs: now + 40 * MIN, takeUntilMs: now - 20 * MIN, can: ["release"] }];
    case "forgotten": return [{ ...a, forgotten: true, can: [] }];
    case "over": return [{ ...a, endMs: now - MIN, takeUntilMs: now - 61 * MIN, state: "over", can: ["back"] }];
    default: return [a];
  }
}

/** One payment by the new vote: seven members, five are enough, one is silent
 * and one comes after the end. */
const WHO = ["3fcd9362", "7f7fa7d6", "2487b338", "60eff892", "28ecaced", "33653fdd", "5d01e63c"];
const vote = (ms: number, n: number): Step => ({ ms, what: "vote", who: WHO[n] as string, weight: 1, mine: n === 0 });
export const SLIP: Step[] = [
  { ms: 0, what: "signed" }, { ms: 20, what: "slip", members: WHO.map((who) => ({ who, weight: 1 })), needed: 5 },
  vote(90, 0), vote(240, 3), vote(310, 1), vote(420, 6), vote(640, 4),
  { ms: 640, what: "passed", weight: 5, needed: 5, total: 7 }, { ms: 660, what: "final", tookMs: 660 }, vote(900, 2),
];

export const NOTES = "Contracts may hold more kinds of coins.\nFixes the text size on small windows.";
/** Everything of the new parts at once, by the address of the picture. */
export function add(v: View, q: URLSearchParams, now: number): void {
  document.documentElement.dataset["values"] = MARK;
  Object.assign(v.ready, { pocket: true, rules: true, pieces: true, slips: true, armed: true });
  v.armed = armed(q.get("armed") ?? "", now);
  v.pocket = pocket(q.get("pocket") ?? "", now);
  v.rules = rules(q.get("rule") ?? "", now);
  v.duty = duty(q.get("duty") ?? "", now);
  if (q.get("trap")) v.stops = [trapped(48_190)];
  const h = heir(q.get("heir") ?? "", now);
  v.safes = v.safes.map((s) => ({ ...(h.mine ? asHeir(s) : s), heir: h }));
}
