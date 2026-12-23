declare const __DEMO__: boolean;
declare const __PUBLIC_NODES__: string[];
/** False until release.json says the network runs. */
declare const __NETWORK_OPEN__: boolean;
declare const __NETWORK_ID__: string;
/** Hash of the first block's document, from release.json. */
declare const __GENESIS__: string | null;
/** Integrity value of the wallet core, or null if it was not built. */
declare const __CORE_HASH__: string | null;
/** The same for the compiler of BHRAM Script. */
declare const __SCRIPT_HASH__: string | null;

// Made by scripts/core.sh from crates/bhram-wallet-wasm.
declare module "#core-js" {
  export default function init(o: { module_or_path: Response }): Promise<unknown>;
  export function self_test(): string[];
  export const Wallet: new (host: import("./wallet/engine.ts").Host, genesis: string) => import("./wallet/engine.ts").Engine;
}
declare module "#core-wasm?url" { const url: string; export default url; }
// And from crates/bhram-script-wasm. Every answer is JSON text.
declare module "#script-js" {
  export default function init(o: { module_or_path: Response }): Promise<unknown>;
  export function check(source: string): string;
  export function test(source: string): string;
  export function format(source: string): string;
  export function templates(): string;
}
declare module "#script-wasm?url" { const url: string; export default url; }
