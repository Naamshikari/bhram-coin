// What a person types, as BHRAM Script writes it: an address needs its sign,
// an amount its asset. Anything else is passed on as it is. The same rule and
// the same examples as the desktop app (src-tauri/src/desk_programs.rs,
// `write_value`). The core reads the result again and refuses what is wrong.

/** The number of BHRAM itself among the assets. */
export const NATIVE = "0".repeat(64);

/** `places`: for an asset its starter chose, its decimals, or null where they
 * are not known; undefined for a name the code fixes itself. */
export function writeValue(kind: string, typed: string, places: (asset: string) => number | null | undefined): string {
  const t = typed.trim();
  if (kind === "Key" && t.startsWith("bhr1")) return `@${t}`;
  const asset = /^(?:Coin|Amount)<(.+)>$/.exec(kind)?.[1];
  if (!asset || !/^\d[\d.,]*$/.test(t)) return t;
  // The same rule as for BHRAM: 1,250 means two different sums.
  if (/^[^,]*,[^]{3}$/.test(t)) return t;
  const n = t.replaceAll(",", "."), known = places(asset);
  if (known === undefined) return `${n} ${asset}`;
  const m = /^(\d+)(?:\.(\d+))?$/.exec(n);
  if (known === null || !m || (m[2]?.length ?? 0) > known) return n;
  return `amount<${asset}>(${(m[1]! + (m[2] ?? "").padEnd(known, "0")).replace(/^0+(?=\d)/, "")})`;
}
