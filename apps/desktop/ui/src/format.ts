// Turning values into words. Display only: no sums, no decisions.
import type { LockView, NodeView, Payment } from "./api.ts";

const DECIMALS = 6;

/** "12345678" micro -> { whole: "12", part: "345678" } without trailing zeros. */
export function split(micro: string): { whole: string; part: string } {
  if (!/^\d+$/.test(micro)) return { whole: "—", part: "" };
  const s = micro.replace(/^0+(?=\d)/, "").padStart(DECIMALS + 1, "0");
  const whole = s.slice(0, -DECIMALS).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return { whole, part: s.slice(-DECIMALS).replace(/0+$/, "") };
}

export function amount(micro: string): string {
  const { whole, part } = split(micro);
  return part ? `${whole}.${part}` : whole;
}

/** First and last characters: enough to recognise, never enough to trust. */
export function short(address: string): string {
  return address.length > 22 ? `${address.slice(0, 11)}…${address.slice(-7)}` : address;
}

/** Groups of four, so an address can be read aloud and compared. */
export function groups(address: string): string[] {
  return address.match(/.{1,4}/g) ?? [];
}

const time = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const day = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const year = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });

export function when(ms: number | null, now = Date.now()): string {
  if (ms === null) return "";
  const d = new Date(ms), n = new Date(now);
  const midnight = new Date(n.getFullYear(), n.getMonth(), n.getDate()).getTime();
  if (ms >= midnight) return `Today, ${time.format(d)}`;
  if (ms >= midnight - 86_400_000) return `Yesterday, ${time.format(d)}`;
  return d.getFullYear() === n.getFullYear() ? day.format(d) : year.format(d);
}

export function fullDate(ms: number): string {
  return `${year.format(new Date(ms))}, ${time.format(new Date(ms))}`;
}

export function bytes(n: number | null): string {
  if (n === null) return "—";
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let v = n, i = 0;
  while (v >= 1000 && i < units.length - 1) { v /= 1000; i++; }
  return `${i === 0 || v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

export const count = (n: number): string => n.toLocaleString("en-US");
export const people = (n: number): string => (n === 1 ? "1 computer" : `${count(n)} computers`);

/** 0..1 of the history held, or null when nobody can tell us the end. */
export function progress(n: NodeView): number | null {
  if (n.phase === "synced" || n.phase === "stalled") return 1;
  if (n.target === null || n.target <= 0) return null;
  return Math.min(1, n.height / n.target);
}

/** One line about the node, true in every state. */
export function nodeLine(n: NodeView): string {
  switch (n.phase) {
    case "off": return "Not running";
    case "starting": return "Starting";
    case "looking": return n.message ?? "Looking for other computers";
    case "alone": return n.message ?? "Not connected to anyone";
    case "nonet": return "No network chosen";
    case "failed": return "Stopped";
    case "syncing": {
      const p = progress(n);
      // Never round up to 100: only "synced" may claim to be complete.
      return p === null ? "Catching up" : `Catching up, ${Math.min(99, Math.floor(p * 100))}%`;
    }
    case "stalled": return "Waiting for validators";
    case "synced": return n.remote ? "Up to date, through another node" : `Up to date, ${people(n.peers)}`;
  }
}

export function paymentTitle(p: Payment): string {
  const pending = p.state === "pending" || p.state === "draft";
  switch (p.kind) {
    case "sent": return p.state === "refused" ? "Not sent" : pending ? "Sending" : "Sent";
    case "received": return pending ? "Arriving" : "Received";
    case "faucet": return pending ? "First coins on the way" : "First coins";
    case "staked": return pending ? "Staking" : "Staked";
    case "unstaked": return pending ? "Unstaking" : "Unstaked";
    case "bonded": return pending ? "Posting bond" : "Bond posted";
    case "unbonded": return pending ? "Taking bond back" : "Bond returning";
    case "withdrawn": return "Returned to balance";
    case "reward": return "Reward";
    case "payout": return "Paid to you";
    case "locked": return pending ? "Locking" : "Locked payment";
    case "hidden": return pending ? "Making private" : "Made private";
    case "senthidden": return p.state === "refused" ? "Not sent" : pending ? "Sending privately" : "Sent privately";
    case "gothidden": return "Received privately";
    case "recovery": return pending ? "Starting a recovery" : "Recovery started";
    case "recoverystopped": return pending ? "Stopping a recovery" : "Recovery stopped";
    case "collected": return pending ? "Bringing coins here" : "Coins brought here";
    case "revealed": return pending ? "Making public" : "Made public";
    case "deposit": return pending ? "Paying into deposit" : "Offline deposit";
    case "note": return pending ? "Preparing a note" : "Offline note";
    case "published": return pending ? "Publishing a contract" : "Contract published";
    case "contract": return p.state === "refused" ? "Contract refused" : pending ? "Asking a contract" : "Contract";
    case "asset": return p.state === "refused" ? "Not sent" : pending ? "Sending an asset" : "Asset sent";
    case "zone": return pending ? "On its way in a zone" : "Zone";
    case "island": return pending ? "Asking the network about an island" : "Island";
    case "other": return "Payment";
  }
}

export const incoming = (p: Payment): boolean =>
  p.kind === "received" || p.kind === "faucet" || p.kind === "reward" || p.kind === "payout" || p.kind === "withdrawn" || p.kind === "gothidden" || p.kind === "collected";

/** "3 days", "20 hours", "4 minutes": one unit is enough. */
export function span(ms: number): string {
  const say = (n: number, unit: string): string => `${count(n)} ${unit}${n === 1 ? "" : "s"}`;
  const min = Math.max(1, Math.round(ms / 60_000));
  if (min < 90) return say(min, "minute");
  if (min < 48 * 60) return say(Math.round(min / 60), "hour");
  return say(Math.round(min / 1440), "day");
}

export function lockLine(l: LockView): string {
  const at = l.atMs === null ? "" : fullDate(l.atMs);
  switch (l.template) {
    case "timelock": return l.claimable ? "The date has passed" : `Can be spent from ${at}`;
    case "hashlock": return l.refund ? (l.claimable ? "Was not claimed; you can take it back" : `Comes back to you if not claimed by ${at}`)
      : `Yours with the secret, until ${at}`;
    case "multi_key": return `Needs ${l.needed} of ${l.members} approvals`;
    case "allowance": return l.now === "0" ? `Next amount from ${at}` : `${amount(l.now)} can be taken now`;
  }
}
