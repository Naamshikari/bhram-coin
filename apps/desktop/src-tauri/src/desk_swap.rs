//! The balance swap for the window. Only with the feature `swap`; see
//! docs/SWAP.md, section 9. The sums are the wallet's; this words them.
use super::*;
use bhram_wallet::swap::{self, Move, Stage};

/// The terms as typed.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SwapTerms {
    pub steady: bool,
    pub other: String,
    pub currency: String,
    pub price: String,
    pub stake: String,
    pub margin: String,
    /// Empty: none.
    pub charge: String,
    pub charge_to_steady: bool,
    /// Addresses with spaces or lines between them.
    pub sources: String,
    pub tip: String,
    pub days: u64,
    pub join_minutes: u64,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum SwapAct {
    Rules,
    Start { terms: SwapTerms },
    Join { swap: String },
    Cancel { swap: String },
    Add { swap: String, amount: String },
    Offer { swap: String, price: String, minutes: u64 },
    Spend { swap: String, worth: String, to: String },
    Agree { swap: String, steady: String },
    Leave { swap: String },
    Say { swap: String, price: String },
    Fix { swap: String },
    NoPrice { swap: String },
    Finish { swap: String },
}

fn outcomes(all: Vec<swap::Outcome>) -> Vec<SwapOutcome> {
    all.into_iter().map(|o| SwapOutcome {
        percent: o.percent,
        price: Micro(o.price),
        steady: Micro(o.steady),
        steady_worth: Micro(o.steady_worth),
        swing: Micro(o.swing),
        swing_worth: Micro(o.swing_worth),
        whole: o.whole,
    }).collect()
}
fn view(v: swap::SwapView) -> SwapView {
    SwapView {
        id: v.swap.to_string(),
        stage: match v.stage {
            Stage::Waiting => SwapStage::Waiting,
            Stage::Running => SwapStage::Running,
            Stage::Ended => SwapStage::Ended,
            Stage::Priced => SwapStage::Priced,
        },
        steady: v.steady,
        swing: v.swing,
        is_steady: v.is_steady,
        is_swing: v.is_swing,
        wrote: v.wrote,
        currency: v.currency,
        price: Micro(v.price),
        owed: Micro(v.owed),
        pot: Micro(v.pot),
        stake: Micro(v.stake),
        margin: Micro(v.margin),
        safe_price: Micro(v.safe_price),
        safe_fall_bps: v.safe_fall_bps,
        outcomes: outcomes(v.outcomes),
        charge: Micro(v.charge),
        charge_to_steady: v.charge_to_steady,
        tip: Micro(v.tip),
        sources: v.sources.into_iter().map(|s| SwapSource { address: s.address, said: Micro(s.said), mine: s.mine }).collect(),
        start_ms: v.start_ms,
        end_ms: v.end_ms,
        join_by_ms: v.join_by_ms,
        due: Micro(v.due),
        bid: Micro(v.bid),
        bid_until_ms: v.bid_until_ms,
        can: v.can.into_iter().map(|m| match m {
            Move::Join => SwapMove::Join,
            Move::Cancel => SwapMove::Cancel,
            Move::Add => SwapMove::Add,
            Move::Offer => SwapMove::Offer,
            Move::Spend => SwapMove::Spend,
            Move::Agree => SwapMove::Agree,
            Move::LeaveEarly => SwapMove::Leave,
            Move::Say => SwapMove::Say,
            Move::Fix => SwapMove::Fix,
            Move::NoPrice => SwapMove::NoPrice,
            Move::Finish => SwapMove::Finish,
        }).collect(),
    }
}

impl<C: Chain> Desk<C> {
    pub fn swap_list(&self) -> Answer<SwapBook> {
        Ok(SwapBook {
            rules: block_on(self.wallet.swap_rules()).map_err(say)?,
            swaps: block_on(self.wallet.swaps()).map_err(say)?.into_iter().map(view).collect(),
        })
    }
    fn swap_terms(&self, t: &SwapTerms) -> Answer<swap::Start> {
        let money = |text: &str| if matches!(text.trim(), "" | "0") { Ok(0) } else { Self::money(text) };
        let s = swap::Start {
            steady: t.steady,
            other: self.recipient(&t.other)?.address,
            currency: t.currency.trim().to_uppercase(),
            price: Self::money(&t.price)?,
            stake: Self::money(&t.stake)?,
            margin: Self::money(&t.margin)?,
            charge: money(&t.charge)?,
            charge_to_steady: t.charge_to_steady,
            sources: t.sources.split_whitespace().map(|a| Ok(self.recipient(a)?.address)).collect::<Answer<_>>()?,
            tip: money(&t.tip)?,
            days: t.days,
            join_minutes: t.join_minutes,
        };
        s.check().map_err(say)?;
        Ok(s)
    }
    pub fn swap_plan(&self, t: &SwapTerms) -> Answer<SwapPlan> {
        let s = self.swap_terms(t)?;
        let (owed, pot) = (s.owed(), s.pot());
        Ok(SwapPlan {
            currency: s.currency.clone(),
            owed: Micro(owed),
            pot: Micro(pot),
            due: Micro(s.due(s.steady)),
            other_due: Micro(s.due(!s.steady)),
            safe_price: Micro(swap::safe_price(owed, pot)),
            safe_fall_bps: swap::safe_fall_bps(owed, pot, s.price),
            outcomes: outcomes(swap::outcomes(owed, pot, s.price)),
        })
    }
    pub(super) fn swap_action(&self, act: &SwapAct) -> Answer<Action> {
        let act = match act {
            SwapAct::Rules => swap::Act::Rules {},
            SwapAct::Start { terms } => swap::Act::Start(self.swap_terms(terms)?),
            SwapAct::Join { swap } => swap::Act::Join { swap: id(swap)? },
            SwapAct::Cancel { swap } => swap::Act::Cancel { swap: id(swap)? },
            SwapAct::Add { swap, amount } => swap::Act::Add { swap: id(swap)?, amount: Self::money(amount)? },
            SwapAct::Offer { swap, price, minutes } => swap::Act::Offer { swap: id(swap)?, price: Self::money(price)?, minutes: *minutes },
            SwapAct::Spend { swap, worth, to } => {
                let to = if to.trim().is_empty() { None } else { Some(self.recipient(to)?.address) };
                swap::Act::Spend { swap: id(swap)?, worth: Self::money(worth)?, to }
            }
            SwapAct::Agree { swap, steady } => {
                let to_steady = if steady.trim() == "0" { 0 } else { Self::money(steady)? };
                swap::Act::Agree { swap: id(swap)?, to_steady }
            }
            SwapAct::Leave { swap } => swap::Act::LeaveEarly { swap: id(swap)? },
            SwapAct::Say { swap, price } => swap::Act::Say { swap: id(swap)?, price: Self::money(price)? },
            SwapAct::Fix { swap } => swap::Act::Fix { swap: id(swap)? },
            SwapAct::NoPrice { swap } => swap::Act::NoPrice { swap: id(swap)? },
            SwapAct::Finish { swap } => swap::Act::Finish { swap: id(swap)? },
        };
        block_on(self.wallet.swap_action(&act)).map_err(say)
    }
}
