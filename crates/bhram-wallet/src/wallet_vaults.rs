//! Vaults of this wallet, as owner or as recovery wallet: finding them,
//! what is going on in each, and what to do about it.
use super::*;
use crate::programs;
use crate::savings::{self, Act, Move, Record, Stage, VaultView, DISPUTE_WAIT_MS, OWNER_WAIT_MS, RECOVERY_WAIT_MS};

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// Read every vault again. The node says where to look, a certified
    /// state says what is there. A node that hides a vault this wallet has
    /// never seen cannot be noticed.
    pub(super) async fn sync_vaults(chain: &C, st: &mut State, me: &str, trust: &mut String) -> Result<()> {
        let mut named = Vec::new();
        for a in st.signs_for(me) {
            let Some(l) = chain.contracts_of(&a).await? else { return Ok(()) };
            for i in l { if !named.contains(&i) { named.push(i); } }
        }
        st.named = named;
        // Every wallet that owns one signed its start, so the history has it too.
        let ids: std::collections::BTreeSet<Id> = st.vaults.keys().chain(&st.named).chain(&st.followed).chain(st.history.iter().flat_map(|t| &t.contracts))
            .chain(st.locks.open.keys()).chain(st.theirs.values().flat_map(|t| &t.1)).filter(|i| !st.no_vaults.contains(i)).copied().collect();
        if ids.is_empty() { return Ok(()); }
        let mine = st.signs_for(me);
        let armed = crate::armed::code()?.id;
        for i in ids {
            let record = chain.program_record(trust, i).await?;
            let Some(r) = record else {
                if st.is_lock(&i) { st.locks.closed(&i); st.no_vaults.insert(i); continue; }
                match st.vaults.get_mut(&i) { Some(v) => v.stage = Stage::Closed, None => { st.no_vaults.insert(i); } }
                continue;
            };
            let c = programs::contract(&r)?;
            // The vault's code allows no change, so no other contract can
            // turn into one later.
            if savings::known(Id(c.package.0)) { st.vaults.insert(i, savings::read(&c)?); }
            else if c.package.0 == armed.0 { st.locks.open.insert(i, crate::armed::read(&c)?); } else { st.no_vaults.insert(i); }
        }
        // The vault that a waiting request names may be gone since.
        let ask: Vec<(Id, Id)> = st.vaults.iter().filter(|(_, v)| v.stage == Stage::Owner && mine.contains(&v.owner)).filter_map(|(i, v)| Some((*i, v.into?))).collect();
        st.shut.clear();
        for (own, into) in ask {
            let open = match chain.program_record(trust, into).await? {
                None => false,
                Some(r) => { let c = programs::contract(&r)?; savings::known(Id(c.package.0)) && savings::read(&c)?.takes_coins() }
            };
            if !open { st.shut.insert(own); }
        }
        // A recovery wallet without coins cannot pay the fee of its no.
        let ask: Vec<(Id, String)> = st.vaults.iter().filter(|(_, v)| v.stage != Stage::Closed && (mine.contains(&v.owner) || mine.contains(&v.recovery)))
            .map(|(i, v)| (*i, if mine.contains(&v.recovery) { me.to_string() } else { v.recovery.clone() })).collect();
        for (i, a) in ask {
            if chain.has_coins(&a, savings::FEE_COINS_LOW).await? { st.poor.remove(&i); } else { st.poor.insert(i); }
        }
        Ok(())
    }

    /// Vaults this wallet has a key of, also after it took another wallet
    /// over, as of the last refresh. Alarms first, closed ones last.
    pub fn vaults(&self) -> Result<Vec<VaultView>> {
        let s = self.open_session()?;
        let st = &s.state;
        // Somebody else holds the rights of this address by now.
        if st.is_taken() { return Ok(Vec::new()); }
        let mine = st.signs_for(s.vault.address());
        let now = self.chain_now()?;
        let mut out: Vec<VaultView> = st.vaults.iter().filter_map(|(i, r)| r.view(*i, &mine, now, asked_here(st, *i, r), st.poor.contains(i))).collect();
        for v in &mut out { if let Some(l) = &mut v.leaving { l.shut = st.shut.contains(&v.vault); } }
        out.sort_by_key(|v| (v.stage == Stage::Closed, !v.alarm, v.leaving.as_ref().map(|l| l.ready_ms), core::cmp::Reverse(v.amount), v.vault));
        Ok(out)
    }
    /// The chain's time, going on since the last refresh. This device's
    /// clock may be wrong; only what passed since counts.
    pub fn chain_now(&self) -> Result<u64> {
        let st = &self.open_session()?.state;
        Ok(st.chain_ms.saturating_add(self.clock.now_ms().saturating_sub(st.synced_ms)))
    }

    /// Before a vault is made: should its recovery wallet get a few coins
    /// too? After it the vault itself says so, with a button for it.
    pub async fn vault_recovery_poor(&self, recovery: &str) -> Result<bool> {
        if !self.protocol.valid_address(recovery) { return Err(WalletError::BadAddress("check it for a missing or wrong letter".into())); }
        Ok(!self.chain.has_coins(recovery, savings::FEE_COINS_LOW).await?)
    }

    /// The contract call for something a person wants with a vault.
    pub fn vault_action(&self, act: &Act) -> Result<Action> {
        let no = |w: &str| Err(WalletError::NotAllowed(w.into()));
        let coins = |n: u64| match n {
            0 => Err(WalletError::BadAmount("must be more than zero")),
            n if n > amount::CAP_MICRO => Err(WalletError::BadAmount("more than can ever exist")),
            n => Ok(format!("{} BHRAM", programs::format_units(n, 6))),
        };
        let who = |a: &str| if self.protocol.valid_address(a) { Ok(format!("@{a}")) }
            else { Err(WalletError::BadAddress("check it for a missing or wrong letter".into())) };
        let me = self.open_session()?.vault.address().to_string();
        let mine = self.signs_for()?;
        let Some(vault) = act.vault() else {
            return match act {
                Act::Start { amount, recovery } => {
                    if mine.contains(recovery) { return no("the recovery address has to belong to another wallet, kept somewhere else"); }
                    Ok(Action::ProgramStart { package: savings::code()?.id, assets: Vec::new(), values: vec![who(&me)?, who(recovery)?, coins(*amount)?],
                        budget: None, with: Vec::new() })
                }
                Act::StartPocket { amount, recovery, limit, heir } => {
                    if mine.contains(recovery) { return no("the recovery address has to belong to another wallet, kept somewhere else"); }
                    if *limit > amount::CAP_MICRO { return Err(WalletError::BadAmount("more than can ever exist")); }
                    Ok(Action::ProgramStart { package: savings::pocket_code()?.id, assets: Vec::new(),
                        values: vec![who(&me)?, who(recovery)?, who(heir.as_deref().unwrap_or(&me))?, format!("{} BHRAM", programs::format_units(*limit, 6)), coins(*amount)?],
                        budget: None, with: Vec::new() })
                }
                _ => Err(WalletError::Internal("which vault")),
            };
        };
        let v = self.vaults()?.into_iter().find(|v| v.vault == vault)
            .ok_or(WalletError::NotAllowed("this wallet has no key of that vault; refresh first".into()))?;
        if let Act::Feed { .. } = act {
            if v.is_recovery { return no("put coins into this wallet itself"); }
            return Ok(Action::Send { to: v.recovery, amount: savings::FEE_COINS, note: Some("Fees for the vault's recovery wallet".into()) });
        }
        let mut with = Vec::new();
        let (needs, call, values) = match act {
            Act::PutIn { amount, .. } => (Move::PutIn, "deposit", vec![coins(*amount)?]),
            Act::Ask { amount, to, .. } => {
                if *amount > v.amount { return no("the vault does not hold that much"); }
                let mut values = vec![coins(*amount)?, who(to.as_deref().unwrap_or(&me))?];
                if v.pocket.is_some() { values.push(savings::door(None)); }
                (Move::Ask, "ask", values)
            }
            Act::Spend { amount, to, .. } => {
                if v.pocket.as_ref().is_none_or(|p| *amount > p.left) { return no("that is more than the pocket pays at once now; ask for it, then it leaves after 24 hours"); }
                (Move::Spend, "spend", vec![coins(*amount)?, who(to)?, savings::door(None)])
            }
            Act::SetLimit { limit, .. } => {
                if *limit > amount::CAP_MICRO { return Err(WalletError::BadAmount("more than can ever exist")); }
                (Move::SetLimit, "set_limit", vec![format!("{} BHRAM", programs::format_units(*limit, 6))])
            }
            Act::SetHeir { heir, .. } => (Move::SetHeir, "set_heir", vec![who(heir.as_deref().unwrap_or(&v.owner))?]),
            Act::Alive { .. } => (Move::Alive, "alive", vec![]),
            Act::Inherit { .. } => (Move::Inherit, "inherit", vec![]),
            Act::FinishInherit { .. } => (Move::FinishInherit, "finish_inherit", vec![]),
            Act::TakeBack { .. } => (Move::TakeBack, "take_request_back", vec![]),
            Act::Rescue { .. } => (Move::Rescue, "rescue", vec![]),
            Act::RefuseFetch { .. } => (Move::RefuseFetch, "refuse_fetch", vec![]),
            Act::Refuse { .. } => (Move::Refuse, "refuse", vec![]),
            Act::Fetch { .. } => (Move::Fetch, "fetch", vec![]),
            Act::Agree { to, .. } => {
                with.extend([&v.owner, &v.recovery].into_iter().filter(|a| !mine.contains(a)).cloned());
                (Move::Agree, "agree", vec![who(to)?])
            }
            _ => (Move::Finish, if v.stage == Stage::Owner { "finish" } else { "finish_all" }, vec![]),
        };
        if !v.can.contains(&needs) {
            return no(match (v.stage, needs) {
                (Stage::Closed, _) => "this vault has paid everything out",
                (Stage::Dispute, Move::Ask | Move::PutIn) => "the two keys disagree; only both together can move the coins now",
                (_, Move::Finish) if v.leaving.is_some() => "the wait is not over yet",
                (_, Move::Finish) => "nothing was asked for",
                (_, Move::Ask | Move::Fetch) if v.leaving.is_some() => "another request is running already",
                (_, Move::Inherit) => "it is not a year since the owner last signed",
                (_, Move::PutIn) => "it takes no coins while everything is leaving",
                _ => "this wallet cannot do that with the vault now",
            });
        }
        Ok(Action::ProgramCall { contract: vault, call: call.into(), values, budget: None, slip_bps: 0, with })
    }
    /// The same, worked out like any other payment. Then `confirm`.
    pub async fn prepare_vault(&mut self, act: &Act) -> Result<Preview> { self.prepare(self.vault_action(act)?).await }
}

/// The request in the vault is one of this device's own final payments:
/// its block's time and the wait make the vault's date.
fn asked_here(st: &State, vault: Id, r: &Record) -> bool {
    st.payments.iter().any(|p| {
        let (Action::ProgramCall { contract, call, .. }, Status::Final { time_ms, .. }) = (&p.action, &p.status) else { return false };
        *contract == vault && match (r.stage, call.as_str()) {
            (Stage::Owner, "ask") | (Stage::Both, "agree") => r.ready_ms == time_ms.saturating_add(OWNER_WAIT_MS),
            (Stage::Recovery, "fetch") => [RECOVERY_WAIT_MS, DISPUTE_WAIT_MS].iter().any(|w| r.ready_ms == time_ms.saturating_add(*w)),
            _ => false,
        }
    })
}
