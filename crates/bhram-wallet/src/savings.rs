//! The app's vaults in words a screen can use: `pocket.bhs`, with a daily
//! limit and an heir, is what every new wallet gets; `savings.bhs` is the
//! plain one for two keys.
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

/// The heir may ask after so long without a signature, and waits then.
pub const SILENCE_MS: u64 = 365 * 24 * HOUR_MS;
pub const HEIR_WAIT_MS: u64 = 30 * 24 * HOUR_MS;
/// Payments out of the pocket in 24 hours.
pub const DAY_PAYMENTS: usize = 16;

/// The contract with the pocket.
pub fn pocket_code() -> Result<&'static Code> {
    static CODE: std::sync::OnceLock<Option<Code>> = std::sync::OnceLock::new();
    CODE.get_or_init(|| Code::read(bhram_programs::POCKET.to_vec()).ok()).as_ref().ok_or(WalletError::Internal("the pocket's rules"))
}
/// Whether this is the code of one of the two.
pub fn known(package: Id) -> bool { [code(), pocket_code()].into_iter().flatten().any(|c| c.id == package) }

/// The contract behind the vault, as every network has it.
pub fn code() -> Result<&'static Code> {
    static CODE: std::sync::OnceLock<Option<Code>> = std::sync::OnceLock::new();
    CODE.get_or_init(|| Code::read(bhram_programs::SAVINGS.to_vec()).ok()).as_ref().ok_or(WalletError::Internal("the vault's rules"))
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
    /// The safe of `target` that is to take it.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub into: Option<Id>,
    pub ready_ms: u64,
    /// Only the contract with a pocket has it.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub pocket: Option<PocketRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PocketRecord {
    /// As the contract has it; a raise that is due may be in `raise` still.
    #[serde(with = "crate::amount::micro")] pub limit: u64,
    /// A higher limit and from when it counts.
    pub raise: Option<(u64, u64)>,
    /// What it paid lately, and when.
    pub outs: Vec<(u64, u64)>,
    /// The owner: nobody.
    pub heir: String,
    /// Last signature of either key.
    pub seen_ms: u64,
    /// The heir asked, and gets everything then.
    pub heir_ready_ms: Option<u64>,
}
impl PocketRecord {
    pub fn limit_at(&self, now_ms: u64) -> u64 { self.raise.filter(|r| r.1 <= now_ms).map_or(self.limit, |r| r.0) }
    fn recent(&self, now_ms: u64) -> impl Iterator<Item = u64> + '_ {
        self.outs.iter().filter(move |o| o.1.saturating_add(OWNER_WAIT_MS) > now_ms).map(|o| o.0)
    }
    /// What it pays at once now, if there is as much.
    pub fn left(&self, now_ms: u64) -> u64 {
        if self.recent(now_ms).count() >= DAY_PAYMENTS { return 0; }
        self.limit_at(now_ms).saturating_sub(self.recent(now_ms).fold(0, u64::saturating_add))
    }
}
impl Record {
    /// What leaves at once now with the owner's key.
    pub fn left(&self, now_ms: u64) -> u64 {
        let free = match self.stage { Stage::Quiet => self.amount, Stage::Owner => self.amount.saturating_sub(self.sum), _ => return 0 };
        self.pocket.as_ref().map_or(0, |p| p.left(now_ms).min(free))
    }
    pub fn takes_coins(&self) -> bool { matches!(self.stage, Stage::Quiet | Stage::Owner) }
}

/// The last value of a payment out of the pocket: the receiver's own safe.
pub fn door(into: Option<Id>) -> String { format!("#{}", into.unwrap_or(Id([0; 32]))) }
/// The same read back.
pub fn door_of(v: &str) -> Option<Id> { v.strip_prefix('#').and_then(|h| h.parse().ok()).filter(|i| *i != Id([0; 32])) }

/// Read a contract that runs the vault's code.
pub fn read(c: &Contract) -> Result<Record> {
    let with_pocket = c.package.0 == pocket_code()?.id.0;
    let p = if with_pocket { &pocket_code()?.package } else { &code()?.package };
    let odd = || WalletError::BadNode("a vault that does not fit its code".into());
    let terms = p.decode_values(&p.terms, &c.terms).map_err(|_| odd())?;
    let state = p.decode_values(&p.state, &c.state).map_err(|_| odd())?;
    let get = |f: &[Field], v: &[Value], n: &str| f.iter().zip(v).find(|(f, _)| f.name == n).map(|(_, v)| v.clone()).ok_or_else(odd);
    let at = |v: Value| if let Value::Time(n) = v { Ok(n) } else { Err(odd()) };
    let sum = |v: Value| if let Value::Amount(n) = v { Ok(n) } else { Err(odd()) };
    let yes = |v: Value| if let Value::Bool(b) = v { Ok(b) } else { Err(odd()) };
    let s = |n: &str| get(&p.state, &state, n);
    let key = |v: Value| if let Value::Key(k) = v { Ok(Address(OwnerCommit(k)).to_string()) } else { Err(odd()) };
    let pocket = if with_pocket {
        let Value::List(list) = s("outs")? else { return Err(odd()) };
        let outs = list.into_iter().map(|o| match o {
            Value::Struct(f) => match f.as_slice() { [Value::Amount(n), Value::Time(t)] => Ok((*n, *t)), _ => Err(odd()) },
            _ => Err(odd()),
        }).collect::<Result<_>>()?;
        Some(PocketRecord { limit: sum(s("limit")?)?, raise: if yes(s("raising")?)? { Some((sum(s("higher")?)?, at(s("higher_from")?)?)) } else { None }, outs,
            heir: key(s("heir")?)?, seen_ms: at(s("seen")?)?, heir_ready_ms: if yes(s("heir_asked")?)? { Some(at(s("heir_ready")?)?) } else { None } })
    } else { None };
    Ok(Record {
        pocket,
        owner: key(get(&p.terms, &terms, "owner")?)?,
        recovery: key(get(&p.terms, &terms, "recovery")?)?,
        amount: *c.holds.first().ok_or_else(odd)?,
        stage: match get(&p.state, &state, "stage")? {
            Value::Enum(0) => Stage::Quiet, Value::Enum(1) => Stage::Owner, Value::Enum(2) => Stage::Recovery,
            Value::Enum(3) => Stage::Both, Value::Enum(4) => Stage::Dispute, _ => return Err(odd()) },
        sum: sum(s("sum")?)?,
        target: key(get(&p.state, &state, "target")?)?,
        into: if with_pocket { match s("into")? { Value::Hash(h) => Some(Id(h)).filter(|i| i.0 != [0; 32]), _ => return Err(odd()) } } else { None },
        ready_ms: at(s("ready")?)?,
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
    /// Owner: pay out of the pocket at once.
    Spend,
    /// Owner: lower counts at once, higher after 24 hours.
    SetLimit,
    SetHeir,
    /// Either key: a sign of life. It sends an heir away who has asked.
    Alive,
    /// Heir: ask for everything after a year of silence. 30 days.
    Inherit,
    /// Anyone: pay out what the heir asked for.
    FinishInherit,
}

/// Something a person wants done with a vault.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// A new vault of this wallet. `recovery`: another wallet's address.
    Start { #[serde(with = "crate::amount::micro")] amount: u64, recovery: String },
    /// The safe every wallet starts with. `limit`: what leaves in 24 hours at
    /// once. `heir`: nobody if not given.
    StartPocket { #[serde(with = "crate::amount::micro")] amount: u64, recovery: String, #[serde(with = "crate::amount::micro")] limit: u64,
        #[serde(default)] heir: Option<String> },
    Spend { vault: Id, #[serde(with = "crate::amount::micro")] amount: u64, to: String },
    SetLimit { vault: Id, #[serde(with = "crate::amount::micro")] limit: u64 },
    SetHeir { vault: Id, #[serde(default)] heir: Option<String> },
    Alive { vault: Id },
    Inherit { vault: Id },
    FinishInherit { vault: Id },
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
            Self::Start { .. } | Self::StartPocket { .. } => None,
            Self::Spend { vault, .. } | Self::SetLimit { vault, .. } | Self::SetHeir { vault, .. } | Self::Alive { vault } | Self::Inherit { vault }
            | Self::FinishInherit { vault } | Self::PutIn { vault, .. } | Self::Ask { vault, .. } | Self::TakeBack { vault } | Self::Rescue { vault } | Self::RefuseFetch { vault }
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
    /// The safe they go into, if it takes them; `to` is its recovery
    /// address then.
    #[serde(skip_serializing_if = "Option::is_none")] pub into: Option<String>,
    /// SHOW LOUDLY: that safe has been closed or stopped since. The coins
    /// would go to `to`, its recovery address, and that key may be the
    /// stolen one. Ask the receiver before they go; `take_back` stops them.
    /// The wallet does not finish such a request by itself.
    #[serde(default)] pub shut: bool,
    pub ready_ms: u64,
    /// 0: they can go in the next block. A no still counts until they do.
    pub left_ms: u64,
    /// This device's own payment list has the request. Other devices with
    /// the same words, and thieves, make requests that are not here.
    pub asked_here: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PocketView {
    #[serde(with = "crate::amount::micro")] pub limit: u64,
    /// What it pays at once now.
    #[serde(with = "crate::amount::micro")] pub left: u64,
    /// A higher limit that waits: how much and from when.
    pub raise: Option<(u64, u64)>,
    /// None: nobody.
    pub heir: Option<String>,
    pub seen_ms: u64,
    /// From then on the heir may ask if nobody signs before.
    pub heir_from_ms: u64,
    /// SHOW THIS LOUDLY to the owner: the heir asked and gets all then.
    pub heir_ready_ms: Option<u64>,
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
    pub is_heir: bool,
    /// None for the plain vault with two keys.
    pub pocket: Option<PocketView>,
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
        let heir = self.pocket.as_ref().map(|p| &p.heir).filter(|h| **h != self.owner);
        let is_heir = heir.is_some_and(has);
        if !is_owner && !is_recovery && !is_heir { return None; }
        let amount = match self.stage { Stage::Owner => Some(self.sum), Stage::Recovery | Stage::Both => Some(self.amount), _ => None };
        let leaving = amount.map(|amount| Leaving { amount, to: self.target.clone(), into: self.into.filter(|_| self.stage == Stage::Owner).and_then(|i| bhram_core::contract_text(&i.0).ok()), to_me: has(&self.target), ready_ms: self.ready_ms,
            left_ms: self.ready_ms.saturating_sub(now_ms), asked_here, shut: false });
        let mut can = self.can(is_owner, is_recovery, leaving.as_ref().is_some_and(|l| l.left_ms == 0));
        if let Some(p) = self.pocket.as_ref().filter(|_| self.stage != Stage::Closed) {
            let mut add = |yes: bool, m: Move| if yes { can.push(m); };
            add(is_recovery && self.stage == Stage::Quiet, Move::Refuse);
            add(is_owner && self.left(now_ms) > 0, Move::Spend);
            add(is_owner && self.takes_coins(), Move::SetLimit);
            add(is_owner && self.takes_coins(), Move::SetHeir);
            add(is_owner || is_recovery, Move::Alive);
            add(is_heir && p.heir_ready_ms.is_none() && p.seen_ms.saturating_add(SILENCE_MS) <= now_ms, Move::Inherit);
            add(p.heir_ready_ms.is_some_and(|t| t <= now_ms), Move::FinishInherit);
        }
        let heir_comes = (is_owner || is_recovery) && self.pocket.as_ref().is_some_and(|p| p.heir_ready_ms.is_some());
        let pocket = self.pocket.as_ref().map(|p| PocketView { limit: p.limit_at(now_ms), left: self.left(now_ms), raise: p.raise.filter(|r| r.1 > now_ms),
            heir: heir.cloned(), seen_ms: p.seen_ms, heir_from_ms: p.seen_ms.saturating_add(SILENCE_MS), heir_ready_ms: p.heir_ready_ms });
        let recovery_empty = poor && self.stage != Stage::Closed;
        if recovery_empty && !is_recovery { can.push(Move::Feed); }
        let no = [Move::TakeBack, Move::RefuseFetch, Move::Refuse, Move::Rescue];
        Some(VaultView { vault, amount: self.amount, owner: self.owner.clone(), recovery: self.recovery.clone(), is_owner, is_recovery, is_heir, pocket,
            inherited: [&self.owner, &self.recovery].into_iter().find(|a| has(a) && mine.first() != Some(*a)).cloned(),
            stage: self.stage, alarm: self.stage != Stage::Closed && (heir_comes || leaving.is_some() && can.iter().any(|m| no.contains(m))), recovery_empty, leaving, can })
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
    fn the_pocket_has_the_same_stages_and_waits() {
        let source = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "pocket").unwrap().1;
        for t in ["DAY: Int = 24 hours", "RECOVERY_WAIT: Int = 7 days", "DISPUTE_WAIT: Int = 30 days", "SILENCE: Int = 365 days", "HEIR_WAIT: Int = 30 days", "outs: List<Out, 16>"] {
            assert!(source.contains(t), "{t}");
        }
        let p = &pocket_code().unwrap().package;
        assert_eq!(p.enums[0].variants, ["Quiet", "Owner", "Recovery", "Both", "Dispute"]);
        assert!(p.holds.len() == 1 && p.upgrade.is_none() && known(pocket_code().unwrap().id) && known(code().unwrap().id));
    }

    #[test]
    fn what_is_left_of_a_pocket() {
        let p = PocketRecord { limit: 50, raise: Some((80, 1_000)), outs: vec![(30, 10), (5, 500)], heir: "o".into(), seen_ms: 0, heir_ready_ms: None };
        let mut r = Record { owner: "o".into(), recovery: "r".into(), amount: 900, stage: Stage::Quiet, sum: 0, target: "t".into(), into: None, ready_ms: 0, pocket: Some(p) };
        assert_eq!((r.left(600), r.left(1_000), r.left(OWNER_WAIT_MS + 10), r.left(OWNER_WAIT_MS + 500)), (15, 45, 75, 80));
        (r.stage, r.sum) = (Stage::Owner, 890);
        assert_eq!(r.left(1_000), 10);
        r.stage = Stage::Dispute;
        assert_eq!(r.left(1_000), 0);
        if let Some(p) = &mut r.pocket { p.outs = vec![(1, 500); 16]; }
        r.stage = Stage::Quiet;
        assert_eq!(r.left(1_000), 0, "sixteen a day");
    }

    #[test]
    fn a_vault_of_others_is_not_shown() {
        let r = Record { owner: "o".into(), recovery: "r".into(), amount: 9, stage: Stage::Owner, sum: 4, target: "t".into(), into: None, ready_ms: 100, pocket: None };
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
