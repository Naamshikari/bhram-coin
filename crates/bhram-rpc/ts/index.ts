// Generated from crates/bhram-rpc/src/types.rs. Do not edit.
// Update: UPDATE_TS=1 cargo test -p bhram-rpc typescript

/** Micro-BHRAM as a decimal string. 1 BHRAM = 1000000. */
export type Micro = string;

/**
 * The only four words for a payment, everywhere. `draft` exists
 * only inside a wallet; this API never returns it.
 */
export type TxState = "draft" | "pending" | "final" | "refused";
export type Health = "ok" | "syncing" | "alone" | "stalled" | "disk_full" | "failed";
export type Status = { network: string, genesis: string, version: string, health: Health, 
/**
 * One sentence a person can act on.
 */
message: string, height: number, block: string, block_time_ms: number, state_root: string, epoch: number, peers: number, 
/**
 * Highest height a peer claims. Not verified.
 */
claimed_height: number, 
/**
 * First block whose contents are still stored.
 */
first_block: number, pending_txs: number, validator: OwnValidator | null, };
export type OwnValidator = { key: string, 
/**
 * In the set that decides the next block.
 */
active: boolean, 
/**
 * Why this node is not voting, if it is not.
 */
silent_because: string | null, };
export type Genesis = { network: string, hash: string, time_ms: number, epoch_ms: number, validators: Array<GenesisValidator>, 
/**
 * The exact file, as hex.
 */
raw: string, };
export type GenesisValidator = { key: string, owner: string, };
export type Block = { height: number, hash: string, parent: string, time_ms: number, proposer: string, state_root: string, txs: Array<TxSummary>, 
/**
 * Validators whose signatures made it final.
 */
signers: Array<string>, round: number, };
export type TxSummary = { hash: string, kind: string, fee: Micro, amount_out: Micro, };
export type Tx = { hash: string, state: TxState, 
/**
 * Why it was refused, in plain words.
 */
reason: string | null, kind: string, fee: Micro, inputs: Array<Note>, outputs: Array<Note>, height: number | null, time_ms: number | null, 
/**
 * The exact bytes, as hex.
 */
raw: string, };
export type Note = { id: string, owner: string, value: Micro, lock: Lock | null, };

/**
 * A script lock. `raw` is what the wallet code reads.
 */
export type Lock = { kind: string, raw: string, };
export type Notes = { address: string, 
/**
 * The answer is exact as of this block.
 */
height: number, notes: Array<Note>, 
/**
 * Pass as `after` to get the rest.
 */
next: string | null, };
export type History = { address: string, height: number, 
/**
 * Newest first.
 */
items: Array<HistoryItem>, 
/**
 * Pass as `before` to get older ones.
 */
next: string | null, };
export type HistoryKind = "tx" | "vote_reward" | "duty_reward";
export type HistoryItem = { kind: HistoryKind, 
/**
 * Transaction hash, or the note id of a reward.
 */
id: string, height: number, time_ms: number, 
/**
 * Notes of this address that it created and spent.
 */
received: Micro, spent: Micro, };
export type Validators = { height: number, total_weight: Micro, 
/**
 * Weight needed to finish a block: more than two thirds.
 */
quorum: Micro, validators: Array<Validator>, };
export type Validator = { id: string, key: string, owner: string, bond: Micro, 
/**
 * Weight in the set deciding the next block; 0 if not in it.
 */
weight: Micro, banned: boolean, };
export type Supply = { height: number, cap: Micro, issued: Micro, burned: Micro, remaining: Micro, in_notes: Micro, in_bonds: Micro, in_stakes: Micro, insurance: Micro, 
/**
 * Fees collected and rewards not paid out yet.
 */
in_transit: Micro, 
/**
 * The parts above add up to issued minus burned.
 */
balanced: boolean, };
export type Epoch = { height: number, epoch: number, ends_ms: number, length_ms: number, stakes: number, staked: Micro, };
export type Peers = { count: number, 
/**
 * Empty when the API is public.
 */
peers: Array<Peer>, 
/**
 * Give this to someone who wants to connect to this node.
 */
me: string | null, };
export type Peer = { id: string, inbound: boolean, 
/**
 * `null` while the link goes through a relay.
 */
address: string | null, connected_secs: number, 
/**
 * Claimed by the peer.
 */
height: number, rtt_ms: number | null, };

/**
 * `raw` is one signed transaction as hex. Sending the same bytes
 * again is always safe.
 */
export type SubmitTx = { raw: string, };
export type Submitted = { hash: string, state: TxState, reason: string | null, height: number | null, };
export type FeeRequest = { 
/**
 * Size of the transaction, if known.
 */
bytes: number | null, };
export type Fee = { fee: Micro, minimum: Micro, };
export type ErrorBody = { error: ErrorInfo, };
export type ErrorInfo = { 
/**
 * Stable, for programs.
 */
code: string, 
/**
 * For people.
 */
message: string, };
