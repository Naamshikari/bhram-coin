//! What the window is told. Mirrors ui/src/api.ts; `tests/contract.test.ts`
//! checks that the names agree.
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
    Locked,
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

/// Parts whose other half is connected. Off until it is: the window
/// then explains the part and offers nothing to press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ready {
    pub private: bool,
    pub offline: bool,
    pub budgets: bool,
    pub zones: bool,
    pub nym: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UpdateView {
    pub configured: bool,
    pub available: Option<String>,
    pub installing: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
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
    // Filled by the crates that provide them; see `ready`.
    pub hidden: Option<()>,
    pub offline: Option<()>,
    pub budgets: Vec<BudgetView>,
    pub zones: [(); 0],
    pub update: UpdateView,
    pub faucet: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub draft: String,
    pub to: String,
    pub amount: Micro,
    pub fee: Micro,
    pub total: Micro,
    pub left: Micro,
    #[serde(rename = "self")]
    pub own: bool,
    pub again: bool,
}
