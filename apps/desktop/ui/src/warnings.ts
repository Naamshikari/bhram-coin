// What a person has to act on in time, on every screen: signs of the
// emergency lock, a validator's bond that is or will be too small, and the
// wait after a restore.
import type { LockWarning, ValidatorView, View } from "./api.ts";
import { amount, count, fullDate } from "./format.ts";

/** Everything received without internet has to reach the network before the
 * lock. The app claims by itself; it needs an open wallet and a connection. */
export function lockSign(v: View): string {
  const l = v.lockWarning;
  return !l ? "" : l.hearsay ? `The node you chose says: ${sign(l)} Nobody here could check that. Ask others before you do anything, and connect with your own node to be sure.` : `${sign(l)} ${advice(l)}`;
}
function sign(l: LockWarning): string {
  if (l.locksMs !== null) {
    return l.locksMs > Date.now() ? `The network's emergency lock begins on ${fullDate(l.locksMs)}.` : "The network's emergency lock is in force: only backup keys count.";
  }
  const first = l.asks[0];
  if (first) {
    const who = first.votes === 1 ? "A validator has" : `${count(first.votes)} validators have`;
    return `${who} voted for the network's emergency lock from ${fullDate(first.atMs)}.`;
  }
  return "Somebody has forged a test signature, so the network's emergency lock may come at any moment.";
}
function advice(l: LockWarning): string {
  if (l.locksMs !== null && l.locksMs <= Date.now()) return "Received offline and island payments that were not claimed before are lost.";
  const lost = "Received offline and island payments that are not claimed by then are lost.";
  if (!l.connected) return `${lost} Connect this computer to the internet now and leave it on.`;
  if (l.unclaimed === null) return `${lost} Unlock your wallet now, so that BHRAM can claim them.`;
  const own = l.deposit === "0" ? "" : ` Take your offline deposit of ${amount(l.deposit)} BHRAM back too: it cannot leave during the lock.`;
  if (l.unclaimed > 0) return `${lost} BHRAM is claiming ${l.unclaimed === 1 ? "one payment" : `${count(l.unclaimed)} payments`} now. Leave this computer on.${own}`;
  return `Nothing received here is waiting. Bring your phone online too if it holds such payments.${own}`;
}

/** How far each vote for the lock is. */
export function lockWeights(l: LockWarning | null): string[] {
  if (!l) return ["No validator has voted for the lock in this round."];
  if (l.locksMs !== null) return [`Decided: the lock begins on ${fullDate(l.locksMs)}. It cannot be taken back.`];
  const total = Number(l.total) || 1;
  return l.asks.map((a) => `From ${fullDate(a.atMs)}: ${a.votes === 1 ? "one validator" : `${count(a.votes)} validators`} with ${(Number(a.weight) / total * 100).toFixed(1)}% of the weight. More than 66.7% decide.`);
}

/** For the validator's own page: always, once it is known. */
export function bondLine(x: ValidatorView): string {
  const n = x.need;
  if (!n) return "";
  if (n.due === "now") {
    return `Your bond is ${amount(n.short)} BHRAM too small. ${n.countsUntilMs ? `It counts until ${fullDate(n.countsUntilMs)}; then` : "Until you add that,"} you have no vote and earn nothing.`;
  }
  if (n.nextMinimum === null || n.nextShort === "0") return "";
  const about = n.aboutMs === null ? "" : ` about ${fullDate(n.aboutMs)}`, first = n.earliestMs === null ? "" : `, not before ${fullDate(n.earliestMs)}`;
  return `The smallest bond rises to ${amount(n.nextMinimum)} BHRAM${about}${first}. Yours will then lack ${amount(n.nextShort)} BHRAM.`;
}
/** After a restore this wallet may not pay others for a day. */
export const restoredSign = (v: View): string => v.wallet.restored ?? "";

/** For every screen: only when it is time. */
export const bondSign = (v: View): string => (v.validator?.need?.due ? bondLine(v.validator) : "");
