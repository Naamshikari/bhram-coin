// Release settings that exist only when the owner has added their keys.
// Without them the result is an honest unsigned build that does not look
// for updates. Half a set of keys is an error, never a silent downgrade.
export type Env = Record<string, string | undefined>;

// What no compiler and no fetched tool may see.
export const SECRETS = ["TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "APPLE_CERTIFICATE",
  "APPLE_CERTIFICATE_PASSWORD", "APPLE_ID", "APPLE_PASSWORD", "WINDOWS_CERTIFICATE", "WINDOWS_CERTIFICATE_PASSWORD", "GH_TOKEN", "GITHUB_TOKEN"];
export const withoutSecrets = (env: Env): Env => Object.fromEntries(Object.entries(env).filter(([k]) => !SECRETS.includes(k)));

export function overlay(env: Env, genesis = false, bundlerSigns = true): Record<string, unknown> {
  const has = (k: string): boolean => Boolean(env[k]?.trim());
  const all = (what: string, keys: string[]): boolean => {
    const missing = keys.filter((k) => !has(k));
    if (missing.length === keys.length) return false;
    if (missing.length) throw new Error(`${what}: ${missing.join(", ")} missing`);
    return true;
  };
  const bundle: Record<string, unknown> = { externalBin: ["binaries/bhram", "binaries/bhram-route"] };
  const out: Record<string, unknown> = { bundle };
  // The network's first block, if the owner has made one already.
  if (genesis) bundle["resources"] = { "../../../packaging/genesis.bhram": "genesis.bhram" };

  if (all("updates", ["BHRAM_UPDATE_PUBKEY", "BHRAM_UPDATE_URL", "TAURI_SIGNING_PRIVATE_KEY"])) {
    const url = env["BHRAM_UPDATE_URL"] ?? "";
    if (!url.startsWith("https://")) throw new Error("updates: BHRAM_UPDATE_URL must start with https://");
    // Elsewhere build.ts signs when the bundler is done.
    bundle["createUpdaterArtifacts"] = bundlerSigns;
    // latest.json is not signed. Without this an old program with holes
    // could be handed out under a new number, with its genuine signature.
    out["plugins"] = { updater: { pubkey: env["BHRAM_UPDATE_PUBKEY"], endpoints: [url], requireSignedVersion: true, windows: { installMode: "passive" } } };
  }
  if (has("BHRAM_WINDOWS_THUMBPRINT")) {
    bundle["windows"] = { certificateThumbprint: env["BHRAM_WINDOWS_THUMBPRINT"], digestAlgorithm: "sha256",
      timestampUrl: env["BHRAM_TIMESTAMP_URL"] ?? "http://timestamp.digicert.com" };
  }
  // The bundler itself reads the Apple values from the environment.
  // Without them the app gets a signature that names nobody: Apple's
  // processors refuse to start a program that has none at all.
  const signed = all("macOS signing", ["APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD", "APPLE_SIGNING_IDENTITY"]);
  if (!signed) bundle["macOS"] = { signingIdentity: "-" };
  all("macOS notarisation", ["APPLE_ID", "APPLE_PASSWORD", "APPLE_TEAM_ID"]);
  return out;
}
