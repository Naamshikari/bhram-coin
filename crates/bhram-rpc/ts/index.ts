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
first_block: number, pending_txs: number, validator: OwnValidator | null, 
/**
 * Set while the private pool is stopped, at every node alike.
 */
private_pool_stopped: PoolStop | null, 
/**
 * Set as soon as one validator votes for the emergency lock or
 * somebody opens a canary. Offline and island money that is not
 * claimed when the lock comes is lost: go online and claim.
 */
lock_notice: LockNotice | null, };
export type OwnValidator = { key: string, 
/**
 * In the set that decides the next block.
 */
active: boolean, 
/**
 * Why this node is not voting, if it is not.
 */
silent_because: string | null, 
/**
 * The time it voted for in this epoch, for the emergency lock; 0
 * if it took that vote back.
 */
lock_vote: number | null, 
/**
 * What its bond needs. Missing if it was never bonded or is banned.
 */
need: BondNeed | null, };

/**
 * The two independent checkers of private proofs disagreed about
 * one. Nothing goes in or out of the pool until that is settled;
 * the money in it stays where it is.
 */
export type PoolStop = { height: number, 
/**
 * The transaction with the disputed proof.
 */
dispute: string, 
/**
 * The checker that accepted it, while the other refused.
 */
accepted: Checker, };
export type Checker = "first" | "second";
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
signers: Array<string>, round: number, 
/**
 * Canonical bytes of the block and of its commit, as hex: all
 * a wallet needs to check them itself.
 */
raw: string, 
/**
 * Missing for an old block whose certificate was dropped: the
 * next one that is still here proves it through the hashes.
 */
commit: string | null, };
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
export type HistoryKind = "tx" | "vote_reward" | "duty_reward" | "module_payout";
export type HistoryItem = { kind: HistoryKind, 
/**
 * Transaction hash, or the note id of a payout.
 */
id: string, height: number, time_ms: number, 
/**
 * Notes of this address that it created and spent.
 */
received: Micro, spent: Micro, };

/**
 * The set that decides block `height`.
 */
export type Validators = { height: number, total_weight: Micro, 
/**
 * Weight needed to finish a block: more than two thirds.
 */
quorum: Micro, validators: Array<Validator>, 
/**
 * Canonical bytes of the set, as hex. Their hash is
 * `next_validators` in the header before `height`.
 */
raw: string, };
export type Validator = { id: string, key: string, owner: string, 
/**
 * Missing for a past height, where only the set is known.
 */
bond: Micro | null, 
/**
 * Weight in this set; 0 if bonded but not in it.
 */
weight: Micro, banned: boolean, 
/**
 * Its leader chain. More bond has to name the same one. Missing
 * for a past height.
 */
chain: BondChain | null, 
/**
 * Missing for a past height and for a banned one.
 */
need: BondNeed | null, };
export type PositionKind = "stake" | "bond" | "unbonding";
export type Position = { kind: PositionKind, 
/**
 * Stake id, validator id or release id: what the matching
 * transaction names.
 */
id: string, amount: Micro, ready_epoch: number | null, 
/**
 * Not before this time, and not before that epoch opened.
 */
ready_ms: number | null, 
/**
 * Stakes only: this epoch's question, with the answer built
 * from this node's stored history, ready to be signed.
 */
duty: Duty | null, 
/**
 * Bonds only: the leader chain registered for this validator.
 * Adding to the bond must repeat it.
 */
chain: BondChain | null, };
export type BondChain = { number: number, first_height: number, };
export type Duty = { epoch: number, 
/**
 * Already answered in this epoch.
 */
done: boolean, answer: string | null, };
export type Positions = { address: string, height: number, positions: Array<Position>, 
/**
 * Faucet draws so far: the nonce of the next one.
 */
faucet_turns: number, };

/**
 * Proof that a note is unspent in the state of block `height`.
 */
export type NoteProof = { id: string, height: number, 
/**
 * Compare with the header of that block after checking its
 * commit; the proof means nothing without that.
 */
state_root: string, 
/**
 * Canonical bytes, as hex.
 */
raw: string, };

/**
 * One record of a ledger module, proved against the state root in
 * the header of block `height`. Check that block's commit first.
 */
export type ModuleProof = { height: number, 
/**
 * Canonical bytes, as hex.
 */
raw: string, };

/**
 * That the chain contains a block of a finished epoch, proved
 * against the state root in the header of block `height`.
 */
export type BlockProof = { height: number, 
/**
 * Canonical bytes, as hex.
 */
raw: string, };

/**
 * What a wallet has registered for offline cash. Ids as hex.
 */
export type OfflineAccount = { account: string, devices: Array<string>, 
/**
 * Newest first.
 */
lots: Array<string>, 
/**
 * There are more than fit in one answer.
 */
more: boolean, };

/**
 * A wallet or phone that was proved to have copied a note.
 */
export type OfflineFlag = { 
/**
 * Key of the ledger record that says so; prove it with
 * `/v1/module/2/record/{key}/proof`.
 */
key: string, 
/**
 * Address of the wallet or the phone.
 */
who: string, };

/**
 * In key order.
 */
export type OfflineFlags = { flags: Array<OfflineFlag>, 
/**
 * Give this as `after` for the rest.
 */
next: string | null, };

/**
 * An unspent note of an asset that a contract made.
 */
export type AssetNote = { id: string, asset: string, 
/**
 * The asset's smallest units, as a decimal string.
 */
units: string, };

/**
 * In the order of their ids.
 */
export type AssetNotes = { notes: Array<AssetNote>, 
/**
 * Give this as `after` for the rest.
 */
next: string | null, };

/**
 * Open contracts whose terms name an address, whoever started them.
 */
export type Contracts = { contracts: Array<string>, 
/**
 * Give this as `after` for the rest. A page can be empty and still
 * have one.
 */
next: string | null, };

/**
 * `raw` is a transaction with a contract call, signed or not;
 * `signers` are the addresses that will sign it.
 */
export type TryRun = { raw: string, signers: Array<string>, };
export type AssetChange = { account: string, 
/**
 * All zeros: BHRAM.
 */
asset: string, 
/**
 * Smallest units as a decimal string, below zero if it gives.
 */
units: string, };

/**
 * What a call would do now. Nothing is kept or sent on.
 */
export type Tried = { fee: Micro, changes: Array<AssetChange>, };

/**
 * A zone, see docs/ZONES2.md.
 */
export type Zone = { id: string, 
/**
 * All coins in it.
 */
reserve: Micro, steps: number, opened: number, 
/**
 * Coins and payments that wait at its door.
 */
waiting: number, 
/**
 * Witnesses with a full bond now.
 */
witnesses: number, 
/**
 * Its witnesses are late or gone: anybody may make its steps.
 */
open_to_all: boolean, 
/**
 * Whose turn it is.
 */
turn: string | null, 
/**
 * This node keeps its coins and can answer about them.
 */
kept: boolean, };
export type Zones = { zones: Array<Zone>, };

/**
 * Which places of the zone's hash tree to open: the coins of this
 * address, and these note ids whether they are there or not.
 */
export type ZoneAskTree = { address: string, ids: Array<string>, };

/**
 * `tree` is the zone's hash tree with those places opened; it hashes to the root in the zone's record, which
 * `/v1/module/3/record/{key}/proof` proves.
 */
export type ZoneNotes = { zone: string, root: string, tree: string, };

/**
 * A payment inside a zone. `state`: `waiting`, `final`, `refused`,
 * `unknown`.
 */
export type ZoneTx = { state: string, height: number | null, time_ms: number, };

/**
 * Who signs the step and who gets what is left of its fees.
 */
export type ZoneAuthor = { author: string, payee: string, };

/**
 * A main transaction to be signed by the author, and sent.
 */
export type ZoneStep = { raw: string, };

/**
 * Payments of the private pool in chain order, for wallets that
 * look for their own. A wallet asks for all of them, so a node
 * learns nothing from the question. The pool's record on the chain
 * carries a running hash, so nothing can be left out unnoticed.
 */
export type PrivateFeed = { 
/**
 * Payments of the pool so far.
 */
count: number, 
/**
 * Those after the first `after`.
 */
items: Array<PrivatePayment>, };
export type PrivatePayment = { height: number, time_ms: number, 
/**
 * The transaction it came in.
 */
tx: string, 
/**
 * The payment without its proof, canonical bytes as hex.
 */
raw: string, };

/**
 * Whether the rights of an address are passing, or have passed, to
 * another by recovery with the backup key.
 */
export type Recovery = { address: string, height: number, 
/**
 * A recovery still inside its waiting time. The normal keys can
 * cancel it until then.
 */
waiting: WaitingRecovery | null, 
/**
 * Who holds the rights now; the address itself if nobody else.
 */
heir: string, 
/**
 * What the ledger says about this address, a missing recovery
 * included, proved against the state root in the header of
 * block `height`. Canonical bytes, as hex.
 */
raw: string, };
export type WaitingRecovery = { new_owner: string, 
/**
 * From this block time on it is in force.
 */
at_ms: number, };
export type Supply = { height: number, cap: Micro, issued: Micro, burned: Micro, remaining: Micro, in_notes: Micro, in_bonds: Micro, in_stakes: Micro, in_private_pool: Micro, in_offline: Micro, in_zones: Micro, 
/**
 * Held by contracts, storage deposits included.
 */
in_programs: Micro, 
/**
 * Island notes and keepers' bonds.
 */
in_islands: Micro, insurance: Micro, 
/**
 * Fees collected in the present epoch.
 */
fees: Micro, 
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

/**
 * What this node saw happen, oldest first. Only on this computer's
 * own node, only from memory, gone after a restart. Payments are
 * named only if they were handed in through this API.
 */
export type Events = { 
/**
 * The `after` for the next question.
 */
next: number, 
/**
 * Some events before these were missed (too long ago, or the
 * node restarted): read the present state again.
 */
gap: boolean, events: Array<Event>, };
export type Event = { seq: number, 
/**
 * This computer's clock when the node saw it.
 */
ms: number, } & ({ "kind": "tx_handed", tx: string, peers: number, quiet: boolean, } | { "kind": "tx_seen_back", tx: string, } | { "kind": "proposed", height: number, round: number, proposer: string, block: string, txs: Array<string>, } | { "kind": "vote", height: number, round: number, step: string, validator: string, weight: Micro, block: string | null, } | { "kind": "quorum", height: number, round: number, step: string, weight: Micro, needed: Micro, total: Micro, } | { "kind": "final", height: number, round: number | null, block: string, txs: Array<string>, took_ms: number | null, } | { "kind": "round_failed", height: number, round: number, } | { "kind": "peer_joined", id: string, inbound: boolean, } | { "kind": "peer_left", id: string, });
export type EventKind = { "kind": "tx_handed", tx: string, peers: number, quiet: boolean, } | { "kind": "tx_seen_back", tx: string, } | { "kind": "proposed", height: number, round: number, proposer: string, block: string, txs: Array<string>, } | { "kind": "vote", height: number, round: number, step: string, validator: string, weight: Micro, block: string | null, } | { "kind": "quorum", height: number, round: number, step: string, weight: Micro, needed: Micro, total: Micro, } | { "kind": "final", height: number, round: number | null, block: string, txs: Array<string>, took_ms: number | null, } | { "kind": "round_failed", height: number, round: number, } | { "kind": "peer_joined", id: string, inbound: boolean, } | { "kind": "peer_left", id: string, };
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
