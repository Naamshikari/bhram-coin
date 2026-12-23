//! Plain records. Amounts are micro units; 1 BHRAM is 1,000,000.
use crate::{PhoneError, Result};
use bhram_wallet::bhram::LockView;
use bhram_wallet::model::{self, Action, PositionKind, Status, Template, Unlock};
use bhram_wallet::programs::CodeChange;
use bhram_wallet::{wallet, Id, LineKind, Presence, WalletError};

pub(crate) fn id(s: &str) -> Result<Id> { s.parse().map_err(|()| WalletError::BadRequest("not an id").into()) }

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PhonePresence { None, Locked, Open }
impl From<Presence> for PhonePresence {
    fn from(p: Presence) -> Self { match p { Presence::None => Self::None, Presence::Locked => Self::Locked, Presence::Open => Self::Open } }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct WalletInfo { pub address: String,
    /// For private payments, about 2,500 letters. None: no pool here.
    pub private_address: Option<String>,
    pub network: String, pub created_ms: u64, pub backed_up: bool, pub synced_height: u64, pub synced_ms: u64,
    /// Somebody uses the backup key to take this wallet over. Show it on
    /// every screen.
    pub taken_over: Option<Takeover>,
    pub restore_wait: Option<RestoredWait> }
impl From<wallet::Info> for WalletInfo {
    fn from(i: wallet::Info) -> Self { Self { address: i.address, private_address: i.private_address, network: i.network, created_ms: i.created_ms, backed_up: i.backed_up, synced_height: i.synced_height, synced_ms: i.synced_ms, taken_over: i.taken_over.map(Into::into),
        restore_wait: i.restore_wait.map(|w| RestoredWait { until_ms: w.until_ms, why: w.why }) } }
}

/// `Nothing`: not on chain yet, or cancelled. `Waiting`: the seven days are
/// running. `InForce`: the new owner holds every right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TakeoverState { Nothing, Waiting, InForce }
/// One wallet passing to another by its backup key.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Takeover {
    pub address: String, pub state: TakeoverState, pub new_owner: Option<String>, pub at_ms: Option<u64>,
    /// This wallet can sign for it now.
    pub mine: bool,
    /// Its ordinary money, not brought here yet.
    pub left: u64,
}
impl From<wallet::RecoveryView> for Takeover {
    fn from(r: wallet::RecoveryView) -> Self {
        let state = match r.state { wallet::RecoveryState::None => TakeoverState::Nothing, wallet::RecoveryState::Waiting => TakeoverState::Waiting, wallet::RecoveryState::InForce => TakeoverState::InForce };
        Self { address: r.address, state, new_owner: r.new_owner, at_ms: r.at_ms, mine: r.mine, left: r.left }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct WalletBalance {
    pub available: u64,
    /// In the private pool.
    pub private: u64,
    pub pending: u64, pub staked: u64, pub bonded: u64, pub unbonding: u64, pub locked: u64,
    /// Of wallets taken over; `Collect` brings it here.
    pub recovered: u64,
    /// Was this wallet's, but its rights passed to a new owner.
    pub passed_on: u64,
    /// Claimed by the node without proof. Cannot be spent.
    pub reported: u64,
}
impl From<wallet::Balance> for WalletBalance {
    fn from(b: wallet::Balance) -> Self { Self { available: b.available, private: b.private, pending: b.pending, staked: b.staked, bonded: b.bonded, unbonding: b.unbonding, locked: b.locked, recovered: b.recovered, passed_on: b.passed_on, reported: b.reported } }
}

/// A budget: `to` may take up to `limit` per period.
#[derive(Clone, Debug, uniffi::Record)]
pub struct Budget { pub to: String, pub limit: u64, pub period_ms: u64, pub revocable: bool, pub expires_at_ms: Option<u64>, pub payees: Vec<String> }

#[derive(Clone, Debug, uniffi::Enum)]
pub enum WalletAction {
    Send { to: String, amount: u64, note: Option<String> },
    Stake { amount: u64 },
    Unstake { position: String },
    /// Take out a stake whose waiting time is over.
    Withdraw { position: String },
    /// Stop being a validator: `amount` is the whole bond of this wallet.
    Unbond { amount: u64 },
    SetBudget { budget: Budget, amount: u64 },
    TakeBack { note: String },
    DrawBudget { note: String, amount: u64, to: Option<String> },
    /// Coins nobody can move before this time. `to`: this wallet if empty.
    LockUntil { to: Option<String>, amount: u64, until_ms: u64 },
    /// Coins somebody locked for this wallet whose time has come.
    Claim { note: String },
    Combine,
    /// Into the private pool, to this wallet's own private address.
    PrivateIn { amount: u64 },
    PrivateSend { to: String, amount: u64, note: Option<String> },
    /// Out of the pool, to this wallet or straight to `to`.
    PrivateOut { amount: u64, to: Option<String> },
    PrivateCombine,
    /// Money that backs offline notes.
    OfflineDeposit { amount: u64 },
    OfflineWithdraw { amount: u64 },
    /// `evidence`: from `apple_evidence` or `android_evidence`.
    OfflineRegister { evidence: Option<Vec<u8>> },
    OfflineMake { amount: u64 },
    /// Settle a received note, or take back one that was never given.
    OfflineClaim { note: String },
    /// Stop somebody from taking this wallet over.
    CancelRecovery,
    /// Bring the ordinary money of a wallet taken over here.
    Collect { from: String },
    Cancel { payment: String },
    Faucet { amount: u64 },
    /// `package`: the bytes of `ContractCode`. It can never be removed.
    PublishCode { package: Vec<u8> },
    /// While online: a note that can be paid on this island for so long.
    /// `fallback`: with a bond of five times its value it can also be paid
    /// when fewer than five keepers are there.
    IslandLock { island: String, amount: u64, fallback: bool, minutes: u32 },
    /// Show the network that a payer signed one note away twice.
    IslandReport { sale: String },
    /// Made by `write_start` and `write_call`, which put what a person typed
    /// into the words of BHRAM Script.
    StartContract { code: String, assets: Vec<String>, values: Vec<String>, budget: Option<u64> },
    CallContract { contract: String, call: String, values: Vec<String>, budget: Option<u64>, slip_bps: u16 },
    ChangeContract { contract: String, change: ContractChange },
    /// `units`: the asset's smallest units.
    SendAsset { asset: String, units: u64, to: String },
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum ContractChange { Announce { code: String }, Withdraw, Activate }
impl TryFrom<WalletAction> for Action {
    type Error = PhoneError;
    fn try_from(a: WalletAction) -> Result<Self> {
        Ok(match a {
            WalletAction::Send { to, amount, note } => Self::Send { to, amount, note },
            WalletAction::Stake { amount } => Self::Stake { amount },
            WalletAction::Unstake { position } => Self::Unstake { position: id(&position)? },
            WalletAction::Withdraw { position } => Self::Withdraw { position: id(&position)? },
            WalletAction::Unbond { amount } => Self::Unbond { amount, position: None },
            WalletAction::SetBudget { budget: b, amount } => Self::LockUp { amount, note: None, template: Template::Allowance {
                to: b.to, limit: b.limit, period_ms: b.period_ms, revocable: b.revocable, expires_at_ms: b.expires_at_ms, payees: b.payees } },
            WalletAction::TakeBack { note } => Self::Release { note: id(&note)?, how: Unlock::Key, to: None },
            WalletAction::DrawBudget { note, amount, to } => Self::Release { note: id(&note)?, how: Unlock::Draw { amount }, to },
            WalletAction::LockUntil { to, amount, until_ms } => Self::LockUp { amount, note: None, template: Template::Timelock { to: to.unwrap_or_default(), unlock_at_ms: until_ms } },
            WalletAction::Claim { note } => Self::Release { note: id(&note)?, how: Unlock::Key, to: None },
            WalletAction::Combine => Self::Combine {},
            WalletAction::PrivateIn { amount } => Self::PrivateIn { amount },
            WalletAction::PrivateSend { to, amount, note } => Self::PrivateSend { to, amount, note },
            WalletAction::PrivateOut { amount, to } => Self::PrivateOut { amount, to },
            WalletAction::PrivateCombine => Self::PrivateCombine {},
            WalletAction::OfflineDeposit { amount } => Self::OfflineDeposit { amount },
            WalletAction::OfflineWithdraw { amount } => Self::OfflineWithdraw { amount },
            WalletAction::OfflineRegister { evidence } => Self::OfflineRegister { evidence: evidence.map(|e| bhram_core::hash::to_hex(&e)) },
            WalletAction::OfflineMake { amount } => Self::OfflineMake { amount },
            WalletAction::OfflineClaim { note } => Self::OfflineClaim { note: id(&note)? },
            WalletAction::CancelRecovery => Self::CancelRecovery {},
            WalletAction::Collect { from } => Self::Collect { from },
            WalletAction::Cancel { payment } => Self::Cancel { payment: id(&payment)? },
            WalletAction::Faucet { amount } => Self::Faucet { amount },
            WalletAction::PublishCode { package } => Self::ProgramPublish { package: bhram_core::hash::to_hex(&package) },
            WalletAction::StartContract { code, assets, values, budget } => Self::ProgramStart { package: id(&code)?, assets: assets.iter().map(|a| crate::contracts::asset(a)).collect::<Result<_>>()?, values, budget, with: Vec::new() },
            WalletAction::CallContract { contract, call, values, budget, slip_bps } => Self::ProgramCall { contract: id(&contract)?, call, values, budget, slip_bps, with: Vec::new() },
            WalletAction::ChangeContract { contract, change } => Self::ProgramUpgrade { contract: id(&contract)?, change: match change {
                ContractChange::Announce { code } => CodeChange::Announce { package: id(&code)? }, ContractChange::Withdraw => CodeChange::Withdraw, ContractChange::Activate => CodeChange::Activate } },
            WalletAction::IslandLock { island, amount, fallback, minutes } => Self::IslandLock { island: id(&island)?, amount, fallback, minutes },
            WalletAction::IslandReport { sale } => Self::IslandReport { sale: id(&sale)? },
            WalletAction::SendAsset { asset, units, to } => Self::AssetSend { asset: id(&asset)?, units, to },
        })
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct PaymentPreview {
    pub draft: String, pub amount: u64, pub fee: u64, pub total: u64, pub receives: u64, pub change: u64,
    /// Show all of it before asking for a yes, and nothing of the app's own.
    pub says: Says,
    /// Payments of the same amount before this wallet was restored. Ask "was
    /// it one of these?".
    pub paid_before: Vec<EarlierPayment>,
}
/// How a value is to be shown. `Date`: milliseconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SaysKind { Text, Amount, Address, Number, Date }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SaysLine { pub label: String, pub value: String, pub kind: SaysKind }
/// The wallet's own words about what is to be signed. Desktop, command line,
/// web and phones show the same.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Says { pub title: String, pub lines: Vec<SaysLine>, pub warnings: Vec<String> }
impl From<bhram_wallet::Says> for Says {
    fn from(s: bhram_wallet::Says) -> Self {
        let kind = |k| match k { LineKind::Text => SaysKind::Text, LineKind::Amount => SaysKind::Amount, LineKind::Address => SaysKind::Address, LineKind::Number => SaysKind::Number, LineKind::Date => SaysKind::Date };
        Self { title: s.title, warnings: s.warnings, lines: s.lines.into_iter().map(|l| SaysLine { label: l.label, value: l.value, kind: kind(l.kind) }).collect() }
    }
}
/// `private`: whom it paid is not known any more.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EarlierPayment { pub id: String, pub time_ms: u64, pub private: bool }
/// Restored from the words or a backup: it pays nobody yet, because the lost
/// device may have signed something nobody knows of. Show `why`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RestoredWait { pub until_ms: Option<u64>, pub why: String }
impl From<wallet::Preview> for PaymentPreview {
    fn from(p: wallet::Preview) -> Self { Self { draft: p.draft, amount: p.amount, fee: p.fee, total: p.total, receives: p.receives, change: p.change, says: p.says.into(),
        paid_before: p.paid_before.into_iter().map(|b| EarlierPayment { id: b.id.to_string(), time_ms: b.time_ms, private: b.private }).collect() } }
}

/// `Pending`: not decided, also after a timeout or a node's complaint.
/// `Refused`: proven impossible. `Bonded` and `Settling` exist for offline
/// notes alone: handed over, and shown to the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PaymentState { Draft, Pending, Bonded, Settling, Final, Refused }
impl From<&Status> for PaymentState {
    fn from(s: &Status) -> Self {
        match s {
            Status::Draft => Self::Draft, Status::Pending => Self::Pending, Status::Bonded => Self::Bonded,
            Status::Settling { .. } => Self::Settling, Status::Final { .. } => Self::Final, Status::Refused { .. } => Self::Refused,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct WalletPayment {
    pub id: String,
    /// The action's name, as in the wallet: send, stake, lock_up, ...
    pub kind: String,
    pub to: Option<String>, pub amount: u64, pub fee: u64, pub state: PaymentState,
    pub height: Option<u64>, pub time_ms: u64, pub sends: u32, pub node_said: Option<String>,
    /// Nothing was sent yet: another wallet has to sign it before this time.
    pub other_signs_until_ms: Option<u64>,
}
impl From<model::Payment> for WalletPayment {
    fn from(p: model::Payment) -> Self {
        let (kind, to) = match &p.action {
            Action::Send { to, .. } => ("send", Some(to.clone())),
            Action::Stake { .. } => ("stake", None),
            Action::Unstake { .. } => ("unstake", None),
            Action::Bond { .. } => ("bond", None),
            Action::Unbond { .. } => ("unbond", None),
            Action::Withdraw { .. } => ("withdraw", None),
            Action::Faucet { .. } => ("faucet", None),
            Action::LockUp { template: Template::Allowance { to, .. }, .. } => ("budget", Some(to.clone())),
            Action::LockUp { template: Template::Timelock { to, .. }, .. } => ("lock_up", Some(to.clone())),
            Action::LockUp { .. } => ("lock_up", None),
            Action::Release { .. } => ("release", None),
            Action::Combine {} => ("combine", None),
            Action::PrivateIn { .. } => ("private_in", None),
            Action::PrivateSend { to, .. } => ("private_send", Some(to.clone())),
            Action::PrivateOut { to, .. } => ("private_out", to.clone()),
            Action::PrivateCombine {} => ("private_combine", None),
            Action::OfflineDeposit { .. } => ("offline_deposit", None),
            Action::OfflineWithdraw { .. } => ("offline_withdraw", None),
            Action::OfflineRegister { .. } => ("offline_register", None),
            Action::OfflineMake { .. } => ("offline_make", None),
            Action::OfflineClaim { .. } => ("offline_claim", None),
            Action::CancelRecovery {} => ("cancel_recovery", None),
            Action::Collect { from } => ("collect", Some(from.clone())),
            Action::Recover { from } => ("recover", Some(from.clone())),
            Action::Cancel { .. } => ("cancel", None),
            Action::IslandOpen { .. } | Action::IslandJoin { .. } | Action::IslandLeave { .. } | Action::IslandCollect { .. } | Action::IslandLock { .. } | Action::IslandClaim { .. } | Action::IslandReport { .. } => ("island", None),
            Action::ProgramPublish { .. } => ("program_publish", None),
            Action::ProgramStart { .. } => ("program_start", None),
            Action::ProgramCall { .. } => ("program_call", None),
            Action::ProgramUpgrade { .. } => ("program_upgrade", None),
            Action::AssetSend { to, .. } => ("asset_send", Some(to.clone())),
        };
        let amount = match &p.action { Action::Faucet { amount } | Action::Unbond { amount, .. } | Action::OfflineWithdraw { amount } => *amount, a => a.amount() };
        let state = PaymentState::from(&p.status);
        let (height, time_ms) = match p.status { Status::Final { height, time_ms } => (Some(height), time_ms), _ => (None, p.created_ms) };
        Self { id: p.id.to_string(), kind: kind.into(), to, amount, fee: p.fee, state, height, time_ms, sends: p.sends, node_said: p.node_said,
            other_signs_until_ms: p.joint.filter(|j| j.waits).map(|j| j.until_ms) }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct HistoryEntry { pub id: String, pub kind: String, pub height: u64, pub time_ms: u64,
    /// What this wallet gained and lost, change taken out. One of them is 0.
    pub gained: u64, pub lost: u64,
    /// The same for private money.
    pub private_gained: u64, pub private_lost: u64,
    pub fee: u64, pub with: Vec<String> }
impl From<model::TxFact> for HistoryEntry {
    fn from(t: model::TxFact) -> Self {
        Self { id: t.id.to_string(), kind: t.kind, height: t.height, time_ms: t.time_ms, gained: t.received.saturating_sub(t.sent), lost: t.sent.saturating_sub(t.received),
            private_gained: t.private_received.saturating_sub(t.private_sent), private_lost: t.private_sent.saturating_sub(t.private_received), fee: t.fee, with: t.with }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct StakePosition { pub id: String, pub kind: String, pub amount: u64, pub ready_ms: Option<u64>,
    /// Of a wallet taken over; its address.
    pub of: Option<String> }
impl From<model::Position> for StakePosition {
    fn from(p: model::Position) -> Self {
        let kind = match p.kind { PositionKind::Stake => "stake", PositionKind::Bond => "bond", PositionKind::Unbonding => "unbonding" };
        Self { id: p.id.to_string(), kind: kind.into(), amount: p.amount, ready_ms: p.ready_ms, of: p.owner }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BudgetView { pub note: String, pub left: u64, pub from: String, pub to: String, pub limit: u64, pub period_ms: u64, pub revocable: bool, pub expires_at_ms: Option<u64>, pub available_now: u64, pub next_period_ms: u64 }
impl BudgetView {
    pub(crate) fn of(n: wallet::LockedNote) -> Option<Self> {
        match n.lock {
            LockView::Allowance { from, to, limit, period_ms, revocable, expires_at_ms, available_now, next_period_ms, .. } =>
                Some(Self { note: n.id.to_string(), left: n.value, from, to, limit, period_ms, revocable, expires_at_ms, available_now, next_period_ms }),
            _ => None,
        }
    }
}

/// Coins that wait for a time or for somebody. Limits have a list of their own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LockItem { pub note: String, pub value: u64, pub what: LockKind, /** Touching it brings the coins into the balance. */ pub claimable: bool }
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum LockKind {
    /// Not before a date.
    Until { to: String, at_ms: u64 },
    /// Against a secret; from then on back to whoever locked them.
    Secret { to: String, back_ms: u64 },
    /// Several approvals.
    Several { needed: u8, members: u32 },
}
impl LockItem {
    pub(crate) fn of(n: wallet::LockedNote, now_ms: u64, me: &str) -> Option<Self> {
        let what = match n.lock {
            LockView::Timelock { to, unlock_at_ms } => LockKind::Until { to, at_ms: unlock_at_ms },
            LockView::Hashlock { to, refund_at_ms, .. } => LockKind::Secret { to, back_ms: refund_at_ms },
            LockView::MultiKey { needed, members } => LockKind::Several { needed, members: u32::try_from(members.len()).unwrap_or(u32::MAX) },
            LockView::Allowance { .. } => return None,
        };
        let claimable = matches!(&what, LockKind::Until { to, at_ms } if to == me && *at_ms <= now_ms);
        Some(Self { note: n.id.to_string(), value: n.value, what, claimable })
    }
}

/// `private`: `to` is a private address (bhrp2...).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MoneyRequest { pub to: String, pub private: bool, pub amount: Option<u64>, pub note: Option<String> }

/// What the last look at the network brought.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SyncResult { pub height: u64,
    /// Why private or offline money could not be refreshed. The rest was.
    pub private_error: Option<String>, pub offline_error: Option<String>,
    /// The same for the assets and contracts of this wallet.
    pub contract_error: Option<String>,
    /// Why nobody could say whether a recovery is running.
    pub recovery_error: Option<String> }

/// `dark`: row by row, true is dark.
#[derive(Clone, Debug, uniffi::Record)]
pub struct QrCode { pub size: u32, pub dark: Vec<bool> }
