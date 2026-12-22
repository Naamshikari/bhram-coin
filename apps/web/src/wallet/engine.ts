// What the page needs from the Rust wallet (crates/bhram-wallet through
// crates/bhram-wallet-wasm). Names and meanings follow that crate; amounts
// cross the border as decimal strings of micro units, ids as hex.
// All rules live there. Nothing in this folder decides about money.
import type { Micro } from "../lib/format.ts";

export type Presence = "none" | "locked" | "open";
export interface Info { address: string; network: string; created_ms: number; backed_up: boolean; synced_height: number; synced_ms: number }
export interface Balance { available: Micro; pending: Micro; staked: Micro; bonded: Micro; unbonding: Micro; locked: Micro;
  /** Rewards only the node vouches for. Spendable, not in `available`. */
  reported: Micro }
export type Action =
  | { do: "send"; to: string; amount: Micro; note?: string }
  | { do: "stake"; amount: Micro }
  | { do: "unstake"; position: string }
  | { do: "withdraw"; position: string }
  | { do: "combine" }
  | { do: "lock_up"; template: Template; amount: Micro; note?: string }
  | { do: "release"; note: string; how: Unlock }
  // Not agreed with crates/bhram-private yet: names used by these screens only.
  | { do: "private_in"; amount: Micro }
  | { do: "private_send"; to: string; amount: Micro }
  | { do: "private_out"; amount: Micro }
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
export interface TxFact { id: string; height: number; time_ms: number; kind: string; received: Micro; sent: Micro; fee: Micro; with?: string[] }
export interface Position { id: string; kind: "stake" | "bond" | "unbonding"; amount: Micro; ready_ms?: number }
export interface Request { to: string; amount: Micro | null; note: string | null }
export interface ImportReport { address: string; new_on_this_device: boolean; payments_added: number; payments_already_here: number; unfinished_payments: number; history_entries: number }

export type Slot = "wallet" | "guard";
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
  /** Only if this wallet core contains the private pool. */
  private_balance?(): Micro;
  sync(): Promise<{ height: number }>;
  resend(all: boolean): Promise<number>;
  prepare(action: Action): Promise<Preview>;
  confirm(draft: string): Promise<Payment>;
  max_sendable(): Micro;
  export_backup(password: string, backupPassword: string): Promise<Uint8Array>;
  import_backup(file: Uint8Array, backupPassword: string, newPassword: string): Promise<ImportReport>;
  valid_address(text: string): boolean;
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
