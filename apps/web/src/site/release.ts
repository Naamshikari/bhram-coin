// The one place that says what can be downloaded and which nodes are
// public. Read at build time from release.json. Anything missing or
// malformed is shown as "not yet available", never guessed.

export type Platform = "windows" | "macos" | "linux";
export interface ReleaseFile { platform: Platform; name: string; url: string; bytes: number; sha256: string; what: string; signed: boolean }
export interface Release {
  version: string | null;
  date: string | null;
  source: string | null;
  network: { id: string; open: boolean; genesis: string | null; publicNodes: string[] };
  files: ReleaseFile[];
}

const PLATFORMS: { id: Platform; label: string; note: string }[] = [
  { id: "windows", label: "Windows", note: "Windows 10 and 11, 64-bit" },
  { id: "macos", label: "macOS", note: "Disk image (.dmg)" },
  { id: "linux", label: "Linux", note: "AppImage and .deb" },
];

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const httpsUrl = (v: unknown): v is string => typeof v === "string" && /^https:\/\/[^\s"'<>]+$/.test(v);

/** Strict read. Throws on a broken file so a bad release cannot be published. */
export function parseRelease(raw: unknown): Release {
  if (!isObject(raw)) throw new Error("release.json: not an object");
  const net = raw["network"];
  if (!isObject(net) || typeof net["id"] !== "string" || !/^[a-z0-9-]{3,40}$/.test(net["id"]) || typeof net["open"] !== "boolean" || !Array.isArray(net["publicNodes"]))
    throw new Error("release.json: network is not valid");
  const publicNodes = net["publicNodes"].map((n: unknown) => { if (!httpsUrl(n)) throw new Error("release.json: a public node must be an https address"); return n.replace(/\/+$/, ""); });
  const genesis = net["genesis"] ?? null;
  if (genesis !== null && (typeof genesis !== "string" || !/^[0-9a-f]{64}$/.test(genesis))) throw new Error("release.json: genesis is not a hash");
  if (net["open"] && genesis === null) throw new Error("release.json: an open network needs its genesis hash");
  const version = raw["version"] ?? null, date = raw["date"] ?? null, source = raw["source"] ?? null;
  if (version !== null && (typeof version !== "string" || !/^\d+\.\d+\.\d+(-[a-z0-9.]+)?$/.test(version))) throw new Error("release.json: version is not valid");
  if (date !== null && (typeof date !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(date))) throw new Error("release.json: date is not valid");
  if (source !== null && !httpsUrl(source)) throw new Error("release.json: source is not an https address");
  if (!Array.isArray(raw["files"])) throw new Error("release.json: files missing");
  const files = raw["files"].map((f: unknown): ReleaseFile => {
    if (!isObject(f)) throw new Error("release.json: a file entry is not valid");
    const { platform, name, url, bytes, sha256, what, signed } = f;
    if (platform !== "windows" && platform !== "macos" && platform !== "linux") throw new Error("release.json: unknown platform");
    if (typeof name !== "string" || !/^[\w.+-]{1,120}$/.test(name)) throw new Error("release.json: file name is not valid");
    if (!httpsUrl(url)) throw new Error(`release.json: ${name} has no https address`);
    if (typeof bytes !== "number" || !Number.isSafeInteger(bytes) || bytes <= 0) throw new Error(`release.json: ${name} has no size`);
    if (typeof sha256 !== "string" || !/^[0-9a-f]{64}$/.test(sha256)) throw new Error(`release.json: ${name} has no SHA-256 checksum`);
    return { platform, name, url, bytes, sha256, what: typeof what === "string" ? what : "", signed: signed === true };
  });
  if (files.length && version === null) throw new Error("release.json: files without a version");
  return { version, date, source, network: { id: net["id"], open: net["open"], genesis, publicNodes }, files };
}

const esc = (s: string): string => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const size = (n: number): string => (n >= 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.ceil(n / 1e3)} KB`);

export function downloadsHtml(r: Release): string {
  return `<div class="downloads">${PLATFORMS.map((p) => {
    const files = r.files.filter((f) => f.platform === p.id);
    const body = files.length === 0
      ? `<p class="none">Not yet available.</p>`
      : files.map((f) => `<div class="file"><a href="${esc(f.url)}" rel="noopener">${esc(f.name)}</a><p>${esc([f.what, size(f.bytes), f.signed ? "signed" : "not signed, your system will warn you"].filter(Boolean).join(", "))}</p><dl><dt>SHA-256</dt><dd><code>${f.sha256}</code></dd></dl></div>`).join("");
    return `<section class="platform"><h3>${p.label}</h3><p class="note">${p.note}</p>${body}</section>`;
  }).join("")}</div>`;
}

export const releaseLine = (r: Release): string =>
  r.version === null ? "No version has been released yet." : `Version ${esc(r.version)}${r.date ? `, ${esc(r.date)}` : ""}.`;

export const networkLine = (r: Release): string =>
  r.network.open ? "Test network. Coins have no value." : "Test network, not open yet. Coins will have no value.";

export const sourceHtml = (r: Release): string =>
  r.source === null ? "The address of the public source code will be listed here with the first release." : `The source code is at <a href="${esc(r.source)}" rel="noopener">${esc(r.source.replace("https://", ""))}</a>.`;
