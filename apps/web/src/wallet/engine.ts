// What the page uses of the Rust wallet. The first part is copied from
// crates/bhram-wallet-wasm/src/types.d.ts; tests/unit.test.ts compares the two
// where that crate is in this checkout. Left out on purpose: offline cash,
// islands, keepers and bonds. A browser has no security chip, no radio link to
// a phone beside it and no counter that a restored profile could not turn back.
// All rules live in Rust. Nothing in this folder decides about money.
import type { Micro } from "../lib/format.ts";

/** 64 hex characters. */
export type Id = string;

export type Presence = "none" | "locked" | "open";
export interface Info {
  address: string;
  /** For private payments, about 2,500 letters. null: this network has no pool. */
  private_address: string | null;
  network: string; created_ms: number; backed_up: boolean; synced_height: number; synced_ms: number;
  /** Not null: show it loudly on every screen. Somebody uses the backup key to
   * take this wallet over. While `state` is "waiting", `cancel_recovery` stops it. */
  taken_over: RecoveryView | null }
/** none: nothing on chain (not there yet, or cancelled). in_force: the new owner holds every right. */
export interface RecoveryView { address: string; state: "none" | "waiting" | "in_force"; new_owner: string | null; at_ms: number | null;
  /** This wallet can sign for it now. */ mine: boolean; /** Its ordinary money, not brought here yet. */ left: Micro }
export interface Balance {
  available: Micro; private: Micro; pending: Micro; staked: Micro; bonded: Micro; unbonding: Micro; locked: Micro;
  /** Of wallets taken over; `collect` brings it here. */
  recovered: Micro;
  /** Was this wallet's, but its rights passed to a new owner. */
  passed_on: Micro;
  /** What the node claims but could not prove. Not usable. */
  reported: Micro;
}
export type Template =
  | { template: "timelock"; to: string; unlock_at_ms: number }
  | { template: "hashlock"; to: string; hash: Id; refund_to?: string; refund_at_ms: number }
  | { template: "multi_key"; needed: number; members: string[] }
  | { template: "allowance"; to: string; limit: Micro; period_ms: number; revocable: boolean; expires_at_ms?: number; payees?: string[] };
export type Unlock = { by: "key" } | { by: "claim"; preimage: string } | { by: "refund" } | { by: "draw"; amount: Micro };
/** All of them: a backup file from the desktop app brings its bonds, offline and island payments
 * into this list. This page prepares only what a browser can do. */
export type Action =
  | { do: "send"; to: string; amount: Micro; note?: string }
  | { do: "stake"; amount: Micro }
  | { do: "unstake"; position: Id }
  | { do: "bond"; amount: Micro }
  | { do: "unbond"; amount: Micro; position?: Id }
  | { do: "withdraw"; position: Id }
  | { do: "faucet"; amount: Micro }
  | { do: "lock_up"; template: Template; amount: Micro; note?: string }
  | { do: "release"; note: Id; how: Unlock; to?: string }
  | { do: "combine" }
  | { do: "private_in"; amount: Micro }
  | { do: "private_send"; to: string; amount: Micro; note?: string }
  | { do: "private_out"; amount: Micro; to?: string }
  | { do: "private_combine" }
  | { do: "offline_deposit"; amount: Micro }
  | { do: "offline_withdraw"; amount: Micro }
  | { do: "offline_register"; evidence?: string }
  | { do: "offline_make"; amount: Micro }
  | { do: "offline_claim"; note: Id }
  /** Seven keeper keys. `cap`: at most three bonds. */
  | { do: "island_open"; keepers: string[]; bond: Micro; cap: Micro; fee_ppm?: number }
  | { do: "island_join"; island: Id; seat: number; approvals?: string[] }
  | { do: "island_leave"; keeper: string }
  | { do: "island_collect"; keeper: string }
  /** `fallback`: five times the value as bond until the note is settled. */
  | { do: "island_lock"; island: Id; amount: Micro; fallback?: boolean; minutes: number }
  | { do: "island_claim"; sale: Id }
  | { do: "island_report"; sale: Id }
  /** package: hex. It can never be removed. */
  | { do: "program_publish"; package: string }
  /** values: one text for each parameter, such as "10.0 BHRAM", "@bhr1...", "5". budget: BHRAM it may touch, the rest comes back. */
  | { do: "program_start"; package: Id; assets?: Id[]; values: string[]; budget?: Micro; /** Other wallets that sign too; then nothing is sent before they did. */ with?: string[] }
  | { do: "program_call"; contract: Id; call: string; values: string[]; budget?: Micro; slip_bps?: number; /** As above. */ with?: string[] }
  | { do: "program_upgrade"; contract: Id; change: { change: "announce"; package: Id } | { change: "withdraw" } | { change: "activate" } }
  | { do: "asset_send"; asset: Id; /** Smallest units. */ units: string; to: string }
  | { do: "cancel_recovery" }
  | { do: "collect"; from: string }
  /** Only as an answer: made by `prepare_recovery`. */
  | { do: "recover"; from: string }
  | { do: "cancel"; payment: Id };
export interface Preview {
  draft: string; action: Action; amount: Micro; fee: Micro; total: Micro; receives: Micro; change: Micro;
  notes_used: number; same_as_pending: Id | null;
  /** Only for contracts: show all of it. */
  call?: CallPreview;
}
/** asset null: BHRAM, fee included. gives: at most this leaves; otherwise at least this comes. The network enforces it. */
export interface AssetChange { asset: Id | null; symbol: string; decimals: number; gives: boolean; units: string }
export interface CallPreview { contract: Id | null; package: Id; name: string; changes: AssetChange[]; signs_inside: boolean; promises: string[]; can_change: boolean;
  /** Who else has to sign, and until when. */ with?: string[]; until_ms?: number }
export interface Named { name: string; type: string; value?: string }
export interface ActionView { name: string; params: Named[]; uses: string[]; fee: Micro }
export interface PackageView { package: Id; name: string; bytes: number; promises: string[]; can_change: boolean;
  /** Assets its starter has to name, in this order. The core sends it; its own types.d.ts leaves it out. */ open_assets?: string[];
  create: ActionView; actions: ActionView[]; publish_fee: Micro }
export interface ContractView { contract: Id; package: Id; name: string; promises: string[]; terms: Named[]; state: Named[]; holds: Named[];
  assets: [string, Id | null][]; actions: ActionView[]; changes_so_far: number; can_change: boolean; pending: { package: Id; from_ms: number } | null }
/** Anybody can give an asset any name, also "BHRAM". Always show part of the id beside the symbol. */
export interface AssetBalance { asset: Id; symbol: string; decimals: number; issuer: Id | null; units: string }
/** pending: not decided, also after a timeout or a node's refusal. refused: proven impossible. */
export type State = "pending" | "final" | "refused";
export interface Payment {
  id: Id; draft: string; action: Action; inputs: Id[]; input_total: Micro; change: Micro; fee: Micro; raw: string;
  created_ms: number; private: boolean; base_height: number; valid_until: number; state: State;
  height?: number; time_ms?: number; by?: Id; sends: number; last_send_ms: number; node_said?: string;
  /** Another wallet signs it too. waits: not yet, so nothing was sent; hand over `joint_text`. */
  joint?: { payer: string; until_ms: number; waits: boolean };
}
export interface TxFact { id: Id; height: number; time_ms: number; kind: string; spent: Id[]; received: Micro; sent: Micro; private_received: Micro; private_sent: Micro; fee: Micro; /** Contracts it started or called. */ contracts?: Id[]; with: string[] }
export interface Position { id: Id; kind: "stake" | "bond" | "unbonding"; amount: Micro; ready_ms?: number; /** A recovered wallet. */ owner?: string }
export type LockView =
  | { template: "timelock"; to: string; unlock_at_ms: number }
  | { template: "hashlock"; to: string; hash: Id; refund_to: string; refund_at_ms: number }
  | { template: "multi_key"; needed: number; members: string[] }
  | { template: "allowance"; from: string; to: string; limit: Micro; period_ms: number; revocable: boolean; expires_at_ms: number | null; payees: string[]; available_now: Micro; next_period_ms: number };
export interface LockedNote { id: Id; value: Micro; mine: boolean; proven: boolean; lock: LockView }
export interface SharedView { to: string; receives: Micro; fee: Micro; note: Id; needed: number; signed_by: string[]; complete: boolean }
/** Worked out from the transaction, the proven code and the proven contract, never from the sender's word. */
export interface JointView {
  id: Id; /** null: it starts a contract. */ contract: Id | null; package: Id; name: string; call: string; values: Named[];
  /** The contract before the call. */ terms: Named[]; state: Named[]; holds: Named[]; promises: string[]; can_change: boolean;
  /** Set for a vault. */ vault: { owner: string; recovery: string; amount: Micro; stage: VaultStage; sum: Micro; target: string; ready_ms: number } | null;
  /** This wallet can give nothing, whatever the contract does. */ gets: AssetChange[];
  payer: string; /** For this wallet: 0 if the other one pays. */ fee: Micro;
  signers: { address: string; signed: boolean; mine: boolean }[]; complete: boolean; until_ms: number; expired: boolean;
  /** Why the network would refuse it now, says the node. */ refused_now: string | null;
}
export interface Parts { have: number; of: number; text: string | null }
/** owner: the owner's key asked, 24 hours. recovery: the recovery key asked for everything, 7 or 30 days. both: both keys, 24 hours.
 * dispute: one said no; only both together can move the coins, or the recovery key after 30 days without a no. closed: gone, says the node. */
export type VaultStage = "quiet" | "owner" | "recovery" | "both" | "dispute" | "closed";
export type VaultMove = "put_in" | "ask" | "take_back" | "rescue" | "refuse_fetch" | "refuse" | "fetch" | "agree" | "finish";
export interface VaultView {
  vault: Id; amount: Micro; owner: string; recovery: string; is_owner: boolean; is_recovery: boolean; /** The recovered wallet the role came from. */ inherited: string | null;
  stage: VaultStage;
  /** Stays after the wait (left_ms 0) until the coins are gone; a no still counts until then. asked_here: this device made the request. */
  leaving: { amount: Micro; to: string; to_me: boolean; ready_ms: number; left_ms: number; asked_here: boolean } | null;
  /** SHOW LOUDLY: coins are leaving and this wallet can say no. */ alarm: boolean;
  /** Buttons that work now. Never offer "rescue" without asking whether the recovery wallet is still in safe hands. */ can: VaultMove[];
}
export type VaultAct =
  /** Publish the vault's code, once for the whole network. */
  | { act: "rules" }
  | { act: "start"; amount: Micro; recovery: string }
  | { act: "put_in"; vault: Id; amount: Micro }
  /** to: this wallet if missing. */
  | { act: "ask"; vault: Id; amount: Micro; to?: string }
  /** Everything to any address. Needs both keys: see `Payment.joint`. */
  | { act: "agree"; vault: Id; to: string }
  | { act: "take_back" | "rescue" | "refuse_fetch" | "refuse" | "fetch" | "finish"; vault: Id };
export interface SyncReport { height: number; new_transactions: number; finished: Id[]; resent: number;
  /** Why private or offline money could not be refreshed. The rest was. */
  private_error: string | null; offline_error: string | null; island_error: string | null; program_error: string | null;
  /** The warning of `Info.taken_over`, and why it could not be checked. */
  taken_over: RecoveryView | null; recovery_error: string | null }
export interface ImportReport {
  address: string; created_ms: number; new_on_this_device: boolean; payments_added: number; payments_already_here: number;
  unfinished_payments: number; history_entries: number; recovery_secret: boolean;
}
export interface Request { to: string; amount: Micro | null; note: string | null }

/** What this page keeps in the browser. "guard" remembers spent notes. The
 * core knows more places, for parts this page never uses. */
export type Slot = "wallet" | "guard" | "phone" | "island" | "keeper";
export type Expect = { kind: "anything" } | { kind: "nothing" } | { kind: "digest"; digest: Uint8Array };
/** What the browser provides to Rust. `mark` is missing: no counter here is safe from a restored profile. */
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
  restore_shares(password: string, shares: string[]): Promise<Info>;
  open(password: string): Promise<Info>;
  lock(): void;
  info(): Info;
  reveal(password: string): Promise<string>;
  reveal_shares(password: string, needed: number, total: number): Promise<string[]>;
  confirm_backup(answers: [number, string][]): Promise<void>;
  change_password(old: string, next: string): Promise<void>;
  export_backup(password: string, backupPassword: string): Promise<Uint8Array>;
  import_backup(file: Uint8Array, backupPassword: string, newPassword: string): Promise<ImportReport>;

  balance(): Balance;
  payments(): Payment[];
  history(skip: number, limit: number): TxFact[];
  positions(): Position[];
  locks(): LockedNote[];
  /** Also look at the locked notes of another address: a limit stays the giver's note. */
  watch(address: string): Promise<void>;
  sync(): Promise<SyncReport>;
  /** Forget what was read from the chain and read it again. */
  resync(): Promise<SyncReport>;
  resend(all: boolean): Promise<number>;

  prepare(action: Action): Promise<Preview>;
  confirm(draft: string): Promise<Payment>;
  max_sendable(): Micro;
  /** The most one private payment can carry. */
  max_private(): Micro;
  /** Prepares and confirms a faucet action. Only in a test network build. */
  faucet?(): Promise<Payment>;

  /** Works out taking over the wallet of these words. Confirmed like any preview. */
  prepare_recovery(words: string): Promise<Preview>;
  recoveries(): RecoveryView[];
  /** Look for rights another wallet passed to this one. */
  adopt(address: string): Promise<void>;

  /** As of the last `sync`, alarms first. */
  vaults(): VaultView[];
  /** Whether the vault's code is on this network. */
  vault_rules(): Promise<boolean>;
  prepare_vault(act: VaultAct): Promise<Preview>;
  joint_text(payment: Id): string;
  /** All of it is shown before `joint_sign`. */
  joint_view(text: string): Promise<JointView>;
  joint_sign(text: string): Promise<string>;
  joint_send(text: string): Promise<Payment>;
  to_parts(text: string): string[];

  contracts(): Id[];
  contract(contract: Id): Promise<ContractView>;
  package(code: Id): Promise<PackageView>;
  read_package(bytes: Uint8Array): PackageView;
  assets(): AssetBalance[];
  parse_units(text: string, decimals: number): string;

  valid_address(text: string): boolean;
  valid_private_address(text: string): boolean;
  parse_amount(text: string): Micro;
  write_request(r: Request): string;
  read_request(text: string): Request;
  qr(text: string): { size: number; dark: string };
}
export type EngineFactory = (host: Host) => Promise<Engine | null>;

export class WalletError extends Error {
  readonly code: string;
  constructor(code: string, message: string) { super(message); this.code = code; }
}
