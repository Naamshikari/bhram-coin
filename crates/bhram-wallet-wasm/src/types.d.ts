/** Micro units as a decimal string. Never a number. */
export type Micro = string;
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
  taken_over: RecoveryView | null;
  /** Not null: restored from the words or a backup, and pays nobody yet (error RESTORED_WAIT). Show `why`. */
  restore_wait: { until_ms: number | null; left_ms: number | null; why: string } | null }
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
export type Action =
  | { do: "send"; to: string; amount: Micro; note?: string }
  | { do: "stake"; amount: Micro }
  | { do: "unstake"; position: Id }
  | { do: "duty"; position: Id; on: boolean }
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
/** Print all of it before asking for a yes, and nothing of your own. */
export interface Says { title: string; lines: { label: string; value: string; kind: "text" | "amount" | "address" | "number" | "date" }[]; warnings: string[] }
export interface IslandAsk { amount: Micro; to: string; /** The seller's screen shows the same. */ digits: string }
export interface Preview {
  says: Says; /** In the purse that pays, afterwards. */ left: Micro;
  draft: string; action: Action; amount: Micro; fee: Micro; total: Micro; receives: Micro; change: Micro;
  notes_used: number; same_as_pending: Id | null;
  /** After a restore: earlier payments of the same amount. Ask "was it one of these?". private: whom it paid is not known. */
  paid_before?: { id: Id; time_ms: number; private: boolean }[];
  /** Most serious first; show every text. With wait or block among them `confirm` throws WAITS or AGAINST_RULES. */
  notices?: Notice[];
  /** The payment as it was asked for, if a safe is part of it. */ asked?: Asked;
  /** Only for contracts: show all of it. */
  call?: CallPreview;
}
/** asset null: BHRAM, fee included. gives: at most this leaves; otherwise at least this comes. The network enforces it. */
export interface AssetChange { asset: Id | null; symbol: string; decimals: number; gives: boolean; units: string }
export interface CallPreview { contract: Id | null; package: Id; name: string; action: string; values: Named[]; assets: [string, Id | null][]; changes: AssetChange[]; signs_inside: boolean; promises: string[]; can_change: boolean;
  /** Who else has to sign, and until when. */ with?: string[]; until_ms?: number }
export interface Named { name: string; type: string; value?: string }
export interface ActionView { name: string; params: Named[]; uses: string[]; fee: Micro }
export interface PackageView { package: Id; name: string; bytes: number; promises: string[]; can_change: boolean; create: ActionView; actions: ActionView[]; publish_fee: Micro }
export interface ContractView { contract: Id; package: Id; name: string; promises: string[]; terms: Named[]; state: Named[]; holds: Named[];
  assets: [string, Id | null][]; actions: ActionView[]; changes_so_far: number; can_change: boolean; pending: { package: Id; from_ms: number } | null }
/** Anybody can give an asset any name, also "BHRAM". Always show part of the id beside the symbol. */
export interface AssetBalance { asset: Id; symbol: string; decimals: number; issuer: Id | null; units: string }
/** pending: not decided, also after a timeout or a node's refusal. refused: proven impossible. */
export type State = "pending" | "final" | "refused";
export interface Payment {
  /** As it was asked for, with its note, if a safe is part of it. */ asked?: Asked;
  id: Id; draft: string; action: Action; inputs: Id[]; input_total: Micro; change: Micro; fee: Micro; raw: string;
  created_ms: number; private: boolean; base_height: number; valid_until_ms: number; state: State;
  height?: number; time_ms?: number; by?: Id; sends: number; last_send_ms: number; node_said?: string;
  /** Another wallet signs it too. waits: not yet, so nothing was sent; hand over `joint_text`. */
  joint?: { payer: string; until_ms: number; waits: boolean };
}
export interface TxFact { id: Id; height: number; time_ms: number; kind: string; spent: Id[]; received: Micro; sent: Micro; private_received: Micro; private_sent: Micro; fee: Micro; /** Contracts it started or called. */ contracts?: Id[]; with: string[] }
export interface Position { id: Id; kind: "stake" | "bond" | "unbonding"; amount: Micro; ready_ms?: number; /** A recovered wallet. */ owner?: string; duty?: StakeDuty }
/** Who answers for a stake; without a key it earns nothing. */
export interface StakeDuty { key: Id | null; /** Of the node this wallet talks to. */ node_key: Id | null; asked: boolean; done: boolean; columns: number }
export type LockView =
  | { template: "timelock"; to: string; unlock_at_ms: number }
  | { template: "hashlock"; to: string; hash: Id; refund_to: string; refund_at_ms: number }
  | { template: "multi_key"; needed: number; members: string[] }
  | { template: "allowance"; from: string; to: string; limit: Micro; period_ms: number; revocable: boolean; expires_at_ms: number | null; payees: string[]; available_now: Micro; next_period_ms: number };
export interface LockedNote { id: Id; value: Micro; mine: boolean; proven: boolean; lock: LockView }
export interface SharedView { to: string; receives: Micro; fee: Micro; note: Id; needed: number; /** No block later than this may contain it. */ until_ms: number; signed_by: string[]; complete: boolean }
/** Worked out from the transaction, the proven code and the proven contract, never from the sender's word. */
export interface JointView {
  says: Says;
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
export type VaultMove = "put_in" | "ask" | "take_back" | "rescue" | "refuse_fetch" | "refuse" | "fetch" | "agree" | "finish" | "feed"
  | "spend" | "set_limit" | "set_heir" | "alive" | "inherit" | "finish_inherit";
export interface VaultView {
  vault: Id; amount: Micro; owner: string; recovery: string; is_owner: boolean; is_recovery: boolean; is_heir: boolean;
  /** null: the plain vault with two keys. raise: [limit, from ms]. heir_ready_ms: SHOW LOUDLY, the heir asked and gets all then. */
  pocket: { limit: Micro; left: Micro; raise: [number, number] | null; heir: string | null; seen_ms: number; heir_from_ms: number; heir_ready_ms: number | null } | null;
  /** The recovered wallet the role came from. */ inherited: string | null;
  stage: VaultStage;
  /** Stays after the wait (left_ms 0) until the coins are gone; a no still counts until then. asked_here: this device made the request. */
  leaving: { amount: Micro; to: string; to_me: boolean; ready_ms: number; left_ms: number; asked_here: boolean; /** The safe of `to` they go into. */ into?: string;
    /** SHOW LOUDLY: that safe is closed or stopped by now, so the coins would lie at `to`, where a thief with that key can take them. Ask the receiver; "take_back" stops them, "finish" lets them go. */ shut: boolean } | null;
  /** SHOW LOUDLY: coins are leaving and this wallet can say no. */ alarm: boolean;
  /** The recovery wallet cannot pay a fee, so it can neither say no nor fetch. Show it; "feed" mends it. */ recovery_empty: boolean;
  /** Buttons that work now. Never offer "rescue" without asking whether the recovery wallet is still in safe hands. */ can: VaultMove[];
}
export type VaultAct =
  | { act: "start"; amount: Micro; recovery: string }
  /** The safe every wallet starts with. heir: nobody if missing. */
  | { act: "start_pocket"; amount: Micro; recovery: string; limit: Micro; heir?: string }
  | { act: "spend"; vault: Id; amount: Micro; to: string }
  | { act: "set_limit"; vault: Id; limit: Micro }
  | { act: "set_heir"; vault: Id; heir?: string }
  | { act: "alive" | "inherit" | "finish_inherit"; vault: Id }
  | { act: "put_in"; vault: Id; amount: Micro }
  /** to: this wallet if missing. */
  | { act: "ask"; vault: Id; amount: Micro; to?: string }
  /** Everything to any address. Needs both keys: see `Payment.joint`. */
  | { act: "agree"; vault: Id; to: string }
  | { act: "take_back" | "rescue" | "refuse_fetch" | "refuse" | "fetch" | "finish"; vault: Id }
  /** A few coins for the recovery wallet's fees. */
  | { act: "feed"; vault: Id };
export interface SyncReport { height: number; new_transactions: number; finished: Id[]; resent: number;
  /** Why private or offline money could not be refreshed. The rest was. */
  private_error: string | null; offline_error: string | null; island_error: string | null; program_error: string | null;
  /** The warning of `Info.taken_over`, and why it could not be checked. */
  taken_over: RecoveryView | null; recovery_error: string | null }
/** draft: ready to give. bonded: handed over, the chain does not know yet. settling: shown to the chain. */
export type OfflineState = { state: "draft" } | { state: "bonded" } | { state: "settling"; until_ms: number }
  | { state: "final"; height: number; time_ms: number } | { state: "refused" };
export type OfflineNote = OfflineState & {
  id: Id; value: Micro; role: "ready" | "given" | "received"; with: string | null;
  usable_until_ms: number;
  /** Received notes: be online and claim before this, or the money is lost. */
  claim_before_ms: number;
  contested: boolean;
};
export interface OfflineInfo { device: string; fresh_until_ms: number; notes: OfflineNote[] }
export interface OfflineAccount { opened: boolean; free: Micro; can_make_from_ms: number; chain_ms: number; device_registered: boolean; chip: boolean; flagged: boolean }
export interface JoinView { to: string; amount: Micro; words: number; note: Id }
export interface OfferView { from: string; amount: Micro; words: number; note: Id; claim_before_ms: number; warned: boolean; chip: boolean }
export type OfflineStep = { step: "connected"; words: number } | ({ step: "offered" } & OfferView) | { step: "accepted" } | { step: "refused" }
  | ({ step: "received" } & OfflineNote) | { step: "delivered" } | { step: "token"; token: number[] } | { step: "noted" };
export interface SeatView { seat: number; keeper: string; taken: boolean }
/** open: notes can be locked to it. approved: payments there count as final for this person. */
export interface IslandView { id: Id; bond: Micro; cap: Micro; locked: Micro; fee_ppm: number; seats: SeatView[]; open: boolean; approved: boolean }
export interface KeeperView { key: string; island: Id | null; seat: number | null; notes: number; used_permille: number;
  /** null: not on the chain, or no node. free_ms: 0 while in office, else when the bond is free. */
  office: { owner: string; bond: Micro; earned: Micro; slashed: boolean; free_ms: number } | null }
export type IslandNote = { state: "ready" | "given" | "closed" } & { id: Id; island: Id; value: Micro; bond: Micro;
  /** Payable without five keepers until then; 0: never. */
  bonded_until_ms: number; usable_until_ms: number; back_ms: number };
/** Only island_final, bonded (if the person took the risk) and paid mean "hand it over".
 * waiting: fewer than five keepers. unknown_island: five, but nobody here approved them. copied: a cheat. */
export type IslandSaleState = { state: "open" | "waiting" | "island_final" | "bonded" | "unknown_island" | "copied" | "paid" | "closed" }
  | { state: "settling"; until_ms: number };
export type IslandSale = IslandSaleState & { id: Id; amount: Micro; digits: string; votes: number; island: Id | null; lock: Id | null; at_ms: number;
  /** Be online and claim before then. */
  claim_before_ms: number | null;
  /** `island_accept` works until then. */
  bond_until_ms: number | null; copy_proof: boolean };
export type IslandStep = ({ step: "sale" } & IslandSale) | { step: "voted"; lock: Id } | { step: "conflict"; lock: Id } | { step: "noted" };
/** `action` is then a call of a contract; show this instead. waits: it leaves the own safe after 24 hours. note: only on this device. */
export interface Asked { to: string; amount: Micro; note?: string; from_safe: boolean; waits: boolean }
/** confirm: a yes to this very text. wait: nothing is signed before `until_ms`; `wait_start` begins it. */
export interface Notice { code: string; level: "info" | "confirm" | "wait" | "block"; text: string; until_ms?: number }
export interface PocketRules { limit: Micro; large: Micro; stranger_wait_ms: number }
/** `over`: by the network's clock; then `wait_send` and `confirm`. */
export interface WaitView { id: Id; to: string; amount: Micro; why: string; since_ms: number; until_ms: number; over: boolean }
export interface Pocket {
  rules: PocketRules; /** A looser setting and from when it counts. */ next: [PocketRules, number] | null;
  left: Micro; /** The most somebody with this device and its key can take now. */ reach: Micro;
  offline: Micro; spare?: Micro;
  /** The safe that holds the limit; change it there with set_limit. */ contract: Id | null;
  /** Show this one to be paid (bhrv1...): coins never lie outside the safe. */ address: string | null; waits: WaitView[];
}
export interface ImportReport {
  address: string; created_ms: number; new_on_this_device: boolean; payments_added: number; payments_already_here: number;
  unfinished_payments: number; history_entries: number; recovery_secret: boolean;
}
export interface Request { to: string; amount: Micro | null; note: string | null }

/** "phone", "island", "keeper": offline cash, island payments and island keeper of this device. Never copy them to another one. */
export type Slot = "wallet" | "guard" | "phone" | "island" | "keeper";
export type Expect = { kind: "anything" } | { kind: "nothing" } | { kind: "digest"; digest: Uint8Array };
/** What the page provides. */
export interface Host {
  load(slot: Slot): Promise<Uint8Array | null>;
  /** Compare and replace as one step; `digest` hashes the stored bytes. */
  swap(slot: Slot, expect: Expect, bytes: Uint8Array, digest: (b: Uint8Array) => Uint8Array): Promise<"done" | "conflict">;
  /** Only where a counter exists that no backup or restore touches (TPM, "this device only" key store): 0 at first.
   * Without it, or with null, this device cannot be an island keeper. */
  mark?(): Promise<number | null>;
  set_mark?(n: number): Promise<"done">;
  /** null: no complete answer. The request may or may not have arrived. */
  get(path: string): Promise<{ status: number; body: Uint8Array } | null>;
  post(path: string, json: string): Promise<{ status: number; body: Uint8Array } | null>;
  now(): number;
}
/** Every method throws an Error with a stable `code`, for example WRONG_PASSWORD or INSUFFICIENT. */
export interface WalletError extends Error { code: string }
