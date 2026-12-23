//! What the window is told. Mirrors ui/src/api.ts; `tests/contract.test.ts`
//! checks that the names agree.
use bhram_wallet::Says;
use serde::{Serialize, Serializer};

/// Micro units, as a decimal string: JavaScript numbers cannot hold them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Micro(pub u64);
impl Serialize for Micro {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PaymentState {
    Pending,
    Final,
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Sent,
    Received,
    Faucet,
    Staked,
    Unstaked,
    Bonded,
    Unbonded,
    Withdrawn,
    Reward,
    /// Paid by a contract, an offline note or another part of the network
    /// that needs no transaction of its own.
    Payout,
    Locked,
    Hidden,
    SentHidden,
    GotHidden,
    /// Taking another wallet over, stopping that for this one, and
    /// bringing the coins of a recovered one here.
    Recovery,
    RecoveryStopped,
    Collected,
    Revealed,
    Deposit,
    Note,
    /// Contract code, contracts started, called or changed, and the
    /// assets they make.
    Published,
    Contract,
    Asset,
    /// Opening, keeping or claiming on an island.
    Island,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Payment {
    pub id: String,
    pub kind: Kind,
    pub amount: Micro,
    pub fee: Micro,
    pub other: String,
    pub state: PaymentState,
    pub time_ms: Option<u64>,
    pub height: Option<u64>,
    pub reason: Option<String>,
    /// Not sent: another wallet has to sign it before this time.
    pub joint_until_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Off,
    #[default]
    Starting,
    Looking,
    Syncing,
    Synced,
    Stalled,
    Alone,
    /// No network file yet.
    Nonet,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeView {
    pub phase: Phase,
    pub helping: bool,
    pub peers: usize,
    pub height: u64,
    pub target: Option<u64>,
    pub disk_bytes: Option<u64>,
    pub last_block_ms: Option<u64>,
    pub version: String,
    pub message: Option<String>,
    /// What to give someone who wants to connect to this computer.
    pub address: Option<String>,
    /// Someone else's node is asked instead of running one here.
    pub remote: bool,
    /// Which ways, "tor" and "nym", others may come by, and where.
    pub visitors: Vec<String>,
    pub hidden_addresses: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkView {
    pub id: String,
    pub validators: usize,
    pub epoch: u64,
    pub minted: Micro,
    pub burned: Micro,
    pub cap: Micro,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WalletState {
    #[default]
    None,
    Locked,
    Open,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WalletView {
    pub state: WalletState,
    pub address: Option<String>,
    /// While locked: wallets that were set aside on this computer.
    pub others: Vec<OtherWallet>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherWallet {
    pub name: String,
    pub address: String,
    pub at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BalanceView {
    pub spendable: Micro,
    pub held: Micro,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StakeView {
    pub id: String,
    pub amount: Micro,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeavingView {
    pub id: String,
    pub amount: Micro,
    pub ready_ms: Option<u64>,
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarnView {
    pub staked: Micro,
    pub stakes: Vec<StakeView>,
    pub leaving: Vec<LeavingView>,
    pub earned: Option<Micro>,
    pub epoch_ends_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ValidatorState {
    No,
    Joining,
    Active,
    Leaving,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidatorView {
    pub state: ValidatorState,
    pub bond: Micro,
    pub min_bond: Micro,
    pub wait_ms: Option<u64>,
    pub ready_ms: Option<u64>,
    pub here: bool,
    pub need: Option<NeedView>,
    /// What this computer voted for in this round about the emergency
    /// lock; 0 if it took that back.
    pub lock_vote: Option<u64>,
    /// The time a vote from here would name now. `None`: it cannot vote.
    pub lock_at_ms: Option<u64>,
}
/// The bond against the network's minimum. Dates of the next rise are
/// forecasts of the node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NeedView {
    pub minimum: Micro,
    pub short: Micro,
    pub counts_until_ms: Option<u64>,
    pub next_minimum: Option<Micro>,
    pub next_short: Micro,
    pub earliest_ms: Option<u64>,
    pub about_ms: Option<u64>,
    pub due: Option<Due>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Due {
    Now,
    Soon,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockAsk {
    pub at_ms: u64,
    pub votes: u32,
    pub weight: Micro,
}
/// Signs of the emergency lock. What is not claimed when it comes is lost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockWarning {
    /// Only somebody else's node says so.
    pub hearsay: bool,
    pub locks_ms: Option<u64>,
    /// Votes of this round by time, the heaviest first.
    pub asks: Vec<LockAsk>,
    pub total: Micro,
    pub opened: usize,
    /// This computer is up to date with the network now.
    pub connected: bool,
    /// Payments received without internet and not claimed yet. Unknown
    /// while the wallet is locked.
    pub unclaimed: Option<usize>,
    /// Coins that can be taken out of the offline deposit.
    pub deposit: Micro,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockView {
    pub id: String,
    pub template: &'static str,
    pub amount: Micro,
    pub claimable: bool,
    pub at_ms: Option<u64>,
    pub refund: bool,
    pub needed: usize,
    pub members: usize,
    pub now: Micro,
}

/// Money set aside for a program, as the giver sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetView {
    pub id: String,
    pub name: String,
    pub to: String,
    pub limit: Micro,
    pub left: Micro,
    pub total: Micro,
    pub period_ms: u64,
    pub renews_ms: u64,
    pub ends_ms: Option<u64>,
    pub ended: bool,
    pub payees: usize,
}

/// Parts that reach the network from this build. packaging/build.ts makes
/// no release while one is false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ready {
    pub private: bool,
    pub offline: bool,
    pub island: bool,
    pub zones: bool,
    pub budgets: bool,
    pub safe: bool,
    pub programs: bool,
    pub recovery: bool,
    /// Tor and Nym: one program reaches both.
    pub nym: bool,
    /// Pocket, waits and heirs.
    pub pocket: bool,
    /// New rules by vote, and traps.
    pub rules: bool,
    /// Old records in coded pieces.
    pub pieces: bool,
    /// Final by one round of votes, without a block.
    pub slips: bool,
    /// Money locked for one shop.
    pub armed: bool,
}
impl Ready {
    /// What works on a network that was made with these parts.
    pub fn on(self, parts: &[bhram_ledger::ModuleId]) -> Ready {
        use bhram_ledger::ModuleId as M;
        let has = |m: M| parts.contains(&m);
        Ready {
            private: self.private && has(M::PrivatePool),
            offline: self.offline && has(M::Offline),
            island: self.island && has(M::Island),
            zones: self.zones && has(M::Zones),
            programs: self.programs && has(M::Programs),
            safe: self.safe && has(M::Programs),
            armed: self.armed && has(M::Programs),
            ..self
        }
    }
}
pub const READY: Ready = Ready {
    private: true,
    offline: true,
    island: true,
    zones: false,
    budgets: true,
    safe: true,
    programs: true,
    recovery: true,
    nym: true,
    pocket: true,
    rules: false,
    pieces: true,
    slips: false,
    armed: true,
};

/// A part of the network that holds money of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Private,
    Offline,
    Zones,
    Contracts,
    Island,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    Trap,
    Failed,
    Count,
    Itself,
}
/// Such a part stands still, on every computer alike.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StopView {
    pub part: Part,
    pub why: Why,
    pub height: u64,
}
/// The staker's duty: keep old records and show them when asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DutyView {
    /// Stakes that were asked in this round, and those that answered.
    pub asked: usize,
    pub answered: usize,
    /// Not answered yet, and this node will.
    pub able: usize,
    /// Stakes that no node answers for: they earn nothing.
    pub silent: Vec<String>,
    /// Stakes that another node answers for, or one that is gone.
    pub elsewhere: Vec<String>,
    /// None until the node has looked.
    pub pieces: Option<PiecesView>,
}
/// Old records are cut into 96 columns each round; any 32 give them back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PiecesView {
    /// Columns of each round that this node keeps for the largest of the
    /// stakes it answers for. 0: it answers for none.
    pub columns: u32,
    /// Pieces that belong here, and those that are here.
    pub needed: u32,
    pub held: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PrivateView {
    pub balance: Micro,
    pub address: String,
    pub problem: Option<String>,
    /// The network has stopped the pool: its two checks disagreed.
    pub stopped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TakeState {
    /// Nothing on the network: not there yet, or stopped.
    Nothing,
    Waiting,
    Done,
}
/// One wallet passing to another with its backup key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Takeover {
    pub address: String,
    pub to: Option<String>,
    pub state: TakeState,
    pub ends_ms: Option<u64>,
    /// Coins of the recovered wallet that are not brought here yet.
    pub left: Micro,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryView {
    pub wait_ms: u64,
    /// Somebody takes THIS wallet over.
    pub against: Option<Takeover>,
    /// Wallets this one takes over.
    pub takes: Vec<Takeover>,
    /// Why it could not be checked, if it could not.
    pub unsure: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteRole {
    Ready,
    Given,
    Received,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteState {
    Draft,
    Bonded,
    Settling,
    Final,
    Refused,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineNote {
    pub id: String,
    pub amount: Micro,
    pub role: NoteRole,
    pub state: NoteState,
    pub with: Option<String>,
    pub usable_until_ms: u64,
    pub claim_before_ms: u64,
    pub settles_ms: Option<u64>,
    pub contested: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineView {
    pub opened: bool,
    pub registered: bool,
    pub free: Micro,
    pub limit: Micro,
    pub bond_times: u64,
    pub life_ms: u64,
    pub from_ms: u64,
    pub fresh_until_ms: u64,
    pub flagged: bool,
    pub notes: Vec<OfflineNote>,
}

/// One message for the other device. `size` 0: too long for a picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Handover {
    pub text: String,
    pub size: usize,
    pub dark: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Joined,
    Connected,
    Offered,
    Accepted,
    Refused,
    Received,
    Delivered,
    Noted,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineStep {
    pub step: StepKind,
    pub amount: Option<Micro>,
    pub with: Option<String>,
    pub digits: Option<String>,
    pub claim_before_ms: Option<u64>,
    pub warned: bool,
    pub reply: Vec<Handover>,
}

/// A contract, proven against the chain. Texts are its author's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramView {
    pub id: String,
    pub code: String,
    pub name: String,
    pub holds: Vec<(String, String)>,
    pub rows: Vec<(String, String)>,
    pub promises: Vec<String>,
    pub can_change: bool,
    pub next: Option<NextCode>,
    pub actions: Vec<ProgramAction>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextCode {
    pub code: String,
    pub from_ms: u64,
}
/// `needs`: name and type of each value, as in BHRAM Script.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProgramAction {
    pub name: String,
    pub needs: Vec<(String, String)>,
    pub fee: Micro,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeView {
    pub id: String,
    pub name: String,
    pub bytes: usize,
    pub promises: Vec<String>,
    pub can_change: bool,
    pub create: ProgramAction,
    pub actions: Vec<ProgramAction>,
    pub open_assets: Vec<String>,
    pub publish_fee: Micro,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssetView {
    pub id: String,
    pub symbol: String,
    pub amount: String,
    pub issuer: Option<String>,
}
/// What this device has to do with islands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct IslandSide {
    /// Approved by the person, or kept by this computer.
    pub islands: Vec<Island>,
    pub notes: Vec<IslandNoteView>,
    pub sales: Vec<IslandSale>,
    pub keeper: Option<KeeperView>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Seat {
    pub seat: u8,
    pub keeper: String,
    pub taken: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Island {
    pub id: String,
    pub bond: Micro,
    pub cap: Micro,
    pub locked: Micro,
    pub fee_ppm: u32,
    pub seats: Vec<Seat>,
    pub open: bool,
    pub approved: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IslandNoteState {
    Ready,
    Given,
    Closed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandNoteView {
    pub id: String,
    pub island: String,
    pub amount: Micro,
    pub bond: Micro,
    pub state: IslandNoteState,
    pub bonded_until_ms: u64,
    pub usable_until_ms: u64,
    pub back_ms: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IslandSaleState {
    Open,
    Waiting,
    Final,
    Bonded,
    Unknown,
    Copied,
    Settling,
    Paid,
    Closed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandSale {
    pub id: String,
    /// The payer's screen shows the same six digits.
    pub digits: String,
    pub amount: Micro,
    pub state: IslandSaleState,
    pub votes: usize,
    pub island: Option<String>,
    pub at_ms: u64,
    pub claim_before_ms: Option<u64>,
    pub bond_until_ms: Option<u64>,
    pub ends_ms: Option<u64>,
    pub copy_proof: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeeperView {
    pub key: String,
    pub island: Option<String>,
    pub seat: Option<u8>,
    pub notes: usize,
    pub used_permille: u64,
    pub bond: Option<Micro>,
    pub earned: Option<Micro>,
    pub slashed: bool,
    pub free_ms: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IslandRound {
    pub seats: Vec<Seat>,
    pub message: Handover,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IslandStepKind {
    Asked,
    Sale,
    Voted,
    Conflict,
    Noted,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IslandStep {
    pub step: IslandStepKind,
    pub amount: Option<Micro>,
    /// Who asks to be paid, and the digits on their screen.
    pub to: Option<String>,
    pub digits: Option<String>,
    pub sale: Option<IslandSale>,
    pub reply: Option<Handover>,
}

/// A vault as the owner's or the recovery wallet sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeView {
    pub id: String,
    pub amount: Micro,
    pub owner: String,
    pub recovery: String,
    pub is_owner: bool,
    pub is_recovery: bool,
    /// Of the wallet with this address, whose rights are here now.
    pub inherited: Option<String>,
    pub stage: SafeStage,
    pub leaving: Option<SafeLeaving>,
    /// Coins are leaving, and this wallet can say no.
    pub alarm: bool,
    pub can: Vec<SafeMove>,
    /// How long the running wait is in all.
    pub wait_ms: u64,
    /// The one with a daily pocket, which every wallet starts with.
    pub daily: bool,
    /// Only that one can have an heir.
    pub heir: Option<HeirView>,
    /// The recovery wallet has no coins for fees and can do nothing.
    pub recovery_empty: bool,
}

/// What can leave at once and what waits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PocketView {
    pub rules: PocketRules,
    /// A looser setting that is still waiting.
    pub next: Option<PocketNext>,
    pub left: Micro,
    /// The most that somebody with this device and its key can take now.
    pub reach: Micro,
    pub offline: Micro,
    pub spare: Option<Micro>,
    /// Of the vault, `bhrv1...`: to be paid straight into it.
    pub address: Option<String>,
    /// The vault that holds the limit.
    pub vault: Option<String>,
    /// What would go into a first vault now. 0: not worth one yet.
    pub first: Micro,
    pub waits: Vec<WaitView>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PocketRules {
    pub limit: Micro,
    pub large: Micro,
    pub wait_ms: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PocketNext {
    #[serde(flatten)]
    pub rules: PocketRules,
    pub from_ms: u64,
}
/// A payment that is not signed yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitView {
    pub id: String,
    pub to: String,
    pub amount: Micro,
    /// `stranger`, `over_pocket` or `new_vault`.
    pub why: String,
    pub since_ms: u64,
    pub until_ms: u64,
    pub over: bool,
}
/// Who gets a vault if both its keys fall silent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeirView {
    /// Empty: nobody.
    pub address: String,
    pub mine: bool,
    pub seen_ms: u64,
    pub asks_from_ms: u64,
    pub ready_ms: Option<u64>,
    pub can: Vec<HeirMove>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HeirMove {
    Name,
    Alive,
    Inherit,
    FinishInherit,
}
/// What the wallet's rules say before a payment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub code: String,
    /// `info`, `confirm`, `wait` or `block`.
    pub level: bhram_wallet::policy::Level,
    pub text: String,
    pub until_ms: Option<u64>,
}

/// Money locked for one shop, at either side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArmedView {
    pub id: String,
    /// This wallet is the shop.
    pub shop: bool,
    pub other: String,
    pub amount: Micro,
    pub grain: Micro,
    pub end_ms: u64,
    pub take_until_ms: u64,
    pub state: bhram_wallet::armed::Stage,
    pub price: Option<Micro>,
    pub forgotten: bool,
    pub can: Vec<bhram_wallet::armed::Move>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeLeaving {
    pub amount: Micro,
    pub to: String,
    pub to_me: bool,
    /// By this computer's clock, however wrong that is: now, and what is left
    /// by the network's.
    pub ready_ms: u64,
    /// The wait is over by the network's clock. A no still counts.
    pub over: bool,
    /// This device's payment list has the request.
    pub asked_here: bool,
    /// The receiver's vault takes no coins any more. It waits for a word of
    /// the owner: take it back, or let it go to that person's own address.
    pub shut: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SafeStage {
    Quiet,
    Owner,
    Recovery,
    Both,
    Dispute,
    Closed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SafeMove {
    PutIn,
    Ask,
    TakeBack,
    Rescue,
    RefuseFetch,
    Refuse,
    Fetch,
    Agree,
    Finish,
}

/// A transaction that needs another wallet's signature, to hand over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JointOut {
    pub text: String,
    /// The same as pictures, to show in turn.
    pub parts: Vec<Picture>,
    /// Set when nobody was missing any more and it was sent.
    pub sent: Option<Payment>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Picture {
    pub size: usize,
    pub dark: String,
}
/// What such a transaction does, worked out from its bytes and the chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JointView {
    pub says: Says,
    /// Every signature is there; it can be sent.
    pub complete: bool,
    /// This wallet's signature is missing.
    pub wanted: bool,
    pub expired: bool,
    /// Why the network would refuse it at this moment.
    pub refused: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UpdateView {
    pub configured: bool,
    /// The publisher's public key, as `minisign -P` takes it.
    pub key: Option<String>,
    pub available: Option<String>,
    /// The publisher's own words about it, covered by nothing: the
    /// signature is on the program.
    pub notes: Option<String>,
    pub installing: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub wallet: WalletView,
    pub balance: Option<BalanceView>,
    pub payments: Vec<Payment>,
    pub node: NodeView,
    pub network: Option<NetworkView>,
    pub earn: Option<EarnView>,
    pub validator: Option<ValidatorView>,
    pub locks: Vec<LockView>,
    pub ready: Ready,
    pub hidden: Option<PrivateView>,
    pub offline: Option<OfflineView>,
    // Filled by the crates that provide them; see `READY`.
    pub island: Option<IslandSide>,
    pub safes: Vec<SafeView>,
    pub programs: Vec<ProgramView>,
    /// Published by this wallet: number and name.
    pub codes: Vec<(String, String)>,
    pub assets: Vec<AssetView>,
    pub recovery: Option<RecoveryView>,
    pub budgets: Vec<BudgetView>,
    pub zones: [(); 0],
    pub lock_warning: Option<LockWarning>,
    pub pocket: Option<PocketView>,
    pub armed: Vec<ArmedView>,
    pub stops: Vec<StopView>,
    pub duty: Option<DutyView>,
    pub update: UpdateView,
    pub faucet: bool,
    /// Made from the network's first block; no two networks have the same.
    pub network_number: Option<String>,
    /// None: this release knows of no official network.
    pub official: Option<bool>,
}

/// A network that an invitation leads to, before anybody joins it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkLook {
    pub number: String,
    pub official: Option<bool>,
    pub began_ms: u64,
    /// Different owners among its first validators. One of them alone can
    /// have given all coins to themselves.
    pub founders: usize,
    /// To hand back when the person says yes.
    pub invitation: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub draft: String,
    pub amount: Micro,
    pub total: Micro,
    pub left: Micro,
    /// The wallet's own words. The window prints all of them and adds none.
    pub says: Says,
    /// The most serious first. With `wait` or `block` nothing is signed.
    pub notices: Vec<Notice>,
}
