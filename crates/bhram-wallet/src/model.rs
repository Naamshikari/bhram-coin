//! What the wallet remembers and what it asks of the chain.
use crate::error::{Result, WalletError};
use crate::programs::{AssetHeld, AssetName, CodeChange, Order};
use crate::pool::{FeedItem, Pool, PoolState, Record};
use crate::words::Secret;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

/// A 32-byte note, transaction or position id, hex in JSON.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Id(pub [u8; 32]);

impl core::fmt::Display for Id {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result { f.write_str(&hex::encode(self.0)) }
}
impl core::fmt::Debug for Id {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result { write!(f, "{self}") }
}
impl core::str::FromStr for Id {
    type Err = ();
    fn from_str(s: &str) -> core::result::Result<Self, ()> {
        hex::decode(s).ok().and_then(|v| v.try_into().ok()).map(Self).ok_or(())
    }
}
impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> core::result::Result<S::Ok, S::Error> { s.collect_str(self) }
}
impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> core::result::Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(|()| serde::de::Error::custom("32 bytes of hex expected"))
    }
}

/// Everything a person can ask the wallet to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// `note` stays on this device; the chain never sees it.
    Send { to: String, #[serde(with = "crate::amount::micro")] amount: u64, #[serde(default, skip_serializing_if = "Option::is_none")] note: Option<String> },
    Stake { #[serde(with = "crate::amount::micro")] amount: u64 },
    Unstake { position: Id },
    /// Put money behind the validator that belongs to these words.
    Bond { #[serde(with = "crate::amount::micro")] amount: u64 },
    /// `position`: the bond, if it is not behind the validator of these
    /// words.
    Unbond { #[serde(with = "crate::amount::micro")] amount: u64, #[serde(default, skip_serializing_if = "Option::is_none")] position: Option<Id> },
    /// Take out a stake or bond whose waiting time is over.
    Withdraw { position: Id },
    /// Free test money. Only exists on the test network.
    Faucet { #[serde(with = "crate::amount::micro")] amount: u64 },
    /// Pay into a BHRAM Script template.
    LockUp { template: Template, #[serde(with = "crate::amount::micro")] amount: u64, #[serde(default, skip_serializing_if = "Option::is_none")] note: Option<String> },
    /// Take money out of a template, to yourself or straight to `to`.
    Release { note: Id, how: Unlock, #[serde(default, skip_serializing_if = "Option::is_none")] to: Option<String> },
    /// Join small notes into one.
    Combine {},
    /// Move money into the private pool, to your own private address.
    PrivateIn { #[serde(with = "crate::amount::micro")] amount: u64 },
    /// Pay a private address (bhrp1...) out of private money.
    PrivateSend { to: String, #[serde(with = "crate::amount::micro")] amount: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")] note: Option<String> },
    /// Take private money out, to yourself or straight to `to`.
    PrivateOut { #[serde(with = "crate::amount::micro")] amount: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")] to: Option<String> },
    /// Join the two smallest private notes.
    PrivateCombine {},
    /// Money that backs offline notes. The first deposit opens the account
    /// and starts its seven days.
    OfflineDeposit { #[serde(with = "crate::amount::micro")] amount: u64 },
    OfflineWithdraw { #[serde(with = "crate::amount::micro")] amount: u64 },
    /// Let this device pay offline. `evidence`: what its security chip
    /// says about itself, hex.
    OfflineRegister { #[serde(default, skip_serializing_if = "Option::is_none")] evidence: Option<String> },
    /// Make an offline note on this device, ready to be given.
    OfflineMake { #[serde(with = "crate::amount::micro")] amount: u64 },
    /// Show a received note to the chain and be paid after the waiting
    /// time, or take back one of our own that was never given.
    OfflineClaim { note: Id },
    /// Name seven keepers for a new island. Each puts up `bond`; notes
    /// locked to it may be worth `cap` together; keepers get `fee_ppm`
    /// millionths of a note they sign.
    IslandOpen { keepers: Vec<String>, #[serde(with = "crate::amount::micro")] bond: u64,
        #[serde(with = "crate::amount::micro")] cap: u64, #[serde(default)] fee_ppm: u32 },
    /// Take a seat with this device's keeper key. `approvals`: five, if
    /// the island had seven keepers before.
    IslandJoin { island: Id, seat: u8, #[serde(default, skip_serializing_if = "Vec::is_empty")] approvals: Vec<String> },
    /// Give the seat up. The bond comes back after its waiting time.
    IslandLeave { keeper: String },
    /// Take out what a keeper earned, and its bond when that is free.
    IslandCollect { keeper: String },
    /// Lock a note to an island, to be paid with this device. `fallback`:
    /// put up five times its value, so that it can also be paid when fewer
    /// than five keepers are there. `minutes`: how long it can be paid.
    IslandLock { island: Id, #[serde(with = "crate::amount::micro")] amount: u64, #[serde(default)] fallback: bool, minutes: u32 },
    /// Show a received payment to the chain.
    IslandClaim { sale: Id },
    /// Show the chain that a payer signed one note away twice.
    IslandReport { sale: Id },
    /// Hand the wallet `from` over to this one with its backup key. Needs
    /// its words, so it is prepared with `prepare_recovery`.
    Recover { from: String },
    /// Stop somebody from taking this wallet over with its backup key.
    CancelRecovery {},
    /// Bring the ordinary money of a recovered wallet here.
    Collect { from: String },
    /// Publish the code of a contract, hex. It can never be removed.
    ProgramPublish { package: String },
    /// Start a contract from published code. `assets`: one for each asset
    /// the code leaves open. `values`: one text for each parameter.
    /// `budget`: BHRAM the call may touch; the rest comes straight back.
    /// `with`: other wallets that have to sign too, by their name in the
    /// contract. Then nothing is sent before they did.
    ProgramStart { package: Id, #[serde(default, skip_serializing_if = "Vec::is_empty")] assets: Vec<Id>, values: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::amount::micro_option")] budget: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")] with: Vec<String> },
    /// Call an action of a contract. `slip_bps`: how much worse than shown
    /// it may turn out, in hundredths of a percent.
    ProgramCall { contract: Id, call: String, values: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::amount::micro_option")] budget: Option<u64>,
        #[serde(default)] slip_bps: u16, #[serde(default, skip_serializing_if = "Vec::is_empty")] with: Vec<String> },
    /// Change the code of a contract that allows it.
    ProgramUpgrade { contract: Id, change: CodeChange },
    /// Pay an asset that a contract created. `units`: its smallest units.
    AssetSend { asset: Id, #[serde(with = "crate::amount::micro")] units: u64, to: String },
    /// Give up on an unfinished payment by spending the same money back to
    /// yourself. Only one of the two can ever become final.
    Cancel { payment: Id },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "template", rename_all = "snake_case", deny_unknown_fields)]
pub enum Template {
    /// `to` can use the money from this moment on.
    Timelock { to: String, unlock_at_ms: u64 },
    /// `to` can take it with the secret behind `hash` (SHA3-256); from
    /// `refund_at_ms` on it goes back to `refund_to` (default: you).
    Hashlock { to: String, hash: Id, #[serde(default, skip_serializing_if = "Option::is_none")] refund_to: Option<String>, refund_at_ms: u64 },
    /// Any `needed` of the members together.
    MultiKey { needed: u8, members: Vec<String> },
    /// `to` may take up to `limit` per period; the rest stays locked.
    Allowance { to: String, #[serde(with = "crate::amount::micro")] limit: u64, period_ms: u64, revocable: bool,
        /// End of the budget; then you can take back what is left.
        #[serde(default, skip_serializing_if = "Option::is_none")] expires_at_ms: Option<u64>,
        /// Only these can be paid from it. Empty: anyone.
        #[serde(default, skip_serializing_if = "Vec::is_empty")] payees: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum Unlock {
    /// Your signature is enough: a timelock that has run out, or taking
    /// back a revocable allowance.
    Key,
    Claim { preimage: String },
    Refund,
    Draw { #[serde(with = "crate::amount::micro")] amount: u64 },
}

impl Action {
    /// Value that leaves the wallet's free notes, besides the fee.
    pub fn amount(&self) -> u64 {
        match self {
            Self::Send { amount, .. } | Self::Stake { amount } | Self::Bond { amount }
            | Self::LockUp { amount, .. } | Self::PrivateIn { amount } | Self::PrivateSend { amount, .. }
            | Self::PrivateOut { amount, .. } | Self::OfflineDeposit { amount } | Self::OfflineMake { amount }
            | Self::IslandLock { amount, .. } => *amount,
            _ => 0,
        }
    }
}

/// A note paid to this wallet, proven to be in a certified block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteFact {
    pub id: Id,
    #[serde(with = "crate::amount::micro")]
    pub value: u64,
    pub height: u64,
    /// Script lock in the chain's own encoding, hex.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub lock: Option<String>,
    /// Address the note belongs to, if that is not this wallet: a shared or
    /// refundable note this wallet has a say in.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub owner: Option<String>,
    /// True: seen in a certified transaction, or proven against the state
    /// of a certified block. False: only the node says so; never spent.
    #[serde(default = "yes")] pub proven: bool,
    /// How often it was held and set free again; a payment names it. The
    /// node says so: a wrong one only makes the payment void.
    #[serde(default, skip_serializing_if = "none")] pub version: u32,
}
fn none(v: &u32) -> bool { *v == 0 }
fn yes() -> bool { true }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionKind { Stake, Bond, Unbonding }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub id: Id,
    pub kind: PositionKind,
    #[serde(with = "crate::amount::micro")]
    pub amount: u64,
    /// When it can be taken out, for money on its way back.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub ready_ms: Option<u64>,
    /// A recovered wallet it belongs to, if not this one.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub owner: Option<String>,
    /// Bonds: number and first height of the validator's leader chain, as
    /// the node says. Adding to the bond has to repeat it.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub leads: Option<(u32, u64)>,
}

/// The ledger's record that an address passes to another one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Takeover {
    pub new_owner: String,
    /// In force in every block with this time or a later one.
    pub at_ms: u64,
}

/// A transaction that touched this wallet, proven to be in a certified block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxFact {
    pub id: Id,
    pub height: u64,
    pub time_ms: u64,
    pub kind: String,
    /// Everything it used up that can be used only once: notes, finished
    /// releases, faucet turns.
    pub spent: Vec<Id>,
    /// Notes it made for this wallet. Moved into the note list on arrival.
    #[serde(skip)] pub created: Vec<NoteFact>,
    /// Filled in on arrival from the notes this wallet really had.
    #[serde(with = "crate::amount::micro")]
    pub received: u64,
    #[serde(with = "crate::amount::micro")]
    pub sent: u64,
    #[serde(with = "crate::amount::micro")]
    pub fee: u64,
    /// The same for private notes.
    #[serde(default, with = "crate::amount::micro")] pub private_received: u64,
    #[serde(default, with = "crate::amount::micro")] pub private_sent: u64,
    /// Contracts it started or called.
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub contracts: Vec<Id>,
    /// Counterparty addresses, for display.
    #[serde(default)] pub with: Vec<String>,
    /// Who paid is only what the node says: the payment itself is proven,
    /// but its signatures came from the node and the spent note is gone.
    #[serde(default, skip_serializing_if = "no")] pub with_claimed: bool,
}
fn no(b: &bool) -> bool { !*b }

/// A payment whose votes this wallet has counted itself. It is final; a
/// block or a record has it a little later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    /// With height 0 until it is booked.
    pub fact: TxFact,
    /// What it made for this wallet.
    pub notes: Vec<NoteFact>,
    /// The payment as it was sent, and its votes, hex. Kept until it is
    /// booked: if the record leaves it out, this is the proof (P4).
    pub raw: String,
    pub count: String,
    pub epoch: u64,
}

/// What a node said to a submitted transaction. None of it is proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submitted { Taken, Rejected { code: String, message: String }, NoAnswer }

/// The network's own rules: transaction building, signing, addresses.
pub trait Protocol {
    fn network(&self) -> &str;
    /// Everything derived from the words that signing needs. Made once when
    /// the wallet opens (it is slow) and wiped when it is locked.
    type Keys;
    fn unlock(&self, secret: &Secret) -> Result<Self::Keys>;
    fn address_of(&self, keys: &Self::Keys) -> String;
    fn address(&self, secret: &Secret) -> Result<String> { Ok(self.address_of(&self.unlock(secret)?)) }
    fn valid_address(&self, address: &str) -> bool;
    /// Set if the network has offline cash.
    fn offline(&self) -> Option<bhram_core::GenesisHash> { None }
    /// The private side of this wallet, if the network has one.
    fn pool(&self, _keys: &Self::Keys, _saved: &PoolState) -> Option<Pool> { None }
    fn max_inputs(&self) -> usize;
    /// What unlocking `note` would take out of it now, fee included, or
    /// why it cannot be done. `me`: this wallet's address, then those of
    /// wallets whose rights it holds after a recovery.
    fn release(&self, me: &[String], note: &NoteFact, how: &Unlock, to: Option<&str>, now_ms: u64) -> Result<u64>;
    /// Does this wallet have any say in a note it does not own?
    fn concerns(&self, me: &[String], note: &NoteFact) -> bool;
    /// Address of a multi-key group, or the address whose notes to watch
    /// after creating this lock.
    fn watch_after(&self, me: &str, template: &Template) -> Result<Option<String>>;
    /// One-time ids an action uses besides its notes.
    fn claims(&self, me: &str, action: &Action, turn: u64) -> Vec<Id>;
    /// Exact fee of `action` with this many wallet notes.
    fn fee(&self, action: &Action, notes: usize, change: bool) -> Result<u64>;
    /// Signed transaction bytes. The same arguments must give a transaction
    /// with the same id.
    fn sign(&self, keys: &Self::Keys, plan: &Plan<'_>) -> Result<Signed>;
    /// A contract call before anybody signed it, to ask what it would do.
    fn unsigned(&self, _me: &str, _notes: &[NoteFact], _change: u64, _order: &Order, _life: Life) -> Result<Vec<u8>> {
        Err(WalletError::NotAllowed("this network has no contracts".into()))
    }
    /// Start handing over the wallet of `lost` to this one. `note`: a plain
    /// note of that wallet; it pays the fee, the rest goes back to it.
    fn recover(&self, _keys: &Self::Keys, _lost: &Secret, _note: &NoteFact, _fee: u64, _life: Life) -> Result<Signed> {
        Err(WalletError::NotAllowed("this network has no recovery".into()))
    }
}

pub struct Plan<'a> {
    pub action: &'a Action,
    pub notes: &'a [NoteFact],
    pub extra: Option<&'a NoteFact>,
    pub change: u64,
    pub fee: u64,
    /// What `extra`, a release or the faucet brings in.
    pub income: u64,
    /// Faucet turn number.
    pub turn: u64,
    /// The leader chain an existing bond has.
    pub leads: Option<(u32, u64)>,
    /// Addresses whose rights this wallet holds after a recovery.
    pub heir_of: &'a [String],
    pub life: Life,
    /// A module call, and this device's key if it has to sign too.
    pub call: Option<&'a ModuleCall>,
    pub device: Option<&'a bhram_core::KeyPair>,
    pub now_ms: u64,
    /// A contract call or publication.
    pub order: Option<&'a Order>,
}

/// How long a transaction may still happen. One that spends ordinary notes
/// is voted on and names its last vote epoch; any other waits for a block
/// and names the last one that may contain it. 0: none.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Life { pub valid_until: u64, pub last_epoch: u64 }

/// Input for a ledger module and the money that goes with it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ModuleCall {
    pub kind: u8,
    pub body: Vec<u8>,
    pub deposit: u64,
    pub release: u64,
    /// What is released is the fee itself; this wallet adds nothing.
    pub pays_fee: bool,
}
impl From<bhram_offline::module::Call> for ModuleCall {
    fn from(c: bhram_offline::module::Call) -> Self {
        let (deposit, release, _) = c.quote();
        Self { kind: c.kind(), body: c.body(), deposit: deposit.micro(), release: release.micro(), pays_fee: false }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Signed { pub id: Id, pub bytes: Vec<u8> }

/// A proven record and what shows it to a device without internet.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OfflineRecord { pub value: Vec<u8>, pub certificate: Vec<u8> }

/// The chain as seen through one node. Everything returned as a fact has
/// been checked against certified blocks by the implementation; what a node
/// leaves out cannot be detected here, so callers never treat silence as
/// "did not happen". `trust` is the light client's own saved state.
#[allow(async_fn_in_trait)]
pub trait Chain {
    /// Height and time of the newest certified block.
    async fn tip(&self, trust: &mut String) -> Result<(u64, u64)>;
    /// Transactions of `address` in blocks above `after`, in chain order.
    async fn history(&self, trust: &mut String, address: &str, after: u64) -> Result<Vec<TxFact>>;
    /// What the node claims to be unspent. Not proof of anything.
    async fn reported_notes(&self, address: &str) -> Result<Vec<NoteFact>>;
    /// Those of `ids` that provably belong to `address` and were unspent in
    /// a certified state. The rest is left out, not judged.
    async fn prove_notes(&self, trust: &mut String, address: &str, ids: &[Id]) -> Result<Vec<NoteFact>>;
    async fn positions(&self, address: &str) -> Result<Vec<Position>>;
    /// How often this address has used the faucet.
    async fn faucet_turn(&self, address: &str) -> Result<u64>;
    /// Read every block after `from` up to `to`. True only if all of them
    /// were checked and none contains the transaction.
    async fn absent(&self, trust: &mut String, id: Id, from: u64, to: u64) -> Result<bool>;
    /// The epoch in which payments are voted on now, says the node. None:
    /// every payment waits for a block.
    async fn vote_epoch(&self) -> Result<Option<u64>> { Ok(None) }
    /// True only if it is proven that no payment of this note of `payer`
    /// whose last vote epoch is `last` can still happen.
    async fn lapsed(&self, _trust: &mut String, _payer: &str, _note: Id, _last: u64) -> Result<bool> { Ok(false) }
    /// Payments to this address that are final and in no block yet, says
    /// the node. Only a hint.
    async fn incoming(&self, _address: &str) -> Result<Vec<Id>> { Ok(Vec::new()) }
    /// The votes for a payment, counted here against a certified block not
    /// below `height`. `now`: this device's clock. None: not final yet.
    async fn counted(&self, _trust: &mut String, _address: &str, _id: Id, _height: u64, _now: u64) -> Result<Option<Counted>> { Ok(None) }
    /// Hand in a count that no record has taken over yet.
    async fn show_count(&self, _c: &Counted) -> Result<()> { Ok(()) }
    async fn submit(&self, bytes: &[u8]) -> Submitted;
    /// Is this address passing to another one? Proven either way, also
    /// that it is not. An error means: nobody knows.
    async fn recovery(&self, _trust: &mut String, _address: &str) -> Result<Option<Takeover>> {
        Err(WalletError::NotAllowed("this node says nothing about recoveries".into()))
    }
    /// The private pool's record in a certified state. None: this network
    /// has no pool, or nothing was ever paid into it.
    async fn pool_record(&self, _trust: &mut String) -> Result<Option<Record>> { Ok(None) }
    /// Payments of the pool after the first `after`, in chain order; as
    /// many as the node likes to give at once.
    async fn pool_feed(&self, _after: u64) -> Result<Vec<FeedItem>> { Ok(Vec::new()) }
    /// Offline notes an address made, newest first. Only a hint.
    async fn offline_lots(&self, _address: &str) -> Result<Vec<Id>> { Ok(Vec::new()) }
    /// A record of the offline module, proven in a certified state.
    async fn offline_record(&self, _trust: &mut String, _key: Id) -> Result<Option<OfflineRecord>> { Ok(None) }
    /// A record of the island module, proven in a certified state.
    async fn island_record(&self, _trust: &mut String, _key: Id) -> Result<Option<Vec<u8>>> { Ok(None) }
    /// A locked note with its keepers, as proof for devices without
    /// internet (`bhram_island::ledger::LockProof`).
    async fn island_proof(&self, _trust: &mut String, _lock: Id) -> Result<Option<Vec<u8>>> { Ok(None) }
    /// (record key, who) of everyone flagged after `after`, in key order.
    async fn offline_flags(&self, _after: Option<Id>) -> Result<Vec<(Id, String)>> { Ok(Vec::new()) }
    /// A record of the contracts module, proven in a certified state.
    async fn program_record(&self, _trust: &mut String, _key: Id) -> Result<Option<Vec<u8>>> { Ok(None) }
    /// Asset notes of an address. Only a hint. None: no contracts here.
    async fn asset_notes(&self, _address: &str) -> Result<Option<Vec<Id>>> { Ok(None) }
    /// Open contracts whose terms name an address, whoever started them.
    /// Only a hint. None: no contracts here.
    async fn contracts_of(&self, _address: &str) -> Result<Option<Vec<Id>>> { Ok(None) }
    /// What an unsigned call would change if these sign it: (who, asset,
    /// units, below zero if it gives). The node's word, never a fact.
    async fn try_call(&self, _unsigned: &[u8], _signers: &[String]) -> Result<Vec<(String, Id, i128)>> {
        Err(WalletError::NotAllowed("this node cannot try out contracts".into()))
    }
    /// The validators of the newest certified block.
    async fn validators_now(&self, _trust: &mut String) -> Result<Option<bhram_ledger::ValidatorSet>> { Ok(None) }
}

/// A payment has exactly four states; two more exist for offline notes
/// alone. "Draft" is a preview and is never stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Draft,
    Pending,
    Final { height: u64, time_ms: u64 },
    /// Offline notes only: handed over, and the chain does not know yet.
    /// Backed by the giver's bond, not final.
    Bonded,
    /// Offline notes only: shown to the chain, paid at that time unless a
    /// copy turns up.
    Settling { until_ms: u64 },
    /// Proven impossible. `by`: another final transaction used the same
    /// money. Without `by`: its last valid block has passed without it.
    Refused { #[serde(default, skip_serializing_if = "Option::is_none")] by: Option<Id> },
}

impl Status {
    fn rank(&self) -> u8 {
        match self { Self::Draft => 0, Self::Pending | Self::Bonded | Self::Settling { .. } => 1, Self::Refused { .. } => 2, Self::Final { .. } => 3 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub id: Id,
    pub draft: String,
    pub action: Action,
    /// Notes and one-time ids it uses.
    pub inputs: Vec<Id>,
    #[serde(with = "crate::amount::micro")]
    pub input_total: u64,
    #[serde(with = "crate::amount::micro")]
    pub change: u64,
    #[serde(with = "crate::amount::micro")]
    pub fee: u64,
    /// The one and only signed transaction, hex. Resent, never rebuilt.
    pub raw: String,
    pub created_ms: u64,
    /// Newest block when it was made, and the last one that may contain it
    /// (0: no limit).
    pub base_height: u64,
    pub valid_until: u64,
    /// The last epoch in which it may be voted for. 0: it is not voted on.
    #[serde(default)] pub last_epoch: u64,
    /// Paid with private notes; `inputs` are their one-time ids.
    #[serde(default)] pub private: bool,
    /// Set if another wallet signs it too.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub joint: Option<Joint>,
    #[serde(flatten)] pub status: Status,
    pub sends: u32,
    pub last_send_ms: u64,
    /// A node took it, or gave no answer: others may have it by now.
    #[serde(default)] pub out: bool,
    /// The node's last complaint. Information for the person, not a state.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub node_said: Option<String>,
}

/// A transaction that wallets on different devices sign one after the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joint {
    /// Whose notes pay for it.
    pub payer: String,
    /// No block from then on may contain it.
    pub until_ms: u64,
    /// Signatures are missing, so it was never sent from here.
    pub waits: bool,
}

/// Kind of a transaction that was final, but what it asked for had become
/// impossible: the money came back, less the fee.
pub const CAME_BACK: &str = "came_back";
/// Kind of the transaction with which this wallet takes another one over.
pub const TAKES: &str = "recovery_started";

/// Not a transaction: a module paid by itself. The history says
/// `offline_paid` or `island_paid` where it knows the module; `id` is then
/// that of the note.
pub const PAYOUT: &str = "module_payout";
impl TxFact {
    pub fn is_payout(&self) -> bool { [PAYOUT, "offline_paid", "island_paid"].contains(&self.kind.as_str()) }
}

pub const HISTORY_KEEP: usize = 5_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub backed_up: bool,
    pub payments: Vec<Payment>,
    pub notes: BTreeMap<Id, NoteFact>,
    pub positions: Vec<Position>,
    /// Oldest first.
    pub history: Vec<TxFact>,
    pub synced_height: u64,
    /// For dating payments when the node is out of reach.
    #[serde(default)] pub vote_epoch: Option<u64>,
    /// Final by votes counted here, in no block yet.
    #[serde(default)] pub counted: BTreeMap<Id, Counted>,
    pub synced_ms: u64,
    pub trust: String,
    /// Other addresses whose locked notes may concern this wallet.
    #[serde(default)] pub watched: BTreeSet<String>,
    /// Time of the newest block seen.
    #[serde(default)] pub chain_ms: u64,
    /// Somebody takes this very wallet over, or has done so.
    #[serde(default)] pub taken: Option<Takeover>,
    /// Wallets this one takes over. None: nothing on chain about it.
    #[serde(default)] pub takes: BTreeMap<String, Option<Takeover>>,
    #[serde(default)] pub pool: PoolState,
    /// Proven notes of assets that contracts created, and their names.
    #[serde(default)] pub assets: BTreeMap<Id, AssetHeld>,
    #[serde(default)] pub asset_names: BTreeMap<Id, AssetName>,
    /// Contracts of wallets taken over, oldest first, and how far their
    /// history was read.
    #[serde(default)] pub theirs: BTreeMap<String, (u64, Vec<Id>)>,
    /// Contracts whose terms name this wallet, says the node.
    #[serde(default)] pub named: Vec<Id>,
    /// Vaults as last proven, and contracts known to be none.
    #[serde(default)] pub vaults: BTreeMap<Id, crate::savings::Record>,
    #[serde(default)] pub no_vaults: BTreeSet<Id>,
}

impl State {
    /// Take in new proven transactions, in chain order.
    pub fn learn(&mut self, fresh: Vec<TxFact>) -> usize {
        let known: BTreeSet<Id> = self.history.iter().map(|t| t.id).collect();
        let mut n = 0usize;
        for mut t in fresh {
            if known.contains(&t.id) { continue; }
            for s in &t.spent {
                if let Some(own) = self.notes.remove(s).filter(|n| n.owner.is_none()) {
                    t.sent = t.sent.saturating_add(own.value);
                }
            }
            for c in core::mem::take(&mut t.created) {
                t.received = t.received.saturating_add(c.value);
                self.notes.insert(c.id, c);
            }
            // Counted before: what it moved and who paid is known better.
            if let Some(c) = self.counted.remove(&t.id) {
                (t.sent, t.received) = (c.fact.sent, c.fact.received);
                t.with = c.fact.with;
                t.with_claimed = c.fact.with_claimed;
            }
            self.history.push(t);
            n = n.saturating_add(1);
        }
        n
    }

    /// Take in payments whose votes were counted. True: there was a new one.
    pub fn count(&mut self, new: Vec<Counted>) -> bool {
        let mut any = false;
        for mut c in new {
            let id = c.fact.id;
            if self.counted.contains_key(&id) || self.history.iter().any(|t| t.id == id) { continue; }
            for s in &c.fact.spent {
                if let Some(own) = self.notes.remove(s).filter(|n| n.owner.is_none()) {
                    c.fact.sent = c.fact.sent.saturating_add(own.value);
                }
            }
            for n in &c.notes { c.fact.received = c.fact.received.saturating_add(n.value); }
            self.counted.insert(id, c);
            any = true;
        }
        if any { self.settle(); }
        any
    }

    /// Combine with a copy of the same wallet that was saved elsewhere.
    /// No payment is ever lost and none goes back to an earlier state.
    pub fn merge(&mut self, other: Self) {
        self.backed_up |= other.backed_up;
        self.watched.extend(other.watched);
        for (a, t) in other.takes { self.takes.entry(a).or_insert(t); }
        for p in other.payments { self.merge_payment(p); }
        if other.synced_height > self.synced_height {
            self.notes = other.notes;
            self.assets = other.assets;
            self.asset_names.extend(other.asset_names);
            self.positions = other.positions;
            self.history = other.history;
            self.synced_height = other.synced_height;
            self.vote_epoch = other.vote_epoch;
            self.synced_ms = other.synced_ms;
            self.trust = other.trust;
            self.chain_ms = other.chain_ms;
            self.taken = other.taken;
            self.theirs = other.theirs;
            self.named = other.named;
            self.vaults = other.vaults;
            self.no_vaults = other.no_vaults;
        }
        for (id, c) in other.counted { self.counted.entry(id).or_insert(c); }
        if other.pool.count > self.pool.count { self.pool = other.pool; }
        self.settle();
    }

    pub fn merge_payment(&mut self, p: Payment) {
        match self.payments.iter_mut().find(|m| m.id == p.id) {
            Some(m) => {
                if p.status.rank() > m.status.rank() { m.status = p.status; }
                // The copy with more signatures.
                if m.joint.as_ref().is_some_and(|j| j.waits) && p.joint.as_ref().is_some_and(|j| !j.waits) {
                    m.raw = p.raw;
                    m.joint = p.joint;
                }
                m.sends = m.sends.max(p.sends);
                m.out |= p.out;
                m.last_send_ms = m.last_send_ms.max(p.last_send_ms);
            }
            None => self.payments.push(p),
        }
    }

    /// Addresses this wallet can sign for: its own first, then the wallets
    /// it has taken over.
    pub fn signs_for(&self, me: &str) -> Vec<String> {
        let force = |t: &Takeover| t.at_ms <= self.chain_ms;
        let mut out = vec![me.to_string()];
        // One recovered wallet may itself have recovered another.
        while let Some(a) = self.takes.iter().find(|(a, t)| !out.contains(a)
            && t.as_ref().is_some_and(|t| force(t) && out.contains(&t.new_owner))).map(|(a, _)| a.clone()) { out.push(a); }
        out
    }
    /// The rights of this address belong to somebody else by now.
    pub fn is_taken(&self) -> bool { self.taken.as_ref().is_some_and(|t| t.at_ms <= self.chain_ms) }

    /// Notes that belong to payments that can still happen.
    pub fn reserved(&self) -> BTreeSet<Id> {
        self.payments.iter().filter(|p| p.status == Status::Pending)
            .flat_map(|p| p.inputs.iter().copied()).collect()
    }

    /// Bring payments in line with proven history. This is the only place
    /// where a payment becomes final or refused.
    pub fn settle(&mut self) {
        for t in &self.history { self.counted.remove(&t.id); }
        for n in self.counted.values().flat_map(|c| &c.notes) { self.notes.entry(n.id).or_insert_with(|| n.clone()); }
        let mut spent: BTreeMap<Id, &TxFact> = BTreeMap::new();
        // The chain's own history last: its times are proven.
        let all = || self.counted.values().map(|c| &c.fact).chain(&self.pool.history).chain(&self.history);
        let known: BTreeMap<Id, &TxFact> = all().map(|t| (t.id, t)).collect();
        for t in all() { for n in &t.spent { spent.insert(*n, t); } }
        for p in &mut self.payments {
            // Final by votes has no height; the block comes later.
            if !matches!(p.status, Status::Pending | Status::Final { height: 0, .. }) { continue; }
            if let Some(t) = known.get(&p.id).or_else(|| p.inputs.iter().find_map(|i| spent.get(i))) {
                p.status = if t.id == p.id {
                    Status::Final { height: t.height, time_ms: t.time_ms }
                } else { Status::Refused { by: Some(t.id) } };
                p.node_said = None;
            }
        }
        // Our own proof beats the node's claim that a note is unspent.
        self.notes.retain(|id, _| !spent.contains_key(id));
        self.assets.retain(|id, _| !spent.contains_key(id));
        let extra = self.history.len().saturating_sub(HISTORY_KEEP);
        self.history.drain(..extra);
    }

    pub fn free_notes(&self) -> Vec<NoteFact> {
        let reserved = self.reserved();
        self.notes.values().filter(|n| n.proven && n.lock.is_none() && n.owner.is_none() && !reserved.contains(&n.id)).cloned().collect()
    }
}
