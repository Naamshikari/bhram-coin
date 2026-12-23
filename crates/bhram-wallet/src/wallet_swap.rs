//! Swaps this wallet has a part in, and what to do about each. Only with
//! the feature `swap`.
use super::*;
use crate::programs;
use crate::swap::{self, Act, Move, Stage, SwapView, WINDOW_MS};

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// Whether the rules are published on this network.
    pub async fn swap_rules(&self) -> Result<bool> {
        let mut trust = self.open_session()?.state.trust.clone();
        Ok(self.chain.program_record(&mut trust, programs::package_key(swap::code()?.id)).await?.is_some())
    }

    /// Read every one again, proven. The contracts are those of the last
    /// refresh. Offers to join come first: anybody can name anybody in one,
    /// so an offer is only an offer. One that has paid out is gone.
    pub async fn swaps(&self) -> Result<Vec<SwapView>> {
        let mut trust = self.open_session()?.state.trust.clone();
        if self.open_session()?.state.is_taken() { return Ok(Vec::new()); }
        let (mine, now, rules) = (self.signs_for()?, self.chain_now()?, swap::code()?.id);
        let mut out = Vec::new();
        for i in self.contracts()? {
            let Some(r) = self.chain.program_record(&mut trust, i).await? else { continue };
            let c = programs::contract(&r)?;
            if c.package.0 == rules.0 { out.extend(swap::read(&c)?.view(i, &mine, now)); }
        }
        out.sort_by_key(|v| (!v.can.contains(&Move::Join), v.end_ms, v.swap));
        Ok(out)
    }

    pub async fn swap_action(&self, act: &Act) -> Result<Action> {
        let no = |w: &str| Err(WalletError::NotAllowed(w.into()));
        let code = swap::code()?;
        let coins = |n: u64| if n > amount::CAP_MICRO { Err(WalletError::BadAmount("more than can ever exist")) } else { Ok(format!("{} BHRAM", programs::format_units(n, 6))) };
        let some = |n: u64| if n == 0 { Err(WalletError::BadAmount("must be more than zero")) } else { Ok(n) };
        let who = |a: &str| if self.protocol.valid_address(a) { Ok(format!("@{a}")) }
            else { Err(WalletError::BadAddress("check it for a missing or wrong letter".into())) };
        let me = self.open_session()?.vault.address().to_string();
        let (mine, now) = (self.signs_for()?, self.chain_now()?);
        let Some(id) = act.swap() else {
            let Act::Start(s) = act else { return Ok(Action::ProgramPublish { package: hex::encode(&code.bytes) }) };
            s.check()?;
            if mine.contains(&s.other) { return no("the other side has to be another person's wallet"); }
            if s.sources.iter().any(|x| mine.contains(x)) { return no("a side cannot be a price source"); }
            let (steady, swing) = if s.steady { (&me, &s.other) } else { (&s.other, &me) };
            let sources = s.sources.iter().map(|x| who(x)).collect::<Result<Vec<_>>>()?.join(", ");
            let end = now.saturating_add(s.days.saturating_mul(WINDOW_MS));
            let join = now.saturating_add(s.join_minutes.saturating_mul(60_000)).min(end.saturating_sub(swap::NOTICE_MS).saturating_sub(1));
            return Ok(Action::ProgramStart { package: code.id, assets: Vec::new(), budget: None, with: Vec::new(), values: vec![
                who(steady)?, who(swing)?, s.steady.to_string(), who(if s.charge_to_steady { steady } else { swing })?,
                format!("x\"{}\"", hex::encode(&s.currency)), format!("[{sources}]"), s.price.to_string(), coins(s.stake)?, coins(s.margin)?,
                coins(s.charge)?, coins(s.tip)?, format!("{end} ms"), format!("{join} ms"), coins(s.due(s.steady))?] });
        };
        let v = self.swaps().await?.into_iter().find(|v| v.swap == id)
            .ok_or(WalletError::NotAllowed("this wallet has no part in that swap, or it has paid out; refresh first".into()))?;
        let mut with = Vec::new();
        let (needs, call, values) = match act {
            Act::Join { .. } => (Move::Join, "join", vec![coins(v.due)?]),
            Act::Cancel { .. } => (Move::Cancel, "cancel", vec![]),
            Act::Add { amount, .. } => (Move::Add, "add", vec![coins(some(*amount)?)?]),
            Act::Offer { price, minutes, .. } => {
                if *minutes > WINDOW_MS / 60_000 { return no("an offer can stand for a day at most"); }
                (Move::Offer, "offer", vec![some(*price)?.to_string(), format!("{} ms", now.saturating_add(minutes.saturating_mul(60_000)))])
            }
            Act::Spend { worth, to, .. } => {
                if some(*worth)? > v.owed { return no("the swap does not keep that much for you"); }
                // Exactly at the offer that was shown: another one in between
                // makes the network refuse it.
                let least = u64::try_from(u128::from(*worth).saturating_mul(1_000_000).checked_div(v.bid.into()).unwrap_or(0)).unwrap_or(u64::MAX);
                if v.bid > 0 && least > v.pot { return no("the swap holds less than that at this price"); }
                (Move::Spend, "spend", vec![worth.to_string(), coins(least.min(amount::CAP_MICRO))?, who(to.as_deref().unwrap_or(&me))?])
            }
            Act::Agree { to_steady, .. } => {
                with.extend([&v.steady, &v.swing].into_iter().filter(|a| !mine.contains(a)).cloned());
                (Move::Agree, "agree", vec![coins(*to_steady)?])
            }
            Act::LeaveEarly { .. } => (Move::LeaveEarly, "leave_early", vec![]),
            Act::Say { price, .. } => {
                let at = v.sources.iter().position(|s| s.mine && s.said == 0).unwrap_or(0);
                (Move::Say, "say", vec![at.to_string(), some(*price)?.to_string()])
            }
            Act::Fix { .. } => (Move::Fix, "fix", vec![]),
            Act::NoPrice { .. } => (Move::NoPrice, "no_price", vec![]),
            _ => (Move::Finish, "finish", vec![]),
        };
        if !v.can.contains(&needs) {
            return no(match (needs, v.stage) {
                (Move::Join, _) => "this offer has lapsed or is not for this wallet",
                (Move::Spend, Stage::Running) if v.is_steady => "the other side offers no price at the moment",
                (Move::Fix, Stage::Ended) => "the price sources still have time to speak",
                (Move::Finish, _) => "the price is not settled yet",
                _ => "this wallet cannot do that with the swap now",
            });
        }
        Ok(Action::ProgramCall { contract: id, call: call.into(), values, budget: None, slip_bps: 0, with })
    }
    /// The same, worked out like any other payment. Then `confirm`.
    pub async fn prepare_swap(&mut self, act: &Act) -> Result<Preview> { let a = self.swap_action(act).await?; self.prepare(a).await }
}
