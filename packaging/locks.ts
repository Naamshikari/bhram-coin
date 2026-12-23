// Are the lock files right, and is anything in them known to be weak?
//   node packaging/locks.ts           every Cargo.lock fits its Cargo.toml (seconds)
//   node packaging/locks.ts --audit   and no weakness in what they name
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));

/** A weakness that is in a lock file and that our programs never reach. It
 * holds for these versions only: with any other, somebody has to read again. */
export interface Known { id: string; lock: string; name: string; version: string; through: string[]; why: string }
const ROUTE = "crates/bhram-privnet/Cargo.lock", PHONE = "apps/phone/core/Cargo.lock";
const MARVIN = "Marvin measures the use of a private RSA key. A Tor client and an onion service have none: they check the RSA signatures of relays, with public keys. The one place in Arti that signs with RSA (tor-cert, encode_and_sign) is for relays. Newest Arti, 0.49.0, asks for rsa 0.9";
const TOR = ["ssh-key-fork-arti 0.6.7", "tor-key-forge 0.49.0", "tor-llcrypto 0.49.0"];
export const KNOWN: Known[] = [
  { id: "RUSTSEC-2023-0071", lock: ROUTE, name: "rsa", version: "0.9.10", through: TOR, why: MARVIN },
  { id: "RUSTSEC-2023-0071", lock: PHONE, name: "rsa", version: "0.9.10", through: TOR, why: MARVIN },
  { id: "RUSTSEC-2026-0620", lock: ROUTE, name: "curve25519-dalek", version: "4.1.3", through: ["cosmwasm-crypto 2.3.7", "ed25519-zebra 4.0.3", "snow 0.9.7"],
    why: "The faulty AVX-512 path of version 4 is compiled only by a nightly compiler; build.rs of bhram-privnet refuses one. Signatures and votes of BHRAM use 5.1.0, which is repaired. Newest Nym, 4.0.0, asks for snow 0.9" },
  { id: "RUSTSEC-2026-0387", lock: ROUTE, name: "crypto-bigint", version: "0.5.5", through: ["elliptic-curve 0.13.8"],
    why: "Matters where a secret number is computed with. Here that is the signature of a Nyx wallet, made from its words, to buy bandwidth (nym_sdk::bandwidth); bhram-route has no such wallet and never calls it. The rest checks signatures of others. Newest Nym, 4.0.0, asks for k256 0.13" },
  { id: "RUSTSEC-2026-0387", lock: PHONE, name: "crypto-bigint", version: "0.5.5", through: ["elliptic-curve 0.13.8"],
    why: "Only Arti's reader of SSH key files brings it, for keys on the curves P-256, P-384 and P-521. Arti makes and keeps no such key: tor-key-forge refuses to use one" },
];

interface Finding { id: string; name: string; version: string; kind: string }
/** What `cargo audit --json` found that has to be dealt with, and what it only notes. */
export function findings(json: string): { bad: Finding[]; notes: Finding[] } {
  interface Entry { advisory: { id: string } | null; package: { name: string; version: string } }
  const a = JSON.parse(json) as { vulnerabilities: { list: Entry[] }; warnings: Record<string, Entry[]> };
  const of = (kind: string, e: Entry[]): Finding[] => e.map((x) => ({ id: x.advisory?.id ?? kind, name: x.package.name, version: x.package.version, kind }));
  const other = Object.entries(a.warnings).flatMap(([k, e]) => of(k, e));
  return { bad: [...of("vulnerable", a.vulnerabilities.list), ...other.filter((x) => x.kind !== "unmaintained")], notes: other.filter((x) => x.kind === "unmaintained") };
}

/** Who asks for one version of a package, as "name version". */
export function askers(lock: string, name: string, version: string): string[] {
  const all = lock.split("[[package]]").slice(1).map((p) => ({
    id: `${/^name = "(.+)"$/m.exec(p)?.[1]} ${/^version = "(.+)"$/m.exec(p)?.[1]}`,
    deps: [...(/^dependencies = \[([\s\S]*?)^\]/m.exec(p)?.[1] ?? "").matchAll(/"([^"]+)"/g)].map((m) => m[1] as string),
  }));
  const alone = all.filter((p) => p.id.startsWith(`${name} `)).length === 1;
  return all.filter((p) => p.deps.some((d) => { const [n, v] = d.split(" "); return n === name && (v === version || (alone && !v)); })).map((p) => p.id).sort();
}

/** What is wrong with one lock file, in words; nothing if all is well. */
export function judge(path: string, lock: string, bad: Finding[], known: Known[] = KNOWN): string[] {
  const out: string[] = [];
  const mine = known.filter((k) => k.lock === path);
  for (const b of bad)
    if (!mine.some((k) => k.id === b.id && k.name === b.name && k.version === b.version)) out.push(`${b.name} ${b.version}: ${b.id} (${b.kind})`);
  for (const k of mine) {
    if (!bad.some((b) => b.id === k.id && b.name === k.name && b.version === k.version)) { out.push(`${k.name} ${k.version}: ${k.id} is no longer found; take it out of KNOWN`); continue; }
    // Whoever asks for it newly may use it in another way.
    for (const a of askers(lock, k.name, k.version)) if (!k.through.includes(a)) out.push(`${k.name} ${k.version}: ${a} uses it now; read whether ${k.id} is reached`);
  }
  return out;
}

function main(): void {
  const git = execFileSync("git", ["ls-files", "--", "Cargo.lock", "**/Cargo.lock"], { cwd: root, encoding: "utf8" });
  const locks = [...new Set(git.split("\n").filter(Boolean))];
  if (!locks.length) throw new Error("no lock file found");
  let wrong = 0;
  for (const l of locks) {
    const r = spawnSync("cargo", ["metadata", "--locked", "--format-version", "1", "--manifest-path", l.replace(/lock$/, "toml")], { cwd: root, encoding: "utf8", maxBuffer: 1 << 30 });
    if (r.status !== 0) { wrong++; console.error(`${l} does not fit its Cargo.toml:\n${(r.stderr || String(r.error)).trim()}`); } else console.log(`ok  ${l} fits`);
  }
  if (process.argv.includes("--audit")) for (const l of locks) {
    const r = spawnSync("cargo", ["audit", "--json", "-f", l], { cwd: root, encoding: "utf8", maxBuffer: 1 << 30 });
    if (!r.stdout?.trim().startsWith("{")) throw new Error(`cargo audit gave no answer for ${l}: ${r.stderr || r.error}`);
    const { bad, notes } = findings(r.stdout), text = readFileSync(join(root, l), "utf8"), faults = judge(l, text, bad);
    for (const n of notes) console.log(`note  ${l}: ${n.name} ${n.version} has no maintainer (${n.id})`);
    for (const k of KNOWN.filter((x) => x.lock === l)) console.log(`known ${l}: ${k.name} ${k.version}, ${k.id}. ${k.why}.`);
    for (const f of faults) { wrong++; console.error(`WEAK  ${l}: ${f}`); }
    if (!faults.length) console.log(`ok  ${l}: no weakness that is reached`);
  }
  if (wrong) process.exit(1);
}
if (process.argv[1] === fileURLToPath(import.meta.url)) main();
