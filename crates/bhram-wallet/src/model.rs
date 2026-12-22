//! What the wallet remembers and what it asks of the chain.
use crate::error::Result;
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
    Send { to: String, amount: u64, #[serde(default)] note: Option<String> },
    Stake { amount: u64 },
    Unstake { position: Id },
    /// Lock a bond behind a validator. `validator` is the validator's own
    /// signed consent, as produced by its node.
    Bond { validator: String, amount: u64 },
    Unbond { validator: Id, amount: u64 },
    Withdraw { position: Id },
    /// Pay into a BHRAM Script template.
    LockUp { template: Template, amount: u64, #[serde(default)] note: Option<String> },
    /// Take money out of a template.
    Release { note: Id, #[serde(default)] with: Unlock },
    /// Join small notes into one.
    Combine {},
    /// Give up on an unfinished payment by spending the same money back to
    /// yourself. Only one of the two can ever become final.
    Cancel { payment: Id },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "template", rename_all = "snake_case", deny_unknown_fields)]
pub enum Template {
    Timelock { to: String, after_ms: u64 },
    Hashlock { to: String, hash: Id, refund_to: String, refund_after_ms: u64 },
    MultiKey { needed: u8, members: Vec<String> },
    Allowance { to: String, per_period: u64, period_ms: u64 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unlock {
    #[serde(default, skip_serializing_if = "Option::is_none")] pub preimage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub amount: Option<u64>,
    /// Signatures collected from the other members of a multi-key lock.
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub approvals: Vec<String>,
}

impl Action {
    /// Value that leaves the wallet's free notes, besides the fee.
    pub fn amount(&self) -> u64 {
        match self {
            Self::Send { amount, .. } | Self::Stake { amount } | Self::Bond { amount, .. }
            | Self::LockUp { amount, .. } => *amount,
            _ => 0,
        }
    }
}

/// A note paid to this wallet, proven to be in a certified block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteFact {
    pub id: Id,
    pub value: u64,
    pub height: u64,
    /// Script lock in the chain's own encoding, hex.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub lock: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionKind { Stake, Bond, Unbonding }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub id: Id,
    pub kind: PositionKind,
    pub amount: u64,
    /// When it can be taken out, for money on its way back.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub ready_ms: Option<u64>,
}

/// A transaction that touched this wallet, proven to be in a certified block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxFact {
    pub id: Id,
    pub height: u64,
    pub time_ms: u64,
    pub kind: String,
    /// Every note it spent, whoever owned it.
    pub spent: Vec<Id>,
    pub received: u64,
    pub sent: u64,
    pub fee: u64,
    /// Counterparty addresses, for display.
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub with: Vec<String>,
}

/// What a node said to a submitted transaction. None of it is proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submitted { Taken, Rejected { code: String, message: String }, NoAnswer }

/// The network's own rules: transaction building, signing, addresses.
pub trait Protocol {
    fn network(&self) -> &str;
    fn address(&self, secret: &Secret) -> Result<String>;
    fn valid_address(&self, address: &str) -> bool;
    fn max_inputs(&self) -> usize;
    /// Exact fee of `action` with this many wallet notes.
    fn fee(&self, action: &Action, notes: usize, change: bool) -> Result<u64>;
    /// Signed transaction bytes. The same arguments must give a transaction
    /// with the same id.
    fn sign(&self, secret: &Secret, plan: &Plan<'_>) -> Result<Signed>;
}

pub struct Plan<'a> {
    pub action: &'a Action,
    pub notes: &'a [NoteFact],
    pub extra: Option<&'a NoteFact>,
    pub change: u64,
    pub fee: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Signed { pub id: Id, pub bytes: Vec<u8> }

/// The chain as seen through one node. Everything returned as a fact has
/// been checked against certified blocks by the implementation; what a node
/// leaves out cannot be detected here, so callers never treat silence as
/// "did not happen". `trust` is the light client's own saved state.
#[allow(async_fn_in_trait)]
pub trait Chain {
    /// Height and time of the newest certified block.
    async fn tip(&self, trust: &mut String) -> Result<(u64, u64)>;
    /// Transactions of `address` in blocks above `after`, oldest first.
    async fn history(&self, trust: &mut String, address: &str, after: u64) -> Result<Vec<TxFact>>;
    /// Unspent notes. Ids in `known` were proven before.
    async fn notes(&self, trust: &mut String, address: &str, known: &BTreeMap<Id, NoteFact>)
        -> Result<Vec<NoteFact>>;
    async fn positions(&self, trust: &mut String, address: &str) -> Result<Vec<Position>>;
    async fn submit(&self, bytes: &[u8]) -> Submitted;
}

/// Exactly four states. "Draft" is a preview and is never stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Draft,
    Pending,
    Final { height: u64, time_ms: u64 },
    /// Proven impossible: another final transaction used the same money.
    Refused { by: Id },
}

impl Status {
    fn rank(&self) -> u8 {
        match self { Self::Draft => 0, Self::Pending => 1, Self::Refused { .. } => 2, Self::Final { .. } => 3 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub id: Id,
    pub draft: String,
    pub action: Action,
    pub inputs: Vec<Id>,
    pub input_total: u64,
    pub change: u64,
    pub fee: u64,
    /// The one and only signed transaction, hex. Resent, never rebuilt.
    pub raw: String,
    pub created_ms: u64,
    #[serde(flatten)] pub status: Status,
    pub sends: u32,
    pub last_send_ms: u64,
    /// The node's last complaint. Information for the person, not a state.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub node_said: Option<String>,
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
    pub synced_ms: u64,
    pub trust: String,
}

impl State {
    /// Combine with a copy of the same wallet that was saved elsewhere.
    /// No payment is ever lost and none goes back to an earlier state.
    pub fn merge(&mut self, other: Self) {
        self.backed_up |= other.backed_up;
        for p in other.payments { self.merge_payment(p); }
        if other.synced_height > self.synced_height {
            self.notes = other.notes;
            self.positions = other.positions;
            self.history = other.history;
            self.synced_height = other.synced_height;
            self.synced_ms = other.synced_ms;
            self.trust = other.trust;
        }
        self.settle();
    }

    pub fn merge_payment(&mut self, p: Payment) {
        match self.payments.iter_mut().find(|m| m.id == p.id) {
            Some(m) => {
                if p.status.rank() > m.status.rank() { m.status = p.status; }
                m.sends = m.sends.max(p.sends);
                m.last_send_ms = m.last_send_ms.max(p.last_send_ms);
            }
            None => self.payments.push(p),
        }
    }

    /// Notes that belong to payments that can still happen.
    pub fn reserved(&self) -> BTreeSet<Id> {
        self.payments.iter().filter(|p| p.status == Status::Pending)
            .flat_map(|p| p.inputs.iter().copied()).collect()
    }

    /// Bring payments in line with proven history. This is the only place
    /// where a payment becomes final or refused.
    pub fn settle(&mut self) {
        let mut spent: BTreeMap<Id, &TxFact> = BTreeMap::new();
        for t in &self.history { for n in &t.spent { spent.insert(*n, t); } }
        for p in &mut self.payments {
            if p.status != Status::Pending { continue; }
            if let Some(t) = p.inputs.iter().find_map(|i| spent.get(i)) {
                p.status = if t.id == p.id {
                    Status::Final { height: t.height, time_ms: t.time_ms }
                } else { Status::Refused { by: t.id } };
                p.node_said = None;
            }
        }
        // Our own proof beats the node's claim that a note is unspent.
        self.notes.retain(|id, _| !spent.contains_key(id));
        let extra = self.history.len().saturating_sub(HISTORY_KEEP);
        self.history.drain(..extra);
    }

    /// (free, reserved by unfinished payments, script-locked)
    pub fn free_notes(&self) -> Vec<NoteFact> {
        let reserved = self.reserved();
        self.notes.values().filter(|n| n.lock.is_none() && !reserved.contains(&n.id)).cloned().collect()
    }
}
