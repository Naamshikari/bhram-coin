// Values to words. Display only. Amounts are decimal strings of micro
// units (one coin = 1,000,000) and are never added up here.
export type Micro = string;
export const DECIMALS = 6;
export const isMicro = (v: unknown): v is Micro => typeof v === "string" && /^\d{1,20}$/.test(v);

/** Exact, never rounded. "1500000" -> "1.5" */
export function amount(micro: Micro | null): string {
  if (!isMicro(micro)) return "unknown";
  const s = micro.replace(/^0+(?=\d)/, "").padStart(DECIMALS + 1, "0");
  const whole = s.slice(0, -DECIMALS).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  const part = s.slice(-DECIMALS).replace(/0+$/, "");
  return part ? `${whole}.${part}` : whole;
}

export const short = (s: string, head = 11, tail = 7): string => (s.length > head + tail + 2 ? `${s.slice(0, head)}…${s.slice(-tail)}` : s);
export const groups = (s: string): string[] => s.match(/.{1,4}/g) ?? [];
export const count = (n: number): string => n.toLocaleString("en-US");
export const many = (n: number, one: string, more: string): string => `${count(n)} ${n === 1 ? one : more}`;

const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const day = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });
export function when(ms: number | null, now = Date.now()): string {
  if (ms === null) return "time unknown";
  const age = now - ms;
  if (age >= 0 && age < 60_000) return "just now";
  if (age >= 0 && age < 3_600_000) return `${many(Math.floor(age / 60_000), "minute", "minutes")} ago`;
  const d = new Date(ms), today = new Date(now).toDateString() === d.toDateString();
  return today ? `today, ${clock.format(d)}` : `${day.format(d)}, ${clock.format(d)}`;
}
/** Whole millions, for the 369 marks. Anything unknown lights nothing. */
export const millions = (micro: Micro | null): number => (isMicro(micro) ? Number(BigInt(micro) / 1_000_000_000_000n) : 0);
/** What an entry changed for one address, with its sign. */
export function change(received: Micro, spent: Micro): string {
  const d = BigInt(received) - BigInt(spent);
  return d === 0n ? "0" : `${d > 0n ? "+" : "−"}${amount(String(d < 0n ? -d : d))}`;
}
