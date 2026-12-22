// Only for previews (mock.ts); never part of the app.
// A real run of seven validators as seven programs on one computer, 22 Dec
// 2026, `bhram devnet --check`, seen from node 1: votes from its log, the
// first moments from asking all seven nodes about waiting payments. Times
// are milliseconds after the payment was first seen at any node; nothing is
// smoothed or reordered. Two of the seven signatures had not arrived when
// the block became final.
import type { Pulse, Step } from "./live.ts";

const V = { a: "3fcd9362", b: "7f7fa7d6", c: "2487b338", d: "60eff892", e: "28ecaced", f: "33653fdd", g: "5d01e63c" } as const;
const vote = (ms: number, who: string, stage: 1 | 2): Step => ({ ms, what: "vote", who, weight: 1, mine: who === V.a, stage });

export const PAYMENT: Step[] = [
  { ms: 0, what: "signed" },
  { ms: 33, what: "handed", peers: 6, quiet: false },
  { ms: 183, what: "open" },
  { ms: 864, what: "included", height: 2, round: 1, proposer: V.b, needed: 5, validators: Object.values(V).map((who) => ({ who, weight: 1 })) },
  vote(864, V.b, 1), vote(866, V.a, 1), vote(1149, V.c, 1), vote(1306, V.d, 1), vote(1307, V.e, 1),
  vote(1440, V.a, 2), vote(1516, V.f, 1), vote(1548, V.g, 1), vote(1549, V.b, 2), vote(1723, V.d, 2), vote(1724, V.c, 2), vote(1857, V.f, 2),
  { ms: 1857, what: "passed", weight: 5, needed: 5, total: 7 },
  { ms: 2147, what: "final", height: 2, tookMs: 2147 },
];

/** The same run, from the first connection on. */
export const NETWORK: Pulse[] = [
  { ms: 0, what: "joined", peer: "8e18cc5653" }, { ms: 234, what: "joined", peer: "29f3ef9de5" }, { ms: 234, what: "joined", peer: "c012161f03" },
  { ms: 235, what: "joined", peer: "da0a09542a" }, { ms: 235, what: "joined", peer: "2612da5a98" }, { ms: 267, what: "joined", peer: "fe5c44902f" },
  { ms: 6389, what: "block", height: 1, txs: 1, signers: [V.e, V.f, V.a, V.g, V.d], needed: 5, total: 7, tookMs: 2587 },
  { ms: 9102, what: "block", height: 2, txs: 1, signers: [V.c, V.f, V.a, V.d, V.b], needed: 5, total: 7, tookMs: 2152 },
  { ms: 14915, what: "block", height: 3, txs: 1, signers: [V.e, V.a, V.g, V.d, V.b], needed: 5, total: 7, tookMs: 4981 },
  { ms: 24936, what: "left", peer: "da0a09542a" }, { ms: 24936, what: "left", peer: "29f3ef9de5" }, { ms: 30698, what: "left", peer: "c012161f03" },
  { ms: 34251, what: "joined", peer: "c012161f03" },
  { ms: 59734, what: "block", height: 4, txs: 1, signers: [V.e, V.a, V.g, V.d, V.b], needed: 5, total: 7, tookMs: 33456 },
];
