import type { Engine, EngineFactory, Host } from "./engine.ts";

/**
 * The Rust wallet, or null when this build does not contain it. A page
 * without it says so; there is no second implementation to fall back to.
 * The core is refused unless its bytes have the hash known at build time and
 * it passes its own known-answer tests in this browser. The network it
 * belongs to comes from the page, never from a node.
 */
export const loadEngine: EngineFactory = async (host: Host): Promise<Engine | null> => {
  if (__DEMO__) return (await import("./demo-engine.ts")).demoEngine(host);
  if (__CORE_HASH__ === null || __GENESIS__ === null) return null;
  const [core, wasm] = await Promise.all([import("#core-js"), import("#core-wasm?url")]);
  const file = await fetch(wasm.default, { integrity: __CORE_HASH__, credentials: "omit" });
  if (!file.ok) throw new Error("The wallet program could not be loaded.");
  await core.default({ module_or_path: file });
  core.self_test();
  return new core.Wallet(host, __GENESIS__);
};
