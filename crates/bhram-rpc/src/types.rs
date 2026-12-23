//! Everything the API says. The TypeScript in `ts/` is generated from
//! this file; a test fails when the two differ.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use ts_rs::TS;

/// Micro-BHRAM. A decimal string in JSON, because JavaScript numbers
/// lose precision above 2^53.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Micro(pub u64);
impl Serialize for Micro {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for Micro {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let plain = !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_digit())
            && (s == "0" || !s.starts_with('0'));
        s.parse()
            .ok()
            .filter(|_| plain)
            .map(Micro)
            .ok_or_else(|| serde::de::Error::custom("amount must be a decimal string"))
    }
}

macro_rules! api {
    ($($(#[$m:meta])* $v:vis $kind:ident $name:ident { $($body:tt)* })*) => { $(
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
        #[serde(rename_all = "snake_case")]
        $(#[$m])*
        $v $kind $name { $($body)* }
    )* };
}

api! {
    /// The only four words for a payment, everywhere. `draft` exists
    /// only inside a wallet; this API never returns it.
    #[derive(Copy)]
    pub enum TxState { Draft, Pending, Final, Refused }

    #[derive(Copy)]
    pub enum Health {
        /// Up to date and connected.
        Ok,
        /// Fetching blocks others already have.
        Syncing,
        /// No other node is reachable.
        Alone,
        /// Connected, but too few validators take part to finish blocks.
        Stalled,
        /// The disk is full. The node stopped writing and voting.
        DiskFull,
        /// Stored data is damaged or a rule was broken; the node stopped.
        Failed,
    }

    pub struct Status {
        pub network: String,
        pub genesis: String,
        pub version: String,
        pub health: Health,
        /// One sentence a person can act on.
        pub message: String,
        pub height: u64,
        pub block: String,
        pub block_time_ms: u64,
        pub state_root: String,
        pub epoch: u64,
        pub peers: u32,
        /// Highest height a peer claims. Not verified.
        pub claimed_height: u64,
        /// First block whose contents are still stored.
        pub first_block: u64,
        pub pending_txs: u32,
        pub validator: Option<OwnValidator>,
        /// Set while the private pool is stopped, at every node alike.
        pub private_pool_stopped: Option<PoolStop>,
        /// Set as soon as one validator votes for the emergency lock or
        /// somebody opens a canary. Offline and island money that is not
        /// claimed when the lock comes is lost: go online and claim.
        pub lock_notice: Option<LockNotice>,
    }
    /// The emergency lock: from its time on only backup keys count.
    pub struct LockNotice {
        /// Decided. It cannot be put off or taken back.
        pub locks_at_ms: Option<u64>,
        /// What validators voted for in this epoch, the heaviest first.
        /// Votes lapse with the epoch.
        pub asks: Vec<LockAsk>,
        /// Weight of all validators. More than two thirds, for one time,
        /// decide.
        pub total: Micro,
        /// Test keys that nobody should be able to sign with, and somebody
        /// did. An Ed25519 one and an MlDsa87 one lock at once.
        pub opened: Vec<String>,
    }
    pub struct LockAsk {
        pub at_ms: u64,
        pub votes: u32,
        pub weight: Micro,
    }
    /// The two independent checkers of private proofs disagreed about
    /// one. Nothing goes in or out of the pool until that is settled;
    /// the money in it stays where it is.
    pub struct PoolStop {
        pub height: u64,
        /// The transaction with the disputed proof.
        pub dispute: String,
        /// The checker that accepted it, while the other refused.
        pub accepted: Checker,
    }
    #[derive(Copy)]
    pub enum Checker { First, Second }
    pub struct OwnValidator {
        pub key: String,
        /// In the set that decides the next block.
        pub active: bool,
        /// Why this node is not voting, if it is not.
        pub silent_because: Option<String>,
        /// The time it voted for in this epoch, for the emergency lock; 0
        /// if it took that vote back.
        pub lock_vote: Option<u64>,
        /// What its bond needs. Missing if it was never bonded or is banned.
        pub need: Option<BondNeed>,
    }

    pub struct Genesis {
        pub network: String,
        pub hash: String,
        pub time_ms: u64,
        pub epoch_ms: u64,
        pub validators: Vec<GenesisValidator>,
        /// The exact file, as hex.
        pub raw: String,
    }
    pub struct GenesisValidator {
        pub key: String,
        pub owner: String,
    }

    pub struct Block {
        pub height: u64,
        pub hash: String,
        pub parent: String,
        pub time_ms: u64,
        pub proposer: String,
        pub state_root: String,
        pub txs: Vec<TxSummary>,
        /// Validators whose signatures made it final.
        pub signers: Vec<String>,
        pub round: u32,
        /// Canonical bytes of the block and of its commit, as hex: all
        /// a wallet needs to check them itself.
        pub raw: String,
        /// Missing for an old block whose certificate was dropped: the
        /// next one that is still here proves it through the hashes.
        pub commit: Option<String>,
    }
    pub struct TxSummary {
        pub hash: String,
        pub kind: String,
        pub fee: Micro,
        pub amount_out: Micro,
    }

    pub struct Tx {
        pub hash: String,
        pub state: TxState,
        /// Why it was refused, in plain words.
        pub reason: Option<String>,
        pub kind: String,
        pub fee: Micro,
        pub inputs: Vec<Note>,
        pub outputs: Vec<Note>,
        pub height: Option<u64>,
        pub time_ms: Option<u64>,
        /// The exact bytes, as hex.
        pub raw: String,
    }
    pub struct Note {
        pub id: String,
        pub owner: String,
        pub value: Micro,
        pub lock: Option<Lock>,
    }
    /// A script lock. `raw` is what the wallet code reads.
    pub struct Lock {
        pub kind: String,
        pub raw: String,
    }

    pub struct Notes {
        pub address: String,
        /// The answer is exact as of this block.
        pub height: u64,
        pub notes: Vec<Note>,
        /// Pass as `after` to get the rest.
        pub next: Option<String>,
    }
    pub struct History {
        pub address: String,
        pub height: u64,
        /// Newest first.
        pub items: Vec<HistoryItem>,
        /// Pass as `before` to get older ones.
        pub next: Option<String>,
    }
    #[derive(Copy)]
    pub enum HistoryKind { Tx, VoteReward, DutyReward, ModulePayout }
    pub struct HistoryItem {
        pub kind: HistoryKind,
        /// Transaction hash, or the note id of a payout.
        pub id: String,
        pub height: u64,
        pub time_ms: u64,
        /// Notes of this address that it created and spent.
        pub received: Micro,
        pub spent: Micro,
    }

    /// The set that decides block `height`.
    pub struct Validators {
        pub height: u64,
        pub total_weight: Micro,
        /// Weight needed to finish a block: more than two thirds.
        pub quorum: Micro,
        pub validators: Vec<Validator>,
        /// Canonical bytes of the set, as hex. Their hash is
        /// `next_validators` in the header before `height`.
        pub raw: String,
    }
    pub struct Validator {
        pub id: String,
        pub key: String,
        pub owner: String,
        /// Missing for a past height, where only the set is known.
        pub bond: Option<Micro>,
        /// Weight in this set; 0 if bonded but not in it.
        pub weight: Micro,
        pub banned: bool,
        /// Its leader chain. More bond has to name the same one. Missing
        /// for a past height.
        pub chain: Option<BondChain>,
        /// Missing for a past height and for a banned one.
        pub need: Option<BondNeed>,
    }
    /// One bond against the minimum, now and at its next rise. The dates
    /// of the rise are forecasts.
    pub struct BondNeed {
        /// 0 for a starter while the start lasts.
        pub minimum: Micro,
        /// Missing now.
        pub short: Micro,
        /// The minimum rose and this bond met only the old one: it counts
        /// until then.
        pub counts_until_ms: Option<u64>,
        pub next: Option<NextMinimum>,
        /// Whether its owner should act.
        pub due: Option<Due>,
    }
    pub struct NextMinimum {
        pub minimum: Micro,
        /// Missing then, with today's bond.
        pub short: Micro,
        pub earliest_ms: u64,
        /// If as many validators as now go on voting. Missing if that is
        /// more than a hundred years away.
        pub about_ms: Option<u64>,
    }
    #[derive(Copy)]
    pub enum Due {
        /// Too small already.
        Now,
        /// Too small at the next rise, expected within six months.
        Soon,
    }

    #[derive(Copy)]
    pub enum PositionKind {
        /// Locked by the owner and earning; can be asked back.
        Stake,
        Bond,
        /// On its way back; ready at `ready_ms`.
        Unbonding,
    }
    pub struct Position {
        pub kind: PositionKind,
        /// Stake id, validator id or release id: what the matching
        /// transaction names.
        pub id: String,
        pub amount: Micro,
        pub ready_epoch: Option<u64>,
        /// Not before this time, and not before that epoch opened.
        pub ready_ms: Option<u64>,
        /// Stakes only: this epoch's question, with the answer built
        /// from this node's stored history, ready to be signed.
        pub duty: Option<Duty>,
        /// Bonds only: the leader chain registered for this validator.
        /// Adding to the bond must repeat it.
        pub chain: Option<BondChain>,
    }
    pub struct BondChain {
        pub number: u32,
        pub first_height: u64,
    }
    pub struct Duty {
        pub epoch: u64,
        /// Already answered in this epoch.
        pub done: bool,
        pub answer: Option<String>,
    }
    pub struct Positions {
        pub address: String,
        pub height: u64,
        pub positions: Vec<Position>,
        /// Faucet draws so far: the nonce of the next one.
        pub faucet_turns: u64,
    }

    /// Proof that a note is unspent in the state of block `height`.
    pub struct NoteProof {
        pub id: String,
        pub height: u64,
        /// Compare with the header of that block after checking its
        /// commit; the proof means nothing without that.
        pub state_root: String,
        /// Canonical bytes, as hex.
        pub raw: String,
    }

    /// One record of a ledger module, proved against the state root in
    /// the header of block `height`. Check that block's commit first.
    pub struct ModuleProof {
        pub height: u64,
        /// Canonical bytes, as hex.
        pub raw: String,
    }

    /// An unspent note of an asset that a contract made.
    pub struct AssetNote {
        pub id: String,
        pub asset: String,
        /// The asset's smallest units, as a decimal string.
        pub units: String,
    }
    /// In the order of their ids.
    pub struct AssetNotes {
        pub notes: Vec<AssetNote>,
        /// Give this as `after` for the rest.
        pub next: Option<String>,
    }
    /// Open contracts whose terms name an address, whoever started them.
    pub struct Contracts {
        pub contracts: Vec<String>,
        /// Give this as `after` for the rest. A page can be empty and still
        /// have one.
        pub next: Option<String>,
    }
    /// A zone, see docs/ZONES2.md.
    pub struct Zone {
        pub id: String,
        /// All coins in it.
        pub reserve: Micro,
        pub steps: u64,
        pub opened: u64,
        /// Coins and payments that wait at its door.
        pub waiting: u64,
        /// Witnesses with a full bond now.
        pub witnesses: u32,
        /// Its witnesses are late or gone: anybody may make its steps.
        pub open_to_all: bool,
        /// Whose turn it is.
        pub turn: Option<String>,
        /// This node keeps its coins and can answer about them.
        pub kept: bool,
    }
    pub struct Zones { pub zones: Vec<Zone> }
    /// Which places of the zone's hash tree to open: the coins of this
    /// address, and these note ids whether they are there or not.
    pub struct ZoneAskTree { pub address: String, pub ids: Vec<String> }
    /// `tree` is the zone's hash tree with those places opened; it hashes to the root in the zone's record, which
    /// `/v1/module/3/record/{key}/proof` proves.
    pub struct ZoneNotes { pub zone: String, pub root: String, pub tree: String }
    /// A payment inside a zone. `state`: `waiting`, `final`, `refused`,
    /// `unknown`.
    pub struct ZoneTx { pub state: String, pub height: Option<u64>, pub time_ms: u64 }
    /// Who signs the step and who gets what is left of its fees.
    pub struct ZoneAuthor { pub author: String, pub payee: String }
    /// A main transaction to be signed by the author, and sent.
    pub struct ZoneStep { pub raw: String }
    /// `raw` is a transaction with a contract call, signed or not;
    /// `signers` are the addresses that will sign it.
    pub struct TryRun { pub raw: String, pub signers: Vec<String> }
    pub struct AssetChange {
        pub account: String,
        /// All zeros: BHRAM.
        pub asset: String,
        /// Smallest units as a decimal string, below zero if it gives.
        pub units: String,
    }
    /// What a call would do now. Nothing is kept or sent on.
    pub struct Tried {
        pub fee: Micro,
        pub changes: Vec<AssetChange>,
    }
    /// Payments of the private pool in chain order, for wallets that
    /// look for their own. A wallet asks for all of them, so a node
    /// learns nothing from the question. The pool's record on the chain
    /// carries a running hash, so nothing can be left out unnoticed.
    pub struct PrivateFeed {
        /// Payments of the pool so far.
        pub count: u64,
        /// Those after the first `after`.
        pub items: Vec<PrivatePayment>,
    }
    pub struct PrivatePayment {
        pub height: u64,
        pub time_ms: u64,
        /// The transaction it came in.
        pub tx: String,
        /// The payment without its proof, canonical bytes as hex.
        pub raw: String,
    }

    /// Whether the rights of an address are passing, or have passed, to
    /// another by recovery with the backup key.
    pub struct Recovery {
        pub address: String,
        pub height: u64,
        /// A recovery still inside its waiting time. The normal keys can
        /// cancel it until then.
        pub waiting: Option<WaitingRecovery>,
        /// Who holds the rights now; the address itself if nobody else.
        pub heir: String,
        /// What the ledger says about this address, a missing recovery
        /// included, proved against the state root in the header of
        /// block `height`. Canonical bytes, as hex.
        pub raw: String,
    }
    pub struct WaitingRecovery {
        pub new_owner: String,
        /// From this block time on it is in force.
        pub at_ms: u64,
    }

    /// That the chain contains a block of a finished epoch, proved
    /// against the state root in the header of block `height`.
    pub struct BlockProof {
        pub height: u64,
        /// Canonical bytes, as hex.
        pub raw: String,
    }

    /// What a wallet has registered for offline cash. Ids as hex.
    pub struct OfflineAccount {
        pub account: String,
        pub devices: Vec<String>,
        /// Newest first.
        pub lots: Vec<String>,
        /// There are more than fit in one answer.
        pub more: bool,
    }
    /// A wallet or phone that was proved to have copied a note.
    pub struct OfflineFlag {
        /// Key of the ledger record that says so; prove it with
        /// `/v1/module/2/record/{key}/proof`.
        pub key: String,
        /// Address of the wallet or the phone.
        pub who: String,
    }
    /// In key order.
    pub struct OfflineFlags {
        pub flags: Vec<OfflineFlag>,
        /// Give this as `after` for the rest.
        pub next: Option<String>,
    }

    pub struct Supply {
        pub height: u64,
        pub cap: Micro,
        pub issued: Micro,
        pub burned: Micro,
        pub remaining: Micro,
        pub in_notes: Micro,
        pub in_bonds: Micro,
        pub in_stakes: Micro,
        pub in_private_pool: Micro,
        pub in_offline: Micro,
        pub in_zones: Micro,
        /// Held by contracts, storage deposits included.
        pub in_programs: Micro,
        /// Island notes and keepers' bonds.
        pub in_islands: Micro,
        pub insurance: Micro,
        /// Fees collected in the present epoch.
        pub fees: Micro,
        /// The parts above add up to issued minus burned.
        pub balanced: bool,
    }

    pub struct Epoch {
        pub height: u64,
        pub epoch: u64,
        pub ends_ms: u64,
        pub length_ms: u64,
        pub stakes: u32,
        pub staked: Micro,
    }

    pub struct Peers {
        pub count: u32,
        /// Empty when the API is public.
        pub peers: Vec<Peer>,
        /// Give this to someone who wants to connect to this node.
        pub me: Option<String>,
    }
    pub struct Peer {
        pub id: String,
        pub inbound: bool,
        /// `null` while the link goes through a relay.
        pub address: Option<String>,
        pub connected_secs: u64,
        /// Claimed by the peer.
        pub height: u64,
        pub rtt_ms: Option<u64>,
    }

    /// `raw` is one signed transaction as hex. Sending the same bytes
    /// again is always safe.
    pub struct SubmitTx { pub raw: String }
    pub struct Submitted {
        pub hash: String,
        pub state: TxState,
        pub reason: Option<String>,
        pub height: Option<u64>,
    }

    pub struct FeeRequest {
        /// Size of the transaction, if known.
        pub bytes: Option<u32>,
    }
    pub struct Fee {
        pub fee: Micro,
        pub minimum: Micro,
    }

    /// What this node saw happen, oldest first. Only on this computer's
    /// own node, only from memory, gone after a restart. Payments are
    /// named only if they were handed in through this API.
    pub struct Events {
        /// The `after` for the next question.
        pub next: u64,
        /// Some events before these were missed (too long ago, or the
        /// node restarted): read the present state again.
        pub gap: bool,
        pub events: Vec<Event>,
    }
    pub struct Event {
        pub seq: u64,
        /// This computer's clock when the node saw it.
        pub ms: u64,
        #[serde(flatten)]
        pub what: EventKind,
    }
    #[serde(tag = "kind")]
    pub enum EventKind {
        /// Put into the queue of so many peers. `quiet`: the first leg,
        /// to one peer that passes it on, so nobody knows its origin.
        TxHanded { tx: String, peers: u32, quiet: bool },
        /// Another peer brought it: it is out in the open.
        TxSeenBack { tx: String },
        /// A genuine proposal. `txs` lists own payments in it.
        Proposed { height: u64, round: u32, proposer: String, block: String, txs: Vec<String> },
        /// A genuine vote, once each. Votes that never came here are
        /// not shown, so there may be fewer than were given.
        /// `step` is "prevote" or "precommit"; no `block` means "none
        /// in this round".
        Vote { height: u64, round: u32, step: String, validator: String, weight: Micro, block: Option<String> },
        /// The votes seen for one block passed two thirds.
        Quorum { height: u64, round: u32, step: String, weight: Micro, needed: Micro, total: Micro },
        /// Stored for good. `took_ms`: from handing it in, for the own
        /// payment in it that waited longest. `round` is missing where a
        /// finished block came without its certificate.
        Final { height: u64, round: Option<u32>, block: String, txs: Vec<String>, took_ms: Option<u64> },
        /// This node moved past a round that decided nothing.
        RoundFailed { height: u64, round: u32 },
        PeerJoined { id: String, inbound: bool },
        PeerLeft { id: String },
    }

    pub struct ErrorBody { pub error: ErrorInfo }
    pub struct ErrorInfo {
        /// Stable, for programs.
        pub code: String,
        /// For people.
        pub message: String,
    }
}
impl TS for Micro {
    type WithoutGenerics = Self;
    type OptionInnerType = Self;
    fn name(_: &ts_rs::Config) -> String {
        "Micro".into()
    }
    fn inline(_: &ts_rs::Config) -> String {
        "string".into()
    }
    fn decl(_: &ts_rs::Config) -> String {
        "type Micro = string;".into()
    }
}

/// The whole TypeScript file.
pub fn typescript() -> String {
    let cfg = ts_rs::Config::default().with_large_int("number");
    let mut out = String::from(
        "// Generated from crates/bhram-rpc/src/types.rs. Do not edit.\n\
         // Update: UPDATE_TS=1 cargo test -p bhram-rpc typescript\n\n\
         /** Micro-BHRAM as a decimal string. 1 BHRAM = 1000000. */\n\
         export type Micro = string;\n",
    );
    macro_rules! emit { ($($t:ty),* $(,)?) => { $(
        if let Some(d) = <$t as TS>::docs() { out.push('\n'); out.push_str(d.trim_end()); out.push('\n'); }
        out.push_str("export ");
        out.push_str(&<$t as TS>::decl(&cfg));
        out.push('\n');
    )* } }
    emit!(
        TxState, Health, Status, OwnValidator, PoolStop, Checker, Genesis, GenesisValidator, Block, TxSummary, Tx,
        Note, Lock, Notes, History, HistoryKind, HistoryItem, Validators, Validator,
        PositionKind, Position, BondChain, Duty, Positions, NoteProof, ModuleProof, BlockProof,
        OfflineAccount, OfflineFlag, OfflineFlags, AssetNote, AssetNotes, Contracts, TryRun, AssetChange, Tried,
        Zone, Zones, ZoneAskTree, ZoneNotes, ZoneTx, ZoneAuthor, ZoneStep,
        PrivateFeed, PrivatePayment, Recovery,
        WaitingRecovery, Supply,
        Epoch, Peers, Peer, SubmitTx, Submitted, FeeRequest, Fee, Events, Event, EventKind, ErrorBody, ErrorInfo,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_strings_and_nothing_else() {
        let big = Micro(369_000_000_000_000);
        assert_eq!(serde_json::to_string(&big).unwrap(), "\"369000000000000\"");
        assert_eq!(serde_json::from_str::<Micro>("\"0\"").unwrap(), Micro(0));
        for bad in ["5", "\"\"", "\"-1\"", "\"+1\"", "\"01\"", "\"1.0\"", "\"1e3\"", "\" 1\"",
            "\"99999999999999999999\"", "null"] {
            assert!(serde_json::from_str::<Micro>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn typescript_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/ts/index.ts");
        let want = typescript();
        if std::env::var_os("UPDATE_TS").is_some() {
            std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/ts")).unwrap();
            std::fs::write(path, &want).unwrap();
        }
        let have = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(have, want, "run with UPDATE_TS=1");
        // The names in the file are the names on the wire.
        for (ts, json) in [
            ("TxState", serde_json::to_string(&TxState::Refused).unwrap()),
            ("Health", serde_json::to_string(&Health::DiskFull).unwrap()),
            ("HistoryKind", serde_json::to_string(&HistoryKind::VoteReward).unwrap()),
        ] {
            let line = want.lines().find(|l| l.contains(&format!("type {ts} ="))).unwrap();
            assert!(line.contains(&json), "{line} lacks {json}");
        }
        assert!(!want.contains("bigint") && !want.contains("any"));
    }
}
