import type { Engine, Host } from "./engine.ts";

/**
 * The Rust wallet, or null when this build does not contain it. A page
 * without it says so; there is no second implementation to fall back to.
 * crates/bhram-wallet-wasm plugs in here.
 */
export async function loadEngine(host: Host): Promise<Engine | null> {
  if (__DEMO__) return (await import("./demo-engine.ts")).demoEngine(host);
  return null;
}
