import type { Host, InitInput, Wallet } from "../pkg/bhram_wallet_wasm.js";
export type * from "../pkg/bhram_wallet_wasm.js";
export type Engine = Omit<Wallet, "free" | "now_ms" | typeof Symbol.dispose>;
/** Starts the wallet after a self-test. `genesis` must come from the page, never from a node. */
export function openWallet(host: Host, genesis: string, wasm?: InitInput | Promise<InitInput>): Promise<Engine>;
/** The 2048 words. */
export function word_list(): string[];
