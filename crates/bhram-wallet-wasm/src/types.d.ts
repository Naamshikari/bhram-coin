/** Micro units as a decimal string. Never a number. */
export type Micro = string;
/** 64 hex characters. */
export type Id = string;

export type Presence = "none" | "locked" | "open";
export interface Info { address: string; network: string; created_ms: number; backed_up: boolean; synced_height: number; synced_ms: number }
export interface Balance {
  available: Micro; pending: Micro; staked: Micro; bonded: Micro; unbonding: Micro; locked: Micro;
  /** Rewards that only the node vouches for. Spendable, not counted in available. */
  reported: Micro;
}
export type Template =
  | { template: "timelock"; to: string; unlock_at_ms: number }
  | { template: "hashlock"; to: string; hash: Id; refund_to?: string; refund_at_ms: number }
  | { template: "multi_key"; needed: number; members: string[] }
  | { template: "allowance"; to: string; limit: Micro; period_ms: number; revocable: boolean; expires_at_ms?: number; payees?: string[] };
export type Unlock = { by: "key" } | { by: "claim"; preimage: string } | { by: "refund" } | { by: "draw"; amount: Micro };
export type Action =
  | { do: "send"; to: string; amount: Micro; note?: string }
  | { do: "stake"; amount: Micro }
  | { do: "unstake"; position: Id }
  | { do: "bond"; amount: Micro }
  | { do: "unbond"; amount: Micro }
  | { do: "withdraw"; position: Id }
  | { do: "faucet"; amount: Micro }
  | { do: "lock_up"; template: Template; amount: Micro; note?: string }
  | { do: "release"; note: Id; how: Unlock; to?: string }
  | { do: "combine" }
  | { do: "cancel"; payment: Id };
export interface Preview {
  draft: string; action: Action; amount: Micro; fee: Micro; total: Micro; receives: Micro; change: Micro;
  notes_used: number; same_as_pending: Id | null;
}
/** pending: not decided, also after a timeout or a node's refusal. refused: proven impossible. */
export type State = "pending" | "final" | "refused";
export interface Payment {
  id: Id; draft: string; action: Action; inputs: Id[]; input_total: Micro; change: Micro; fee: Micro; raw: string;
  created_ms: number; base_height: number; valid_until: number; state: State;
  height?: number; time_ms?: number; by?: Id; sends: number; last_send_ms: number; node_said?: string;
}
export interface TxFact { id: Id; height: number; time_ms: number; kind: string; spent: Id[]; received: Micro; sent: Micro; fee: Micro; with: string[] }
export interface Position { id: Id; kind: "stake" | "bond" | "unbonding"; amount: Micro; ready_ms?: number }
export type LockView =
  | { template: "timelock"; to: string; unlock_at_ms: number }
  | { template: "hashlock"; to: string; hash: Id; refund_to: string; refund_at_ms: number }
  | { template: "multi_key"; needed: number; members: string[] }
  | { template: "allowance"; from: string; to: string; limit: Micro; period_ms: number; revocable: boolean; expires_at_ms: number | null; payees: string[]; available_now: Micro; next_period_ms: number };
export interface LockedNote { id: Id; value: Micro; mine: boolean; proven: boolean; lock: LockView }
export interface SharedView { to: string; receives: Micro; fee: Micro; note: Id; needed: number; signed_by: string[]; complete: boolean }
export interface SyncReport { height: number; new_transactions: number; finished: Id[]; resent: number }
export interface ImportReport {
  address: string; created_ms: number; new_on_this_device: boolean; payments_added: number; payments_already_here: number;
  unfinished_payments: number; history_entries: number; recovery_secret: boolean;
}
export interface Request { to: string; amount: Micro | null; note: string | null }

export type Slot = "wallet" | "guard";
export type Expect = { kind: "anything" } | { kind: "nothing" } | { kind: "digest"; digest: Uint8Array };
/** What the page provides. */
export interface Host {
  load(slot: Slot): Promise<Uint8Array | null>;
  /** Compare and replace as one step; `digest` hashes the stored bytes. */
  swap(slot: Slot, expect: Expect, bytes: Uint8Array, digest: (b: Uint8Array) => Uint8Array): Promise<"done" | "conflict">;
  /** null: no complete answer. The request may or may not have arrived. */
  get(path: string): Promise<{ status: number; body: Uint8Array } | null>;
  post(path: string, json: string): Promise<{ status: number; body: Uint8Array } | null>;
  now(): number;
}
/** Every method throws an Error with a stable `code`, for example WRONG_PASSWORD or INSUFFICIENT. */
export interface WalletError extends Error { code: string }
