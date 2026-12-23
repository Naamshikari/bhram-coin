//! The balance swap, the contract `swap.bhs`, in words a screen can use.
//! Only with the feature `swap`, which is off: docs/SWAP.md, section 9.
//!
//! One side keeps a value in a currency, the other takes the swing. It is
//! no promise of price: below `safe_price` the steady side has the whole
//! pot and that is worth less than what it is owed. Every view carries
//! that number and what is left after deep falls.
use crate::error::{Result, WalletError};
use crate::model::Id;
use crate::programs::Code;
use bhram_core::{Address, OwnerCommit};
use bhram_programs::Contract;
use bhram_vm::{Field, Value};
use serde::{Deserialize, Serialize};

const HOUR_MS: u64 = 60 * 60_000;
/// As written in swap.bhs; a test compares them.
pub const NOTICE_MS: u64 = HOUR_MS;
pub const WINDOW_MS: u64 = 24 * HOUR_MS;
pub const PATIENCE_MS: u64 = 14 * 24 * HOUR_MS;
pub const LONGEST_MS: u64 = 30 * 24 * HOUR_MS;
pub const JOIN_WITHIN_MS: u64 = 24 * HOUR_MS;
const SCALE: u128 = 1_000_000;
/// Moves of the price that are always shown, in percent.
pub const MOVES: [i64; 5] = [-80, -50, -20, 50, 100];

pub fn code() -> Result<&'static Code> {
    static CODE: std::sync::OnceLock<Option<Code>> = std::sync::OnceLock::new();
    CODE.get_or_init(|| {
        let (_, source) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "swap")?;
        Code::read(bhram_lang::compile(source).ok()?.bytes).ok()
    }).as_ref().ok_or(WalletError::Internal("the rules of the swap"))
}

/// Millionths of BHRAM at a price, in millionths of the currency.
pub fn worth(coins: u64, price: u64) -> u64 {
    u64::try_from(u128::from(coins).saturating_mul(price.into()) / SCALE).unwrap_or(u64::MAX)
}
/// The contract's own sum: what the steady side gets of the pot.
pub fn claim(owed: u64, price: u64, pot: u64) -> u64 {
    let all = u128::from(owed).saturating_mul(SCALE);
    if all >= u128::from(price).saturating_mul(pot.into()) { return pot; }
    all.checked_div(price.into()).and_then(|n| u64::try_from(n).ok()).unwrap_or(pot)
}
/// The lowest price at which the steady side is whole, rounded up.
pub fn safe_price(owed: u64, pot: u64) -> u64 {
    if pot == 0 { return 0; }
    u64::try_from(u128::from(owed).saturating_mul(SCALE).div_ceil(pot.into())).unwrap_or(u64::MAX)
}
/// How far the price may fall from `price`, in hundredths of a percent,
/// rounded down.
pub fn safe_fall_bps(owed: u64, pot: u64, price: u64) -> u32 {
    let left = u128::from(safe_price(owed, pot)).saturating_mul(10_000).div_ceil(u128::from(price).max(1));
    u32::try_from(10_000u128.saturating_sub(left)).unwrap_or(0)
}

/// Both sides after a move of the price, before fees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// Percent from the start price.
    pub percent: i64,
    #[serde(with = "crate::amount::micro")] pub price: u64,
    #[serde(with = "crate::amount::micro")] pub steady: u64,
    #[serde(with = "crate::amount::micro")] pub steady_worth: u64,
    #[serde(with = "crate::amount::micro")] pub swing: u64,
    #[serde(with = "crate::amount::micro")] pub swing_worth: u64,
    /// The steady side has all it is owed.
    pub whole: bool,
}
pub fn outcomes(owed: u64, pot: u64, start_price: u64) -> Vec<Outcome> {
    MOVES.iter().map(|percent| {
        let part = u128::try_from(percent.saturating_add(100)).unwrap_or(0);
        let price = u64::try_from(u128::from(start_price).saturating_mul(part) / 100).unwrap_or(u64::MAX).max(1);
        let steady = claim(owed, price, pot);
        let swing = pot.saturating_sub(steady);
        Outcome { percent: *percent, price, steady, steady_worth: worth(steady, price), swing, swing_worth: worth(swing, price),
            whole: u128::from(owed).saturating_mul(SCALE) <= u128::from(price).saturating_mul(pot.into()) }
    }).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// One side has put its coins in; the other has not joined.
    Waiting,
    Running,
    /// Its time is over and the price is not settled yet.
    Ended,
    /// The price is settled; it can be paid out.
    Priced,
}

/// What a wallet can do with a swap now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Move { Join, Cancel, Add, Offer, Spend, Agree, LeaveEarly, Say, Fix, NoPrice, Finish }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Publish the rules. Once for the whole network.
    Rules {},
    Start(Start),
    Join { swap: Id },
    Cancel { swap: Id },
    /// More margin.
    Add { swap: Id, #[serde(with = "crate::amount::micro")] amount: u64 },
    /// `minutes` 0 takes the offer back.
    Offer { swap: Id, #[serde(with = "crate::amount::micro")] price: u64, minutes: u64 },
    /// `worth` in millionths of the currency. `to`: this wallet if not given.
    Spend { swap: Id, #[serde(with = "crate::amount::micro")] worth: u64, #[serde(default)] to: Option<String> },
    /// Both sign: this much to the steady side, all else to the other.
    Agree { swap: Id, #[serde(with = "crate::amount::micro")] to_steady: u64 },
    LeaveEarly { swap: Id },
    /// As a price source.
    Say { swap: Id, #[serde(with = "crate::amount::micro")] price: u64 },
    Fix { swap: Id },
    NoPrice { swap: Id },
    Finish { swap: Id },
}
/// The terms, written by one side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// This wallet is the steady side.
    pub steady: bool,
    pub other: String,
    /// Three capital letters.
    pub currency: String,
    /// Millionths of the currency for one BHRAM.
    #[serde(with = "crate::amount::micro")] pub price: u64,
    #[serde(with = "crate::amount::micro")] pub stake: u64,
    #[serde(with = "crate::amount::micro")] pub margin: u64,
    /// The fee between the two, and who gets it.
    #[serde(with = "crate::amount::micro")] pub charge: u64,
    pub charge_to_steady: bool,
    pub sources: Vec<String>,
    /// For each source that speaks; the swing side pays.
    #[serde(with = "crate::amount::micro")] pub tip: u64,
    pub days: u64,
    /// How long the offer to join stands.
    pub join_minutes: u64,
}
impl Start {
    /// What cannot work, before anything is asked of the network.
    pub fn check(&self) -> Result<()> {
        let no = |w: &str| Err(WalletError::NotAllowed(w.into()));
        if self.currency.len() != 3 || !self.currency.bytes().all(|b| b.is_ascii_uppercase()) { return no("write the currency as three capital letters, for example USD"); }
        if self.price == 0 || self.stake == 0 { return Err(WalletError::BadAmount("must be more than zero")); }
        if self.margin < self.stake { return no("the margin must be at least as large as the coins it covers"); }
        if !matches!(self.sources.len(), 3 | 5) { return no("choose 3 or 5 price sources"); }
        if self.sources.iter().enumerate().any(|(i, s)| self.sources.iter().take(i).any(|t| t == s)) { return no("a price source is listed twice"); }
        if self.sources.contains(&self.other) { return no("a side cannot be a price source"); }
        if self.days == 0 || self.days > LONGEST_MS / WINDOW_MS { return no("a swap lasts from 1 to 30 days"); }
        if self.join_minutes == 0 || self.join_minutes > JOIN_WITHIN_MS / 60_000 { return no("the offer can stand for a day at most"); }
        if self.owed() == 0 { return Err(WalletError::BadAmount("too small to have a value")); }
        if self.stake.checked_add(self.margin).and_then(|s| s.checked_add(self.charge)).is_none_or(|s| s > crate::amount::CAP_MICRO) { return Err(WalletError::BadAmount("more than can ever exist")); }
        Ok(())
    }
    pub fn owed(&self) -> u64 { worth(self.stake, self.price) }
    pub fn pot(&self) -> u64 { self.stake.saturating_add(self.margin) }
    pub fn tips(&self) -> u64 { self.tip.saturating_mul(u64::try_from(self.sources.len()).unwrap_or(u64::MAX)) }
    /// What a side brings.
    pub fn due(&self, steady: bool) -> u64 { due(steady, self.stake, self.margin, self.charge, self.charge_to_steady, self.tips()) }
}
fn due(steady: bool, stake: u64, margin: u64, charge: u64, charge_to_steady: bool, tips: u64) -> u64 {
    let base = if steady { stake } else { margin.saturating_add(tips) };
    if charge_to_steady == steady { base } else { base.saturating_add(charge) }
}

impl Act {
    pub fn swap(&self) -> Option<Id> {
        match self {
            Self::Rules {} | Self::Start(_) => None,
            Self::Join { swap } | Self::Cancel { swap } | Self::Add { swap, .. } | Self::Offer { swap, .. } | Self::Spend { swap, .. } | Self::Agree { swap, .. }
            | Self::LeaveEarly { swap } | Self::Say { swap, .. } | Self::Fix { swap } | Self::NoPrice { swap } | Self::Finish { swap } => Some(*swap),
        }
    }
}

/// A swap as last proven against a certified block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub steady: String,
    pub swing: String,
    pub by_steady: bool,
    pub charge_to_steady: bool,
    pub currency: String,
    /// Each with its word, 0 while it is silent.
    pub sources: Vec<(String, u64)>,
    pub stake: u64,
    pub margin: u64,
    pub charge: u64,
    pub tip: u64,
    pub join_by_ms: u64,
    phase: u8,
    pub owed: u64,
    pub price: u64,
    pub start_ms: u64,
    pub end_ms: u64,
    pub bid: u64,
    pub bid_until_ms: u64,
    pot: u64,
}

pub fn read(c: &Contract) -> Result<Record> {
    let p = &code()?.package;
    let odd = || WalletError::BadNode("a swap that does not fit its code".into());
    let terms = p.decode_values(&p.terms, &c.terms).map_err(|_| odd())?;
    let state = p.decode_values(&p.state, &c.state).map_err(|_| odd())?;
    let find = |f: &[Field], v: &[Value], n: &str| f.iter().zip(v).find(|(f, _)| f.name == n).map(|(_, v)| v.clone()).ok_or_else(odd);
    let term = |n: &str| find(&p.terms, &terms, n);
    let now = |n: &str| find(&p.state, &state, n);
    let key = |v: Value| if let Value::Key(k) = v { Ok(Address(OwnerCommit(k)).to_string()) } else { Err(odd()) };
    let num = |v: Value| if let Value::Int(n) | Value::Amount(n) | Value::Time(n) = v { Ok(n) } else { Err(odd()) };
    let list = |v: Value| if let Value::List(l) = v { Ok(l) } else { Err(odd()) };
    let steady = key(term("steady")?)?;
    let (names, words) = (list(term("sources")?)?, list(now("said")?)?);
    if names.len() != words.len() { return Err(odd()); }
    let currency = match term("currency")? { Value::Bytes(b) => String::from_utf8(b).ok().filter(|t| t.bytes().all(|b| b.is_ascii_graphic())).unwrap_or_else(|| "???".into()), _ => return Err(odd()) };
    Ok(Record {
        by_steady: matches!(term("by_steady")?, Value::Bool(true)),
        charge_to_steady: key(term("fee_to")?)? == steady,
        steady, swing: key(term("swing")?)?, currency,
        sources: names.into_iter().zip(words).map(|(k, w)| Ok((key(k)?, num(w)?))).collect::<Result<_>>()?,
        stake: num(term("stake")?)?, margin: num(term("margin")?)?, charge: num(term("charge")?)?, tip: num(term("tip")?)?,
        join_by_ms: num(term("join_by")?)?,
        phase: if let Value::Enum(n) = now("phase")? { n } else { return Err(odd()) },
        owed: num(now("owed")?)?, price: num(now("price")?)?, start_ms: num(now("start")?)?, end_ms: num(now("end")?)?,
        bid: num(now("bid")?)?, bid_until_ms: num(now("bid_until")?)?,
        pot: *c.holds.first().ok_or_else(odd)?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Source { pub address: String, #[serde(with = "crate::amount::micro")] pub said: u64, pub mine: bool }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SwapView {
    pub swap: Id,
    pub stage: Stage,
    pub steady: String,
    pub swing: String,
    pub is_steady: bool,
    pub is_swing: bool,
    /// This wallet wrote the terms.
    pub wrote: bool,
    pub currency: String,
    /// The start price; the settled one in the stage `Priced`.
    #[serde(with = "crate::amount::micro")] pub price: u64,
    /// In millionths of the currency.
    #[serde(with = "crate::amount::micro")] pub owed: u64,
    /// While waiting: what it will be once both are in.
    #[serde(with = "crate::amount::micro")] pub pot: u64,
    #[serde(with = "crate::amount::micro")] pub stake: u64,
    #[serde(with = "crate::amount::micro")] pub margin: u64,
    #[serde(with = "crate::amount::micro")] pub safe_price: u64,
    pub safe_fall_bps: u32,
    /// From the start price. Empty once the price is settled.
    pub outcomes: Vec<Outcome>,
    #[serde(with = "crate::amount::micro")] pub charge: u64,
    pub charge_to_steady: bool,
    #[serde(with = "crate::amount::micro")] pub tip: u64,
    pub sources: Vec<Source>,
    pub start_ms: u64,
    pub end_ms: u64,
    pub join_by_ms: u64,
    /// What this wallet brings if it joins.
    #[serde(with = "crate::amount::micro")] pub due: u64,
    /// The swing side's price for paying out of the swap, while it stands.
    #[serde(with = "crate::amount::micro")] pub bid: u64,
    pub bid_until_ms: u64,
    pub can: Vec<Move>,
}

impl Record {
    pub fn stage(&self, now_ms: u64) -> Stage {
        match self.phase { 0 => Stage::Waiting, 1 if now_ms < self.end_ms => Stage::Running, 1 => Stage::Ended, _ => Stage::Priced }
    }
    fn can(&self, mine: &[String], now: u64) -> Vec<Move> {
        use Move::*;
        let has = |a: &String| mine.contains(a);
        let (steady, swing) = (has(&self.steady), has(&self.swing));
        let (first, second) = if self.by_steady { (steady, swing) } else { (swing, steady) };
        let stage = self.stage(now);
        let spoke = self.sources.iter().filter(|s| s.1 > 0).count();
        let most = spoke.saturating_mul(2) > self.sources.len();
        let after = |ms: u64| now >= self.end_ms.saturating_add(ms);
        let mut out = Vec::new();
        let mut add = |yes: bool, m: Move| if yes { out.push(m); };
        add(stage == Stage::Waiting && second && now < self.join_by_ms, Join);
        add(stage == Stage::Waiting && (first || now >= self.join_by_ms), Cancel);
        add(stage == Stage::Running && swing, Add);
        add(stage == Stage::Running && swing, Offer);
        add(stage == Stage::Running && steady && self.owed > 0 && now < self.bid_until_ms, Spend);
        add(stage != Stage::Waiting && (steady || swing), Agree);
        add(stage == Stage::Running && steady && self.end_ms > now.saturating_add(NOTICE_MS), LeaveEarly);
        add(stage == Stage::Ended && self.sources.iter().any(|(a, w)| *w == 0 && has(a)), Say);
        add(stage == Stage::Ended && most && (spoke == self.sources.len() || after(WINDOW_MS)), Fix);
        add(stage == Stage::Ended && !most && after(PATIENCE_MS), NoPrice);
        add(stage == Stage::Priced || (stage != Stage::Waiting && self.owed == 0), Finish);
        out
    }
    /// `mine`: addresses this wallet signs for. `now_ms`: the chain's time.
    pub fn view(&self, swap: Id, mine: &[String], now_ms: u64) -> Option<SwapView> {
        let has = |a: &String| mine.contains(a);
        let (is_steady, is_swing) = (has(&self.steady), has(&self.swing));
        if !is_steady && !is_swing && !self.sources.iter().any(|s| has(&s.0)) { return None; }
        let stage = self.stage(now_ms);
        let pot = if stage == Stage::Waiting { self.stake.saturating_add(self.margin) } else { self.pot };
        let tips = self.tip.saturating_mul(u64::try_from(self.sources.len()).unwrap_or(u64::MAX));
        Some(SwapView { swap, stage, steady: self.steady.clone(), swing: self.swing.clone(), is_steady, is_swing,
            wrote: if self.by_steady { is_steady } else { is_swing }, currency: self.currency.clone(), price: self.price, owed: self.owed, pot,
            stake: self.stake, margin: self.margin, safe_price: safe_price(self.owed, pot), safe_fall_bps: safe_fall_bps(self.owed, pot, self.price),
            outcomes: if stage == Stage::Priced { Vec::new() } else { outcomes(self.owed, pot, self.price) },
            charge: self.charge, charge_to_steady: self.charge_to_steady, tip: self.tip,
            sources: self.sources.iter().map(|(a, w)| Source { address: a.clone(), said: *w, mine: has(a) }).collect(),
            start_ms: self.start_ms, end_ms: self.end_ms, join_by_ms: self.join_by_ms,
            due: due(!self.by_steady, self.stake, self.margin, self.charge, self.charge_to_steady, tips),
            bid: if now_ms < self.bid_until_ms { self.bid } else { 0 }, bid_until_ms: self.bid_until_ms, can: self.can(mine, now_ms) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_waits_and_stages_are_those_of_the_source() {
        let source = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "swap").unwrap().1;
        for (name, text, ms) in [("NOTICE", "1 hours", NOTICE_MS), ("WINDOW", "1 days", WINDOW_MS), ("PATIENCE", "14 days", PATIENCE_MS),
            ("LONGEST", "30 days", LONGEST_MS), ("JOIN_WITHIN", "1 days", JOIN_WITHIN_MS)] {
            assert!(source.contains(&format!("const {name}: Int = {text};")), "{name}");
            let (n, unit) = text.split_once(' ').unwrap();
            assert_eq!(n.parse::<u64>().unwrap() * if unit == "days" { 24 } else { 1 } * HOUR_MS, ms);
        }
        let p = &code().unwrap().package;
        assert_eq!(p.enums[0].variants, ["Waiting", "Open", "Fixed"]);
        assert_eq!(p.holds.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["pot", "fee", "tips"]);
        assert!(p.upgrade.is_none(), "nobody can change the code");
    }

    /// The table of docs/SWAP.md, section 2: 100 at 2.00.
    #[test]
    fn the_warnings_have_the_right_numbers() {
        let m = 1_000_000;
        assert_eq!((safe_price(200 * m, 200 * m), safe_fall_bps(200 * m, 200 * m, 2 * m)), (m, 5_000));
        assert_eq!((safe_price(200 * m, 400 * m), safe_fall_bps(200 * m, 400 * m, 2 * m)), (m / 2, 7_500));
        assert_eq!((safe_price(200 * m, 150 * m), safe_fall_bps(200 * m, 150 * m, 2 * m)), (1_333_334, 3_333));
        let o = outcomes(200 * m, 200 * m, 2 * m);
        let short: Vec<_> = o.iter().map(|o| (o.percent, o.steady / m, o.steady_worth / m, o.swing_worth / m, o.whole)).collect();
        assert_eq!(short, [(-80, 200, 80, 0, false), (-50, 200, 200, 0, true), (-20, 125, 200, 120, true), (50, 66, 199, 400, true), (100, 50, 200, 600, true)]);
    }

    #[test]
    fn terms_that_cannot_work_are_refused_with_words() {
        let good = Start { steady: true, other: "o".into(), currency: "USD".into(), price: 2_000_000, stake: 5, margin: 5, charge: 1, charge_to_steady: false,
            sources: vec!["a".into(), "b".into(), "c".into()], tip: 1, days: 7, join_minutes: 60 };
        good.check().unwrap();
        assert_eq!((good.due(true), good.due(false)), (6, 8));
        let no = |f: &dyn Fn(&mut Start)| { let mut s = good.clone(); f(&mut s); assert!(s.check().is_err(), "{s:?}"); };
        no(&|s| s.currency = "usd".into());
        no(&|s| s.margin = 4);
        no(&|s| { s.sources.pop(); });
        no(&|s| s.sources[1] = "a".into());
        no(&|s| s.sources[1] = "o".into());
        no(&|s| s.days = 31);
        no(&|s| s.join_minutes = 1441);
        no(&|s| s.price = 0);
        no(&|s| { s.stake = u64::MAX / 2; s.margin = u64::MAX; });
    }

    proptest! {
        /// Above the safe price whole, below it everything; never a panic.
        #[test]
        fn the_safe_price_is_where_it_says(owed in 1u64..1 << 50, pot in 1u64..1 << 50, off in 0u64..1 << 40) {
            let safe = safe_price(owed, pot);
            let c = claim(owed, safe.saturating_add(off), pot);
            prop_assert!((u128::from(c) + 1) * u128::from(safe.saturating_add(off)) > u128::from(owed) * SCALE);
            if safe > 1 { prop_assert_eq!(claim(owed, safe - 1, pot), pot); }
        }
        #[test]
        fn any_number_can_be_shown(owed: u64, pot: u64, price: u64) {
            for o in outcomes(owed, pot, price) { prop_assert_eq!(u128::from(o.steady) + u128::from(o.swing), u128::from(pot)); }
            prop_assert!(safe_fall_bps(owed, pot, price) <= 10_000);
        }
    }
}
