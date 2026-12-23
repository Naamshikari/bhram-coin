// What the page needs from the Rust wallet (crates/bhram-wallet through
// crates/bhram-wallet-wasm). Names and meanings follow that crate; amounts
// cross the border as decimal strings of micro units, ids as hex.
// All rules live there. Nothing in this folder decides about money.
import type { Micro } from "../lib/format.ts";

export type Presence = "none" | "locked" | "open";
export interface Info { address: string; /** For private payments, about 2,500 letters. null: no private pool here. */ private_address: string | null;
  network: string; created_ms: number; backed_up: boolean; synced_height: number; synced_ms: number;
  /** Somebody uses the backup key to take this wallet over. Shown on every screen. */
  taken_over: RecoveryView | null }
/** none: nothing on chain, not there yet or cancelled. in_force: the new owner holds every right. */
export interface RecoveryView { address: string; state: "none" | "waiting" | "in_force"; new_owner: string | null; at_ms: number | null; mine: boolean; left: Micro }
export interface Balance { available: Micro; private: Micro; pending: Micro; staked: Micro; bonded: Micro; unbonding: Micro; locked: Micro;
  /** Of wallets taken over; `collect` brings it here. */
  recovered: Micro;
  /** Was this wallet's, but its rights passed to a new owner. */
  passed_on: Micro;
  /** What the node claims but could not prove. Not usable. */
  reported: Micro }
export type Action =
  | { do: "send"; to: string; amount: Micro; note?: string }
  | { do: "stake"; amount: Micro }
  | { do: "unstake"; position: string }
  | { do: "withdraw"; position: string }
  | { do: "combine" }
  | { do: "lock_up"; template: Template; amount: Micro; note?: string }
  | { do: "release"; note: string; how: Unlock }
  | { do: "private_in"; amount: Micro }
  | { do: "private_send"; to: string; amount: Micro; note?: string }
  | { do: "private_out"; amount: Micro; to?: string }
  | { do: "private_combine" }
  | { do: "cancel_recovery" }
  | { do: "collect"; from: string }
  /** Only as an answer: made by `prepare_recovery`. */
  | { do: "recover"; from: string }
  | { do: "faucet"; amount: Micro }
  | { do: "cancel"; payment: string };
/** A budget: `to` may take up to `limit` per period, the rest stays locked. */
export type Template = { template: "allowance"; to: string; limit: Micro; period_ms: number; revocable: boolean };
export type Unlock = { by: "key" } | { by: "draw"; amount: Micro };
export type LockView =
  | { template: "allowance"; from: string; to: string; limit: Micro; period_ms: number; revocable: boolean; available_now: Micro; next_period_ms: number }
  | { template: "timelock" | "hashlock" | "multi_key" };
export interface LockedNote { id: string; value: Micro; mine: boolean; proven: boolean; lock: LockView }
export interface Preview { draft: string; action: Action; amount: Micro; fee: Micro; total: Micro; /** Comes in, after the fee. */ receives: Micro; change: Micro; notes_used: number; same_as_pending: string | null }
/** pending: not decided. final: in a certified block. refused: proven impossible,
 * because its notes are spent or its last valid block has passed. */
export type State = "pending" | "final" | "refused";
export interface Payment { id: string; action: Action; fee: Micro; state: State; height?: number; time_ms?: number; created_ms: number; sends: number; node_said?: string }
export interface TxFact { id: string; height: number; time_ms: number; kind: string; received: Micro; sent: Micro; private_received?: Micro; private_sent?: Micro; fee: Micro; with?: string[] }
export interface Position { id: string; kind: "stake" | "bond" | "unbonding"; amount: Micro; ready_ms?: number }
export interface Request { to: string; amount: Micro | null; note: string | null }
export interface ImportReport { address: string; new_on_this_device: boolean; payments_added: number; payments_already_here: number; unfinished_payments: number; history_entries: number }

/** "phone": offline cash of this browser. This page never uses it. */
export type Slot = "wallet" | "guard" | "phone";
export type Expect = { kind: "anything" } | { kind: "nothing" } | { kind: "digest"; digest: Uint8Array };
/** What the browser provides to Rust. */
export interface Host {
  load(slot: Slot): Promise<Uint8Array | null>;
  /** Compare and replace as one step. `digest` hashes the stored bytes. */
  swap(slot: Slot, expect: Expect, bytes: Uint8Array, digest: (b: Uint8Array) => Uint8Array): Promise<"done" | "conflict">;
  /** null: no complete answer. The request may or may not have arrived. */
  get(path: string): Promise<{ status: number; body: Uint8Array } | null>;
  post(path: string, json: string): Promise<{ status: number; body: Uint8Array } | null>;
  now(): number;
}

export interface Engine {
  presence(): Promise<Presence>;
  create(password: string): Promise<Info>;
  restore(password: string, words: string): Promise<Info>;
  open(password: string): Promise<Info>;
  lock(): void;
  info(): Info;
  reveal(password: string): Promise<string>;
  confirm_backup(answers: [number, string][]): Promise<void>;
  change_password(old: string, next: string): Promise<void>;
  balance(): Balance;
  payments(): Payment[];
  history(skip: number, limit: number): TxFact[];
  positions(): Position[];
  locks(): LockedNote[];
  /** Also look at the locked notes of another address: a budget stays the giver's note. */
  watch(address: string): Promise<void>;
  restore_shares(password: string, shares: string[]): Promise<Info>;
  reveal_shares(password: string, needed: number, total: number): Promise<string[]>;
  /** Works out taking over the wallet of these words. Confirmed like any preview. */
  prepare_recovery(words: string): Promise<Preview>;
  recoveries(): RecoveryView[];
  /** Look for rights another wallet passed to this one. */
  adopt(address: string): Promise<void>;
  sync(): Promise<{ height: number; private_error: string | null; recovery_error: string | null }>;
  resend(all: boolean): Promise<number>;
  prepare(action: Action): Promise<Preview>;
  confirm(draft: string): Promise<Payment>;
  max_sendable(): Micro;
  /** The most one private payment can carry. */
  max_private(): Micro;
  export_backup(password: string, backupPassword: string): Promise<Uint8Array>;
  import_backup(file: Uint8Array, backupPassword: string, newPassword: string): Promise<ImportReport>;
  valid_address(text: string): boolean;
  valid_private_address(text: string): boolean;
  parse_amount(text: string): Micro;
  write_request(r: Request): string;
  read_request(text: string): Request;
  qr(text: string): { size: number; dark: string };
  /** Prepares and confirms a faucet action. Only in a test network build. */
  faucet?(): Promise<Payment>;
}
export type EngineFactory = (host: Host) => Promise<Engine | null>;

export class WalletError extends Error {
  readonly code: string;
  constructor(code: string, message: string) { super(message); this.code = code; }
}
