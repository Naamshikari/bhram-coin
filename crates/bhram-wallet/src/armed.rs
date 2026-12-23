//! Money locked for one shop before the tap: the contract `armed.bhs` of
//! bhram-slip as this wallet reads it. At the till the payer signs a price
//! by showing secrets; the shop checks them without a network. See
//! docs/SLIPS.md, section 7.
use crate::error::{Result, WalletError};
use crate::model::{Action, Id};
use crate::programs::Code;
use bhram_core::{Address, OwnerCommit};
use bhram_programs::Contract;
use bhram_vm::{Field, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use bhram_slip::armed::SHOP_MARGIN_MS;
use bhram_slip::armed::{Armed, ArmedKeys, CONTRACT, MAX_MARKS};

/// Smallest step of a price, 0.01 BHRAM. Larger pots take larger steps.
pub const GRAIN: u64 = 10_000;
/// Under two hours the shop would have less than one left at the till.
pub const MIN_LIFE_MS: u64 = 2 * 60 * 60_000;
/// The contract allows no more.
pub const MAX_LIFE_MS: u64 = 7 * 24 * 60 * 60_000;

/// The contract, compiled from its source.
pub fn code() -> Result<&'static Code> {
    static CODE: std::sync::OnceLock<Option<Code>> = std::sync::OnceLock::new();
    CODE.get_or_init(|| Code::read(bhram_lang::compile(CONTRACT).ok()?.bytes).ok()).as_ref().ok_or(WalletError::Internal("the rules of armed money"))
}
/// Does this start such a contract?
pub fn starts(a: &Action) -> bool {
    matches!(a, Action::ProgramStart { package, .. } if code().is_ok_and(|c| c.id == *package))
}
/// Shop and sum, if this starts one.
fn bargain(a: &Action) -> Option<(&str, &str)> {
    match a {
        Action::ProgramStart { values, .. } if starts(a) => Some((values.get(1)?.as_str(), values.get(5)?.as_str())),
        _ => None,
    }
}
/// Two locks for the same shop and sum are the same plan: secrets and end
/// are made new after a wait.
pub fn same_plan(a: &Action, b: &Action) -> bool { bargain(a).is_some_and(|x| bargain(b) == Some(x)) }
/// The shop that gets it.
pub fn shop(a: &Action) -> Option<String> { bargain(a).map(|(s, _)| s.trim_start_matches('@').to_string()) }
/// When it comes back, by its own values.
pub(crate) fn ends(a: &Action) -> Option<u64> {
    match a {
        Action::ProgramStart { values, .. } if starts(a) => values.get(4)?.strip_suffix(" ms")?.parse().ok(),
        _ => None,
    }
}

/// One contract as last proven.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub payer: String,
    pub shop: String,
    #[serde(with = "crate::amount::micro")] pub pot: u64,
    #[serde(with = "crate::amount::micro")] pub grain: u64,
    pub marks: Vec<Id>,
    pub end_ms: u64,
}
impl Record {
    pub(crate) fn armed(&self, contract: Id) -> Armed {
        Armed { contract: contract.0, pot: self.pot, grain: self.grain, marks: self.marks.iter().map(|m| m.0).collect(), end_ms: self.end_ms }
    }
    /// The shop takes no promise after this.
    pub fn take_until_ms(&self) -> u64 { self.end_ms.saturating_sub(SHOP_MARGIN_MS) }
}
pub fn read(c: &Contract) -> Result<Record> {
    let p = &code()?.package;
    let odd = || WalletError::BadNode("locked money that does not fit its code".into());
    let terms = p.decode_values(&p.terms, &c.terms).map_err(|_| odd())?;
    let get = |f: &[Field], n: &str| f.iter().zip(&terms).find(|(f, _)| f.name == n).map(|(_, v)| v.clone()).ok_or_else(odd);
    let key = |n: &str| if let Value::Key(k) = get(&p.terms, n)? { Ok(Address(OwnerCommit(k)).to_string()) } else { Err(odd()) };
    let marks = match get(&p.terms, "marks")? {
        Value::List(l) if (1..=MAX_MARKS).contains(&l.len()) => l.into_iter().map(|v| if let Value::Hash(h) = v { Ok(Id(h)) } else { Err(odd()) }).collect::<Result<_>>()?,
        _ => return Err(odd()),
    };
    Ok(Record {
        payer: key("payer")?,
        shop: key("shop")?,
        pot: *c.holds.first().ok_or_else(odd)?,
        grain: if let Value::Amount(n) = get(&p.terms, "grain")? { n } else { return Err(odd()) },
        end_ms: if let Value::Time(n) = get(&p.terms, "end")? { n } else { return Err(odd()) },
        marks,
    })
}

/// The payer's own secrets for one contract. Written down before the
/// contract is made, and the amount before it is shown.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    key: Id,
    pub made_ms: u64,
    /// Fixed for ever by the first message: secrets of two amounts add up
    /// to more than either.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub grains: Option<u32>,
}
impl core::fmt::Debug for Own {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result { write!(f, "Own({}, {:?})", self.made_ms, self.grains) }
}
impl Own {
    pub(crate) fn new(key: [u8; 32], made_ms: u64) -> Self { Self { key: Id(key), made_ms, grains: None } }
    pub(crate) fn keys(&self, pot: u64, grain: u64) -> Result<ArmedKeys> {
        let mut k = ArmedKeys::new(&self.key.0, &[0; 16], pot, grain).map_err(|e| WalletError::NotAllowed(e.to_string()))?;
        k.restore(self.grains);
        Ok(k)
    }
}
/// A payment the shop has checked and not collected yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken { pub promise: String, #[serde(with = "crate::amount::micro")] pub worth: u64 }

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locks {
    /// Both sides', as last proven.
    #[serde(default)] pub open: BTreeMap<Id, Record>,
    /// By the first mark of the contract.
    #[serde(default)] pub own: BTreeMap<Id, Own>,
    #[serde(default)] pub taken: BTreeMap<Id, Taken>,
}
impl Locks {
    /// `newer`: the other copy has seen more of the chain. An amount that
    /// was shown stands, whatever this copy was about to show: the other one
    /// was saved first.
    pub(crate) fn merge(&mut self, other: Self, newer: bool) {
        for (i, o) in other.own {
            match self.own.get_mut(&i) { Some(m) => m.grains = o.grains.or(m.grains), None => { self.own.insert(i, o); } }
        }
        for (i, t) in other.taken { self.taken.insert(i, t); }
        if newer { self.open = other.open; }
    }
    /// The contract is no more: what belonged to it goes too.
    pub(crate) fn closed(&mut self, contract: &Id) {
        self.taken.remove(contract);
        if let Some(first) = self.open.remove(contract).and_then(|r| r.marks.first().copied()) { self.own.remove(&first); }
    }
    /// Secrets of plans nobody carried out.
    pub(crate) fn tidy(&mut self, now_ms: u64) {
        let used: Vec<Id> = self.open.values().filter_map(|r| r.marks.first().copied()).collect();
        self.own.retain(|i, o| used.contains(i) || o.made_ms.saturating_add(2 * MAX_LIFE_MS) > now_ms);
    }
    /// What `mine` has in the pots.
    pub(crate) fn locked(&self, mine: &[String]) -> u64 {
        self.open.values().filter(|r| mine.contains(&r.payer)).fold(0, |n, r| n.saturating_add(r.pot))
    }
}

/// The step for a pot: 0.01 BHRAM, or ten, a hundred ... times that.
pub fn grain_for(pot: u64) -> u64 {
    let mut g = GRAIN;
    while pot.checked_div(g).is_some_and(|n| n >= 1 << MAX_MARKS) { g = g.saturating_mul(10); }
    g
}

/// Something a person wants done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Publish the code. Once for the whole network.
    Rules {},
    Arm { shop: String, #[serde(with = "crate::amount::micro")] amount: u64, lasts_ms: u64 },
    /// The shop: all of it back to the customer.
    Release { contract: Id },
    /// After the end: all of it back to the payer.
    Back { contract: Id },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Not in a block yet. The shop cannot count on it.
    Arming,
    Ready,
    /// A price was shown or, at the shop, checked.
    Promised,
    Over,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Move { Pay, Show, Take, Release, Back }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArmedView {
    /// The contract; while arming, the payment that makes it.
    pub id: Id,
    /// This wallet is the shop.
    pub is_shop: bool,
    pub other: String,
    #[serde(with = "crate::amount::micro")] pub pot: u64,
    #[serde(with = "crate::amount::micro")] pub grain: u64,
    pub end_ms: u64,
    pub take_until_ms: u64,
    pub stage: Stage,
    #[serde(with = "crate::amount::micro_option")] pub price: Option<u64>,
    /// This copy of the wallet cannot know what was shown on it already.
    pub forgotten: bool,
    pub can: Vec<Move>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contract_is_the_one_of_bhram_slip_and_nobody_can_change_it() {
        let p = &code().unwrap().package;
        assert_eq!(p.create.params.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["payer", "shop", "grain", "marks", "end", "pot"]);
        assert_eq!(p.actions.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["collect", "release", "give_back"]);
        assert!(p.upgrade.is_none() && p.holds.len() == 1);
        assert_ne!(code().unwrap().id, crate::savings::code().unwrap().id);
    }
    #[test]
    fn every_pot_fits_into_24_secrets() {
        for pot in [GRAIN, 50_000_000, (1 << 24) * GRAIN - 1, (1 << 24) * GRAIN, crate::amount::CAP_MICRO] {
            let g = grain_for(pot);
            assert!(Own::new([1; 32], 0).keys(pot, g).unwrap().marks().len() <= MAX_MARKS, "{pot}");
        }
        assert_eq!((grain_for((1 << 24) * GRAIN - 1), grain_for((1 << 24) * GRAIN)), (GRAIN, 10 * GRAIN));
    }
    /// Two windows, two amounts: only the one saved first may be shown.
    #[test]
    fn the_amount_shown_first_stands() {
        let locks = |grains| Locks { own: BTreeMap::from([(Id([1; 32]), Own { grains, ..Own::new([2; 32], 5) })]), ..Locks::default() };
        for (here, there, want) in [(Some(3), Some(4), Some(4)), (Some(5), Some(4), Some(4)), (Some(3), None, Some(3)), (None, Some(4), Some(4))] {
            let mut l = locks(here);
            l.merge(locks(there), false);
            assert_eq!(l.own[&Id([1; 32])].grains, want);
        }
        assert!(!format!("{:?}", locks(None)).contains("0202"), "no secret in a log");
    }
}
