//! The app's vault, the contract `savings.bhs`, in words a screen can use.
//!
//! Two keys, the owner's in daily use and a recovery key kept elsewhere.
//! No single one can empty it at once. What each may do in which stage is
//! decided by the contract; `can` only repeats it for the buttons.
use crate::error::{Result, WalletError};
use crate::model::Id;
use crate::programs::Code;
use bhram_core::{Address, OwnerCommit};
use bhram_programs::Contract;
use bhram_vm::{Field, Value};
use serde::{Deserialize, Serialize};

const HOUR_MS: u64 = 60 * 60_000;
/// As written in savings.bhs; a test compares them.
pub const OWNER_WAIT_MS: u64 = 24 * HOUR_MS;
pub const RECOVERY_WAIT_MS: u64 = 7 * 24 * HOUR_MS;
pub const DISPUTE_WAIT_MS: u64 = 30 * 24 * HOUR_MS;

/// What a recovery wallet should have for fees: dozens of a no, a fetch and
/// a finish. Whoever steals its key can take this too, so it is little.
pub const FEE_COINS: u64 = 100_000;
/// With less it counts as empty; still enough for a few.
pub const FEE_COINS_LOW: u64 = 10_000;

/// The contract behind the vault, compiled from its source.
pub fn code() -> Result<&'static Code> {
    static CODE: std::sync::OnceLock<Option<Code>> = std::sync::OnceLock::new();
    CODE.get_or_init(|| {
        let (_, source) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "savings")?;
        Code::read(bhram_lang::compile(source).ok()?.bytes).ok()
    }).as_ref().ok_or(WalletError::Internal("the vault's rules"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Nobody has asked for anything.
    Quiet,
    /// The owner's key asked for some of it. 24 hours.
    Owner,
    /// The recovery key asked for everything. 7 days, or 30 after a no.
    Recovery,
    /// Both keys sent everything to an address. 24 hours.
    Both,
    /// One key said no to the other. The owner alone cannot ask any more.
    Dispute,
    /// The node knows no such vault any more, so it paid everything out. It
    /// cannot prove that, so the last proven state stays here.
    Closed,
}

/// A vault as last proven against a certified block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub owner: String,
    pub recovery: String,
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    pub stage: Stage,
    /// Only counts in the stage `Owner`.
    #[serde(with = "crate::amount::micro")] pub sum: u64,
    pub target: String,
    pub ready_ms: u64,
}

/// Read a contract that runs the vault's code.
pub fn read(c: &Contract) -> Result<Record> {
    let p = &code()?.package;
    let odd = || WalletError::BadNode("a vault that does not fit its code".into());
    let terms = p.decode_values(&p.terms, &c.terms).map_err(|_| odd())?;
    let state = p.decode_values(&p.state, &c.state).map_err(|_| odd())?;
    let get = |f: &[Field], v: &[Value], n: &str| f.iter().zip(v).find(|(f, _)| f.name == n).map(|(_, v)| v.clone()).ok_or_else(odd);
    let key = |v: Value| if let Value::Key(k) = v { Ok(Address(OwnerCommit(k)).to_string()) } else { Err(odd()) };
    Ok(Record {
        owner: key(get(&p.terms, &terms, "owner")?)?,
        recovery: key(get(&p.terms, &terms, "recovery")?)?,
        amount: *c.holds.first().ok_or_else(odd)?,
        stage: match get(&p.state, &state, "stage")? {
            Value::Enum(0) => Stage::Quiet, Value::Enum(1) => Stage::Owner, Value::Enum(2) => Stage::Recovery,
            Value::Enum(3) => Stage::Both, Value::Enum(4) => Stage::Dispute, _ => return Err(odd()) },
        sum: if let Value::Amount(n) = get(&p.state, &state, "sum")? { n } else { return Err(odd()) },
        target: key(get(&p.state, &state, "target")?)?,
        ready_ms: if let Value::Time(n) = get(&p.state, &state, "ready")? { n } else { return Err(odd()) },
    })
}

/// What a wallet can do with a vault now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    /// Anyone: put coins in.
    PutIn,
    /// Owner: ask for some of it.
    Ask,
    /// Owner: take the own request back.
    TakeBack,
    /// Owner: everything to the recovery address at once. NEVER offer it
    /// without asking whether the recovery wallet is still in safe hands.
    Rescue,
    /// Owner: no to the recovery key.
    RefuseFetch,
    /// Recovery: no to the owner's key.
    Refuse,
    /// Recovery: ask for everything.
    Fetch,
    /// Both together: everything to any address, after 24 hours.
    Agree,
    /// Anyone: pay out what was asked for; its wait is over.
    Finish,
    /// Owner: send the recovery wallet a few coins for fees.
    Feed,
}

/// Something a person wants done with a vault.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Publish the vault's code. Once for the whole network.
    Rules {},
    /// A new vault of this wallet. `recovery`: another wallet's address.
    Start { #[serde(with = "crate::amount::micro")] amount: u64, recovery: String },
    PutIn { vault: Id, #[serde(with = "crate::amount::micro")] amount: u64 },
    /// `to`: this wallet if not given.
    Ask { vault: Id, #[serde(with = "crate::amount::micro")] amount: u64, #[serde(default)] to: Option<String> },
    TakeBack { vault: Id },
    Rescue { vault: Id },
    RefuseFetch { vault: Id },
    Refuse { vault: Id },
    Fetch { vault: Id },
    /// Needs both keys. If this wallet has only one, the payment waits for
    /// the other wallet: hand over `joint_text`.
    Agree { vault: Id, to: String },
    Finish { vault: Id },
    /// Send `FEE_COINS` to the recovery wallet, as an ordinary payment.
    Feed { vault: Id },
}
impl Act {
    pub fn vault(&self) -> Option<Id> {
        match self {
            Self::Rules {} | Self::Start { .. } => None,
            Self::PutIn { vault, .. } | Self::Ask { vault, .. } | Self::TakeBack { vault } | Self::Rescue { vault } | Self::RefuseFetch { vault }
            | Self::Refuse { vault } | Self::Fetch { vault } | Self::Agree { vault, .. } | Self::Finish { vault } | Self::Feed { vault } => Some(*vault),
        }
    }
}

/// Coins that leave a vault unless somebody says no.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Leaving {
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    /// Show it in full.
    pub to: String,
    /// `to` is this wallet, or one it has taken over.
    pub to_me: bool,
    pub ready_ms: u64,
    /// 0: they can go in the next block. A no still counts until they do.
    pub left_ms: u64,
    /// This device's own payment list has the request. Other devices with
    /// the same words, and thieves, make requests that are not here.
    pub asked_here: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VaultView {
    pub vault: Id,
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    pub owner: String,
    pub recovery: String,
    /// What this wallet is here; both after it took one of them over.
    pub is_owner: bool,
    pub is_recovery: bool,
    /// The recovered wallet this role came from, if not from this one.
    pub inherited: Option<String>,
    pub stage: Stage,
    pub leaving: Option<Leaving>,
    /// SHOW THIS LOUDLY: coins are leaving and this wallet can say no.
    pub alarm: bool,
    /// The recovery wallet has no coins for fees, says the node. Then it
    /// can neither say no nor fetch. Show it until it is mended.
    pub recovery_empty: bool,
    pub can: Vec<Move>,
}

impl Record {
    pub fn can(&self, owner: bool, recovery: bool, over: bool) -> Vec<Move> {
        use Move::*;
        let mut out = Vec::new();
        let mut add = |yes: bool, m: Move| if yes { out.push(m); };
        let s = self.stage;
        if s == Stage::Closed || !(owner || recovery) { return out; }
        let asked = matches!(s, Stage::Owner | Stage::Recovery | Stage::Both);
        add(matches!(s, Stage::Quiet | Stage::Owner), PutIn);
        add(owner && s == Stage::Quiet, Ask);
        add(owner && s == Stage::Owner, TakeBack);
        add(owner && s == Stage::Recovery, RefuseFetch);
        add(recovery && s == Stage::Owner, Refuse);
        add(recovery && matches!(s, Stage::Quiet | Stage::Dispute), Fetch);
        add(true, Agree);
        add(asked && over, Finish);
        add(owner, Rescue);
        out
    }

    /// `mine`: addresses this wallet signs for. `now_ms`: the chain's time.
    pub fn view(&self, vault: Id, mine: &[String], now_ms: u64, asked_here: bool, poor: bool) -> Option<VaultView> {
        let has = |a: &String| mine.contains(a);
        let (is_owner, is_recovery) = (has(&self.owner), has(&self.recovery));
        if !is_owner && !is_recovery { return None; }
        let amount = match self.stage { Stage::Owner => Some(self.sum), Stage::Recovery | Stage::Both => Some(self.amount), _ => None };
        let leaving = amount.map(|amount| Leaving { amount, to: self.target.clone(), to_me: has(&self.target), ready_ms: self.ready_ms,
            left_ms: self.ready_ms.saturating_sub(now_ms), asked_here });
        let mut can = self.can(is_owner, is_recovery, leaving.as_ref().is_some_and(|l| l.left_ms == 0));
        let recovery_empty = poor && self.stage != Stage::Closed;
        if recovery_empty && !is_recovery { can.push(Move::Feed); }
        let no = [Move::TakeBack, Move::RefuseFetch, Move::Refuse, Move::Rescue];
        Some(VaultView { vault, amount: self.amount, owner: self.owner.clone(), recovery: self.recovery.clone(), is_owner, is_recovery,
            inherited: [&self.owner, &self.recovery].into_iter().find(|a| has(a) && mine.first() != Some(*a)).cloned(),
            stage: self.stage, alarm: leaving.is_some() && can.iter().any(|m| no.contains(m)), recovery_empty, leaving, can })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waits_and_stages_are_those_of_the_source() {
        let source = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "savings").unwrap().1;
        for (name, text, ms) in [("OWNER_WAIT", "24 hours", OWNER_WAIT_MS), ("RECOVERY_WAIT", "7 days", RECOVERY_WAIT_MS), ("DISPUTE_WAIT", "30 days", DISPUTE_WAIT_MS)] {
            assert!(source.contains(&format!("const {name}: Int = {text};")), "{name}");
            let (n, unit) = text.split_once(' ').unwrap();
            assert_eq!(n.parse::<u64>().unwrap() * if unit == "days" { 24 } else { 1 } * HOUR_MS, ms);
        }
        let p = &code().unwrap().package;
        assert_eq!(p.enums[0].variants, ["Quiet", "Owner", "Recovery", "Both", "Dispute"]);
        assert_eq!((p.holds.len(), p.upgrade.is_none()), (1, true), "one kind of money, and nobody can change the code");
    }

    #[test]
    fn a_vault_of_others_is_not_shown() {
        let r = Record { owner: "o".into(), recovery: "r".into(), amount: 9, stage: Stage::Owner, sum: 4, target: "t".into(), ready_ms: 100 };
        let see = |mine: &[&str], now| r.view(Id([1; 32]), &mine.iter().map(|m| m.to_string()).collect::<Vec<_>>(), now, false, false);
        assert_eq!(see(&["x"], 0), None);
        let v = see(&["n", "o"], 40).unwrap();
        assert_eq!((v.is_owner, v.is_recovery, v.inherited.as_deref(), v.alarm), (true, false, Some("o"), true));
        let l = v.leaving.unwrap();
        assert_eq!((l.amount, l.left_ms, l.to_me), (4, 60, false));
        assert!(!v.can.contains(&Move::Finish) && see(&["r"], 100).unwrap().can.contains(&Move::Finish));
        assert_eq!(see(&["r"], 100).unwrap().can, [Move::PutIn, Move::Refuse, Move::Agree, Move::Finish]);
    }
}
