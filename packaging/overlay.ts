// Release settings that depend on what the owner has set up. Only public
// values: this build signs nothing (packaging/README.md, "Signing"). Without
// them the result does not look for updates. Half of them is an error.
export type Env = Record<string, string | undefined>;

export function overlay(env: Env, genesis = false): Record<string, unknown> {
  const has = (k: string): boolean => Boolean(env[k]?.trim());
  for (const k of ["TAURI_SIGNING_PRIVATE_KEY", "APPLE_CERTIFICATE", "WINDOWS_CERTIFICATE"])
    if (has(k)) throw new Error(`${k} is set: a build has no business with a signing key`);
  // Apple's processors refuse to start a program without any signature. This
  // one names nobody; the owner's is put on afterwards.
  const bundle: Record<string, unknown> = { externalBin: ["binaries/bhram", "binaries/bhram-route"], macOS: { signingIdentity: "-" } };
  const out: Record<string, unknown> = { bundle };
  // The network's first block, if the owner has made one already.
  if (genesis) bundle["resources"] = { "../../../packaging/genesis.bhram": "genesis.bhram" };

  const url = env["BHRAM_UPDATE_URL"]?.trim() ?? "", pubkey = env["BHRAM_UPDATE_PUBKEY"]?.trim() ?? "";
  if (Boolean(url) !== Boolean(pubkey)) throw new Error("updates: BHRAM_UPDATE_PUBKEY and BHRAM_UPDATE_URL belong together");
  if (url) {
    if (!url.startsWith("https://")) throw new Error("updates: BHRAM_UPDATE_URL must start with https://");
    // The list of updates is not signed itself: each installer's signature
    // has to name its version, or an old one could come back as a new one.
    out["plugins"] = { updater: { pubkey, endpoints: [url], requireSignedVersion: true, windows: { installMode: "passive" } } };
  }
  return out;
}
