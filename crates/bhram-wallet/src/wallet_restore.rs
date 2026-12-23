//! What a wallet restored from its words does not know, and why it waits.
//!
//! The lost device may have signed a payment that is in no block yet. The
//! words say nothing about it, so the same debt could be paid a second time
//! with other notes. The network lets nothing signed live longer than
//! `MAX_TX_LIFE_MS` of block time. Once a final block is later than that after the
//! restore, every such payment is either in the history or impossible.
//! Until then this wallet gives nothing to others. It still does what
//! cannot pay twice: vaults, recoveries, moving its own money.
//!
//! The same wait covers what several wallets sign: a call of a contract
//! ends after a day too, and a payment out of a shared note spends that one
//! note, which nobody can spend twice.
use super::*;

use bhram_core::params::MAX_TX_LIFE_MS;

/// Kept from the restore on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Restored {
    /// Time of the newest block at the first refresh; 0 before it.
    pub at_ms: u64,
    /// Block time until which a forgotten payment can still happen.
    pub until_ms: u64,
    /// A refresh of everything went past that time.
    pub over: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreWait {
    /// None: only the first refresh can tell.
    pub until_ms: Option<u64>,
    pub left_ms: Option<u64>,
    /// For the screen.
    pub why: String,
}

/// A payment of the same amount that was made before the restore.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PaidBefore {
    pub id: Id,
    pub time_ms: u64,
    /// A private one: nobody can tell any more whom it paid.
    pub private: bool,
}

fn left(ms: u64) -> String {
    let minutes = ms.div_ceil(60_000).max(1);
    let (h, m) = (minutes.div_euclid(60), minutes.rem_euclid(60));
    let some = |n: u64, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    match (h, m) { (0, m) => some(m, "minute"), (h, 0) => some(h, "hour"), (h, m) => format!("{} and {}", some(h, "hour"), some(m, "minute")) }
}

impl State {
    /// Would `a` give something to others that a forgotten payment may have
    /// given already? What may be done twice without harm is not in here.
    fn could_pay_twice(&self, a: &Action, me: &str) -> bool {
        match a {
            Action::Send { to, .. } | Action::AssetSend { to, .. } => to != me,
            Action::Release { how: Unlock::Draw { .. }, to, .. } => to.as_ref().is_some_and(|t| t != me),
            Action::LockUp { .. } | Action::PrivateSend { .. } | Action::PrivateOut { .. } | Action::PrivateCombine {} | Action::ProgramStart { .. } | Action::SafeToSafe { .. }
            // (The pool itself moves no private money before the wait is over.)
            // What pays without internet has to be made first.
            | Action::OfflineMake { .. } | Action::IslandLock { .. } => true,
            // A vault takes one request at a time, and saying no to a thief
            // must never wait. Coins put into somebody else's are a payment.
            // Locked money goes to that shop or home, and a price is signed
            // elsewhere, with a rule of its own.
            Action::ProgramCall { contract, .. } if self.is_lock(contract) => false,
            Action::ProgramCall { contract, call, .. } => self.vaults.get(contract)
                .is_none_or(|v| call == "spend" || call == "deposit" && !self.signs_for(me).contains(&v.owner)),
            _ => false,
        }
    }
    /// Payments that may be the one the person is about to make again.
    pub(super) fn paid_before(&self, a: &Action) -> Vec<PaidBefore> {
        let (Some(r), Action::Send { amount, .. } | Action::PrivateSend { amount, .. } | Action::PrivateOut { amount, .. }) = (&self.restored, a)
            else { return Vec::new() };
        let to = if let Action::Send { to, .. } = a { Some(to) } else { None };
        let gone = |t: &TxFact| t.sent.saturating_sub(t.received).saturating_sub(t.fee);
        let private = |t: &TxFact| bhram_private::FEE_STEPS.iter().any(|f| amount.checked_add(*f) == Some(t.private_sent.saturating_sub(t.private_received)));
        let mut out: Vec<PaidBefore> = self.history.iter().filter(|t| gone(t) == *amount && to.is_none_or(|to| t.with.contains(to)))
            .map(|t| (t, false)).chain(self.pool.history.iter().filter(|t| private(t)).map(|t| (t, true)))
            .filter(|(t, _)| t.time_ms <= r.until_ms && !self.payments.iter().any(|p| p.id == t.id))
            .map(|(t, private)| PaidBefore { id: t.id, time_ms: t.time_ms, private }).collect();
        out.sort_by_key(|p| core::cmp::Reverse(p.time_ms));
        out
    }
    /// A refresh starts and has seen the newest block.
    pub(super) fn restore_begins(&mut self) {
        let chain_ms = self.chain_ms;
        if let Some(r) = self.restored.as_mut().filter(|r| r.until_ms == 0) {
            r.at_ms = chain_ms;
            r.until_ms = chain_ms.saturating_add(MAX_TX_LIFE_MS);
        }
    }
    /// A refresh of everything, private money too, is complete.
    pub(super) fn restore_ends(&mut self) {
        let chain_ms = self.chain_ms;
        if let Some(r) = &mut self.restored { r.over |= r.until_ms > 0 && chain_ms > r.until_ms; }
    }
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// Set while this wallet waits after a restore. Show it with `why`.
    pub fn restore_wait(&self) -> Result<Option<RestoreWait>> {
        let Some(r) = self.open_session()?.state.restored.filter(|r| !r.over) else { return Ok(None) };
        let known = r.until_ms > 0;
        let left_ms = r.until_ms.saturating_sub(self.chain_now()?);
        let when = if !known { "a day after the first refresh".to_string() } else if left_ms == 0 { "after the next complete refresh".into() }
            else { format!("in {}", left(left_ms)) };
        Ok(Some(RestoreWait { until_ms: known.then_some(r.until_ms), left_ms: known.then_some(left_ms),
            why: format!("This wallet came back from its words or a backup. The old device may have sent a payment that is not through yet, \
                and paying again now could pay it twice. You can pay others {when}. Receiving, moving your own ordinary money, and vaults work now.") }))
    }
    pub(super) fn after_restore(&self, a: &Action) -> Result<()> {
        let s = self.open_session()?;
        if !s.state.could_pay_twice(a, s.vault.address()) { return Ok(()); }
        match self.restore_wait()? { Some(w) => Err(WalletError::RestoredWait(w.why)), None => Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_in_words() {
        for (ms, t) in [(0, "1 minute"), (60_001, "2 minutes"), (3_600_000, "1 hour"), (3_660_000, "1 hour and 1 minute"), (MAX_TX_LIFE_MS - 60_000, "23 hours and 59 minutes")] {
            assert_eq!(left(ms), t);
        }
    }
    #[test]
    fn only_what_could_pay_twice_waits() {
        let st = State { vaults: BTreeMap::from([(Id([1; 32]), crate::savings::Record { owner: "me".into(), recovery: "r".into(), amount: 1,
            stage: crate::savings::Stage::Owner, sum: 1, target: "t".into(), ready_ms: 1, pocket: None })]), ..State::default() };
        let call = |n: u8| Action::ProgramCall { contract: Id([n; 32]), call: "refuse".into(), values: vec![], budget: None, slip_bps: 0, with: vec![] };
        let send = |to: &str| Action::Send { to: to.into(), amount: 1, note: None };
        let out = |to: Option<&str>| Action::PrivateOut { amount: 1, to: to.map(Into::into) };
        for a in [send("shop"), call(2), out(Some("shop")), out(None), Action::OfflineMake { amount: 1 }] { assert!(st.could_pay_twice(&a, "me"), "{a:?}"); }
        let mut other = st.clone();
        if let Some(v) = other.vaults.get_mut(&Id([1; 32])) { (v.owner, v.recovery) = ("someone".into(), "me".into()); }
        let put = Action::ProgramCall { contract: Id([1; 32]), call: "deposit".into(), values: vec![], budget: None, slip_bps: 0, with: vec![] };
        assert!(other.could_pay_twice(&put, "me") && !st.could_pay_twice(&put, "me") && !other.could_pay_twice(&call(1), "me"));
        for a in [send("me"), call(1), Action::Combine {}, Action::CancelRecovery {}, Action::PrivateIn { amount: 1 }] {
            assert!(!st.could_pay_twice(&a, "me"), "{a:?}");
        }
    }
}
