// The site describes the finished product (docs/CHECKLIST.md, "Website rule").
// So the public build stops until every row there is `checked`, the network
// is open and there is something to download.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { parseRelease } from "../src/site/release.ts";

export function openRows(checklist: string): string[] {
  const rows = [...checklist.matchAll(/^\|\s*(\d+)\s*\|([^|]+)\|[^|]*\|\s*([^|]*?)\s*\|/gm)];
  if (rows.length === 0) throw new Error("the checklist has no rows");
  return rows.filter((r) => r[3] !== "checked").map((r) => `${r[1]} ${r[2]!.trim()} (${r[3] || "no status"})`);
}
if (import.meta.main) {
  const at = (f: string): string => readFileSync(resolve(import.meta.dirname, "..", f), "utf8");
  const open = openRows(at("../../docs/CHECKLIST.md")), r = parseRelease(JSON.parse(at("release.json")));
  if (!r.network.open) open.push("release.json: the network is not open");
  if (r.files.length === 0) open.push("release.json: no downloads");
  if (open.length) { console.error(`Not published. ${open.length} things the site says are not checked yet:\n${open.join("\n")}`); process.exit(1); }
}
