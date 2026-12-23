//! The pocket, the waits and the stop button in the open wallet. What the
//! rules say is in `policy.rs`; here is where they get their facts and
//! where `confirm` obeys them.
use super::*;
use crate::offline::{Role, PARAMS};
use crate::policy::{self, Clip, Facts, Level, Notice, Rules, Values, DAY_MS};

const MAX_WAITS: usize = 100;
/// A plan nobody came back to ends so long after its wait.
const WAIT_LIFE_MS: u64 = 7 * DAY_MS;

/// A payment that waits. Nothing of it is signed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Waiting {
    pub id: Id,
    pub action: Action,
    /// What the person asked for, if a vault is part of it.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub asked: Option<Asked>,
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    /// By the chain's clock.
    pub since_ms: u64,
    pub until_ms: u64,
    /// Code of the notice that made it wait.
    pub why: String,
    /// Stopped or paid. Kept for a while, so that an older copy of this
    /// file cannot bring it back.
    #[serde(default)] pub ended: bool,
    /// The payment it became.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub payment: Option<Id>,
}
impl Waiting {
    fn live(&self, now_ms: u64) -> bool { !self.ended && now_ms < self.until_ms.saturating_add(WAIT_LIFE_MS) }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WaitView {
    pub id: Id,
    /// Empty if it is not one receiver.
    pub to: String,
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    /// `stranger`, `over_pocket` or `new_vault`.
    pub why: String,
    pub since_ms: u64,
    pub until_ms: u64,
    /// By the network's clock. It still has to be confirmed.
    pub over: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pocket {
    pub rules: Values,
    /// A looser setting that is still waiting, and when it counts.
    pub next: Option<(Values, u64)>,
    /// Left of the pocket in these 24 hours.
    #[serde(with = "crate::amount::micro")] pub left: u64,
    /// The most that somebody with this device and its key can take now.
    #[serde(with = "crate::amount::micro")] pub reach: u64,
    /// For paying without internet, as last seen. It counts as pocket.
    #[serde(with = "crate::amount::micro")] pub offline: u64,
    /// Ordinary money above the pocket that belongs in the vault.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::amount::micro_option")] pub spare: Option<u64>,
    /// The contract that holds the limit, if this wallet has one. Then the
    /// limit is changed there: `set_limit`.
    pub contract: Option<Id>,
    /// To be paid straight into it: a `bhrv1...` address.
    pub address: Option<String>,
    pub waits: Vec<WaitView>,
}

impl State {
    /// Everything `policy::check` wants to know. `also_ms`: a newer time of
    /// the chain than the last refresh saw.
    fn policy_facts(&self, me: &str, private: Option<String>, action: &Action, also_ms: u64, clip: Option<Clip>) -> Facts {
        let now_ms = self.chain_ms.max(also_ms);
        let mine = self.signs_for(me);
        let owned: Vec<Id> = self.vaults.iter().filter(|(_, r)| mine.contains(&r.owner)).map(|(i, _)| *i).collect();
        let old = |v: &Id| self.history.iter().any(|t| t.contracts.contains(v) && t.time_ms.saturating_add(DAY_MS) <= now_ms);
        let fresh = owned.iter().filter(|v| !old(v)).copied().collect();
        let mut home = mine;
        home.extend(private);
        home.extend(owned.iter().map(Id::to_string));
        home.extend([crate::savings::code(), crate::savings::pocket_code()].into_iter().flatten().map(|c| c.id.to_string()));
        let vaults: Vec<Id> = self.vaults.keys().copied().collect();
        // On their way to where they are counted.
        let coming = self.payments.iter().fold(0u64, |n, p| n.saturating_add(match (&p.action, &p.status) {
            (Action::OfflineDeposit { amount }, Status::Pending) | (Action::IslandLock { amount, .. }, Status::Pending) => *amount,
            (Action::IslandLock { amount, minutes, .. }, Status::Final { time_ms, .. })
                if time_ms.saturating_add(u64::from(*minutes).saturating_mul(60_000)) > now_ms => *amount,
            // Locked for a shop: counted below once it is in a block.
            (a, Status::Pending) if crate::armed::starts(a) => p.input_total.saturating_sub(p.change).saturating_sub(p.fee),
            _ => 0,
        }));
        let locked = self.locks.locked(&self.signs_for(me));
        let mut paid = policy::paid(self, &vaults);
        for w in self.waits.iter().filter(|w| w.payment.is_some()) {
            for p in paid.iter_mut().filter(|p| p.id == w.payment) { p.waited_ms = w.until_ms.saturating_sub(w.since_ms); }
        }
        Facts { now_ms, home, vaults, fresh, paid, offline: self.offline_total.saturating_add(coming).saturating_add(locked), clip,
            locks: self.locks.open.keys().copied().collect(),
            waiting_since_ms: self.wait_of(action, now_ms).map(|w| w.since_ms) }
    }
    /// The wallet's own contract with a pocket: the fullest.
    pub(super) fn own_pocket(&self, me: &str) -> Option<(Id, &crate::savings::Record)> {
        self.vaults.iter().filter(|(_, r)| r.owner == me && r.pocket.is_some() && r.stage != crate::savings::Stage::Closed)
            .max_by_key(|(i, r)| (r.amount, **i)).map(|(i, r)| (*i, r))
    }
    /// With a pocket contract its limit counts, for every device alike.
    fn rules_now(&self, me: &str, now_ms: u64) -> Rules {
        match self.own_pocket(me).and_then(|(_, r)| r.pocket.as_ref()) { Some(p) => self.rules.with_limit(p.limit_at(now_ms)), None => self.rules }
    }
    pub(super) fn wait_of(&self, action: &Action, now_ms: u64) -> Option<&Waiting> {
        self.waits.iter().filter(|w| w.live(now_ms) && (w.action == *action || crate::armed::same_plan(&w.action, action))).min_by_key(|w| w.since_ms)
    }
    /// It was paid: the same wait is not good for a second payment.
    pub(super) fn wait_paid(&mut self, action: &Action, now_ms: u64, payment: Id) {
        let Some(id) = self.wait_of(action, now_ms).map(|w| w.id) else { return };
        for w in self.waits.iter_mut().filter(|w| w.id == id) { (w.ended, w.payment) = (true, Some(payment)); }
    }
    /// If the payment could not be saved.
    pub(super) fn wait_unpaid(&mut self, payment: Id) {
        for w in self.waits.iter_mut().filter(|w| w.payment == Some(payment)) { (w.ended, w.payment) = (false, None); }
    }
    /// What was stopped or paid in one copy stays so. The rules set last
    /// count.
    pub(crate) fn merge_policy(&mut self, rules: Rules, waits: Vec<Waiting>, offline: Option<u64>) {
        self.rules.merge(rules);
        for o in waits {
            match self.waits.iter_mut().find(|w| w.id == o.id) {
                Some(w) => { w.ended |= o.ended; w.payment = w.payment.or(o.payment); }
                None => self.waits.push(o),
            }
        }
        if let Some(n) = offline { self.offline_total = n; }
        let now = self.chain_ms;
        self.waits.retain(|w| now < w.until_ms.saturating_add(WAIT_LIFE_MS).saturating_add(WAIT_LIFE_MS));
    }
    /// This wallet never had anything, so there is nothing to protect yet.
    fn untouched(&self) -> bool {
        self.history.is_empty() && self.payments.is_empty() && self.notes.is_empty() && self.pool.history.is_empty()
    }
}

/// `Wait` and `Block` as an error.
fn obey(notices: Vec<Notice>) -> Result<()> {
    match notices.into_iter().find(|n| n.level >= Level::Wait) {
        None => Ok(()),
        Some(Notice { level: Level::Wait, text, until_ms, .. }) => Err(WalletError::Waits { text, until_ms: until_ms.unwrap_or(0) }),
        Some(n) => Err(WalletError::AgainstRules(n.text)),
    }
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// What the rules say about this action now. `total`: what leaves.
    pub(super) fn policy_says(&self, action: &Action, total: u64, chain_ms: u64) -> Result<Vec<Notice>> {
        let s = self.open_session()?;
        let f = s.state.policy_facts(s.vault.address(), s.pool.as_ref().map(Pool::address), action, chain_ms, self.clip.clone());
        Ok(policy::check(action, total, &f, &s.state.rules_now(s.vault.address(), f.now_ms)))
    }
    /// Nothing that has to wait gets a signature.
    pub(super) fn policy_gate(&self, action: &Action, total: u64, chain_ms: u64) -> Result<()> {
        obey(self.policy_says(action, total, chain_ms)?)
    }
    /// Money that can already pay without internet: the free deposit, and
    /// the notes on this device with what backs them.
    pub(super) async fn look_offline(&mut self) -> Result<()> {
        if self.protocol.offline().is_none() { return Ok(()); }
        let a = self.offline_account().await?;
        let ratio = PARAMS.tier(if a.chip { bhram_offline::Tier::Chip } else { bhram_offline::Tier::Plain }).bond_ratio;
        let notes = self.offline_info().await?.notes.iter().fold(0u64, |n, x| n.saturating_add(match (&x.role, &x.status) {
            (_, Status::Final { .. } | Status::Refused { .. }) => 0,
            (Role::Received, _) => x.value,
            _ => x.value.saturating_mul(ratio),
        }));
        self.session_mut()?.state.offline_total = a.free.saturating_add(notes);
        Ok(())
    }

    /// What the clipboard held, from an app that watched it. It is used for
    /// the hint `clipboard_changed` and forgotten when the wallet is locked.
    pub fn saw_clipboard(&mut self, clip: Option<Clip>) { self.clip = clip; }

    /// Begin the wait of a draft whose notices ask for one. Nothing is
    /// signed. Asking twice for the same is one wait.
    pub async fn wait_start(&mut self, draft: &str) -> Result<WaitView> {
        let d = self.drafts.get(draft).ok_or(WalletError::StaleDraft("make a new one"))?;
        let (action, total, base_ms, asked) = (d.action.clone(), d.total, d.base_ms, d.asked.clone());
        self.wait_for(action, total, base_ms, asked).await
    }
    /// The same for a payment out of a group's money, before `shared_start`.
    pub async fn shared_wait(&mut self, note: Id, to: &str) -> Result<WaitView> {
        let total = self.open_session()?.state.notes.get(&note).map(|n| n.value).ok_or(WalletError::NoteUsed)?;
        let (_, now) = self.newest().await?;
        self.wait_for(Action::Release { note, how: Unlock::Key, to: Some(to.into()) }, total, now, None).await
    }
    async fn wait_for(&mut self, action: Action, total: u64, chain_ms: u64, asked: Option<Asked>) -> Result<WaitView> {
        let now = self.open_session()?.state.chain_ms.max(chain_ms);
        let says = self.policy_says(&action, total, now)?;
        if let Some(n) = says.iter().find(|n| n.level == Level::Block) { return Err(WalletError::AgainstRules(n.text.clone())); }
        let Some(n) = says.iter().filter(|n| n.level == Level::Wait).max_by_key(|n| n.until_ms) else {
            return Err(WalletError::NotAllowed("this payment does not have to wait".into()));
        };
        let new = Waiting { id: Id(random::<32>()?), amount: total, since_ms: now, until_ms: n.until_ms.unwrap_or(now), why: n.code.into(),
            ended: false, payment: None, action, asked };
        let st = &mut self.session_mut()?.state;
        let id = match st.wait_of(&new.action, now) {
            Some(w) => w.id,
            None => {
                if st.waits.iter().filter(|w| w.live(now)).count() >= MAX_WAITS { return Err(WalletError::NotAllowed("too many payments are waiting".into())); }
                let id = new.id;
                st.waits.push(new);
                id
            }
        };
        self.save().await?;
        self.waits()?.into_iter().find(|w| w.id == id).ok_or(WalletError::UnknownPayment)
    }
    /// The stop button. It never waits.
    pub async fn wait_stop(&mut self, id: Id) -> Result<()> {
        let st = &mut self.session_mut()?.state;
        let w = st.waits.iter_mut().find(|w| w.id == id).ok_or(WalletError::UnknownPayment)?;
        if w.payment.is_some() { return Err(WalletError::NotAllowed("this payment was already sent".into())); }
        w.ended = true;
        self.save().await
    }
    /// After the wait: the same payment, worked out new, for `confirm`.
    pub async fn wait_send(&mut self, id: Id) -> Result<Preview> {
        let st = &self.open_session()?.state;
        let a = st.waits.iter().find(|w| w.id == id && w.live(st.chain_ms)).map(|w| (w.action.clone(), w.since_ms)).ok_or(WalletError::UnknownPayment)?;
        let a = self.arm_again(a.0, a.1).await?;
        self.prepare(a).await
    }
    pub fn waits(&self) -> Result<Vec<WaitView>> {
        let st = &self.open_session()?.state;
        let mut out: Vec<WaitView> = st.waits.iter().filter(|w| w.live(st.chain_ms)).map(|w| WaitView { id: w.id,
            to: w.asked.as_ref().map(|a| a.to.clone()).or_else(|| policy::receiver(&w.action)).unwrap_or_default(),
            amount: w.asked.as_ref().map_or(w.amount, |a| a.amount), why: w.why.clone(), since_ms: w.since_ms, until_ms: w.until_ms,
            over: st.chain_ms >= w.until_ms }).collect();
        out.sort_by_key(|w| w.until_ms);
        Ok(out)
    }

    /// As of the last refresh.
    pub fn pocket(&self) -> Result<Pocket> {
        let s = self.open_session()?;
        let st = &s.state;
        let f = st.policy_facts(s.vault.address(), s.pool.as_ref().map(Pool::address), &Action::Combine {}, 0, None);
        let own = st.own_pocket(s.vault.address());
        let now = self.chain_now()?;
        let held = own.and_then(|(_, r)| r.pocket.as_ref());
        let all = st.rules_now(s.vault.address(), f.now_ms);
        let (rules, b) = (all.at(f.now_ms), self.balance()?);
        let inside = own.map_or(0, |(_, r)| r.left(now));
        let raise = held.and_then(|p| p.raise).filter(|r| r.1 > now).map(|(limit, from)| (Values { limit, ..rules }, from));
        Ok(Pocket { rules, next: raise.or(all.waiting(f.now_ms)), left: if own.is_some() { inside } else { rules.limit.saturating_sub(policy::spent_today(&f)) },
            reach: policy::within_reach(b.available.saturating_add(b.private), f.offline, inside), offline: f.offline,
            spare: if own.is_some() { policy::to_pocket(b.available) } else { policy::to_vault(b.available, f.offline, rules.limit) },
            contract: own.map(|o| o.0), address: own.filter(|(_, r)| r.takes_coins()).and_then(|(i, _)| bhram_core::contract_text(&i.0).ok()), waits: self.waits()? })
    }
    /// Safer at once, looser after 24 hours of the chain's time. The first
    /// setting of a wallet that never had anything counts at once.
    pub async fn set_pocket(&mut self, to: Values) -> Result<Pocket> {
        let now = self.open_session()?.state.chain_ms;
        let st = &mut self.session_mut()?.state;
        if st.untouched() { st.rules = Rules::first(to, now); }
        else if now == 0 { return Err(WalletError::NotAllowed("refresh first".into())); }
        else { st.rules.change(to, now); }
        self.save().await?;
        self.pocket()
    }
}
