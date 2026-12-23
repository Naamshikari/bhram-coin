// What the page knows at this moment. Everything here came from the worker or
// from the chosen node; nothing is worked out again.
import { NodeError, type Status } from "../lib/rpc.ts";
import { WalletError, type AssetBalance, type Balance, type Id, type Info, type LockedNote, type Payment, type Position, type RecoveryView, type TxFact, type VaultView } from "./engine.ts";

export type Route = "home" | "send" | "receive" | "history" | "private" | "offline" | "zones" | "budgets" | "safe" | "programs" | "earn" | "node" | "settings" | "more";
interface State {
  info: Info | null; balance: Balance | null; payments: Payment[]; facts: TxFact[]; positions: Position[]; locks: LockedNote[]; taking: RecoveryView[];
  vaults: VaultView[]; contracts: Id[]; assets: AssetBalance[];
  node: string | null; nodeSays: string; pays: boolean; status: Status | null;
  /** The node has answered since this wallet was opened. */
  synced: boolean; faucet: boolean; route: Route;
}
export const now: State = { info: null, balance: null, synced: false, payments: [], facts: [], positions: [], locks: [], taking: [], vaults: [], contracts: [], assets: [], node: null, nodeSays: "", pays: true, status: null, faucet: false, route: "home" };
/** Nothing of a locked wallet stays in the page. */
export function forget(): void { Object.assign(now, { info: null, balance: null, payments: [], facts: [], positions: [], locks: [], taking: [], vaults: [], contracts: [], assets: [], synced: false }); }

/** Set by main.ts; screens ask for these without knowing it. */
export const app = {
  go(_: Route): void { /* set at the start */ },
  refresh(): Promise<void> { return Promise.resolve(); },
};
export const words = (e: unknown): string => (e instanceof WalletError || e instanceof NodeError ? e.message : e instanceof Said ? e.message : "Something went wrong on this page. Reload it.");
/** A sentence this page says to a person about what they typed. */
export class Said extends Error {}
