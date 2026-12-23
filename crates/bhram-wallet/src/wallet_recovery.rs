//! Recovery with the backup key: taking another wallet over, noticing that
//! somebody takes this one over, and stopping that.
//!
//! The ledger only records who holds the rights of an address and from
//! when. Nothing moves by itself. What the node says about it is proven
//! against a certified block, also "there is no recovery", so a node cannot
//! keep quiet about a waiting one.
use super::*;

/// Notes of the lost wallet looked at to find one that can pay the fee.
const MAX_LOOK: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryState {
    /// Nothing on chain: not there yet, or cancelled.
    None,
    /// The seven days are running; the old wallet can still stop it.
    Waiting,
    /// The new owner holds every right.
    InForce,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RecoveryView {
    /// The wallet that is taken over.
    pub address: String,
    pub state: RecoveryState,
    pub new_owner: Option<String>,
    pub at_ms: Option<u64>,
    /// This wallet can sign for it now.
    pub mine: bool,
    /// Its ordinary money, not brought here yet.
    #[serde(with = "crate::amount::micro")]
    pub left: u64,
}

impl State {
    pub(super) fn recovery_view(&self, address: &str, me: &str, t: Option<&Takeover>) -> RecoveryView {
        let state = match t { None => RecoveryState::None, Some(t) if t.at_ms <= self.chain_ms => RecoveryState::InForce,
            Some(_) => RecoveryState::Waiting };
        RecoveryView { state, new_owner: t.map(|t| t.new_owner.clone()), at_ms: t.map(|t| t.at_ms),
            mine: address != me && self.signs_for(me).iter().any(|a| a == address),
            left: self.notes_of(address).iter().map(|n| n.value).fold(0, u64::saturating_add), address: address.into() }
    }
    /// Free ordinary notes of a wallet taken over.
    pub(super) fn notes_of(&self, address: &str) -> Vec<NoteFact> {
        let reserved = self.reserved();
        self.notes.values().filter(|n| n.proven && n.lock.is_none() && n.owner.as_deref() == Some(address)
            && !reserved.contains(&n.id)).cloned().collect()
    }
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// Wallets this one takes over or has taken over.
    pub fn recoveries(&self) -> Result<Vec<RecoveryView>> {
        let s = self.open_session()?;
        Ok(s.state.takes.iter().map(|(a, t)| s.state.recovery_view(a, s.vault.address(), t.as_ref())).collect())
    }

    /// Work out taking over the wallet of these words. Confirm it like any
    /// other preview. The words stay in memory until then, never on disk.
    ///
    /// It needs one ordinary note in that wallet, which pays the fee.
    pub async fn prepare_recovery(&mut self, lost: Secret) -> Result<Preview> {
        let no = |w: &str| Err(WalletError::NotAllowed(w.into()));
        let now = self.clock.now_ms();
        let (base, base_ms) = self.newest().await?;
        let me = self.info()?.address;
        let from = self.protocol.address(&lost)?;
        if from == me { return no("these are the words of this very wallet; make a new wallet and recover into it"); }
        let mut trust = self.open_session()?.state.trust.clone();
        if self.chain.recovery(&mut trust, &me).await?.is_some() {
            return no("this wallet is being recovered itself; use a new one");
        }
        match self.chain.recovery(&mut trust, &from).await? {
            Some(t) if t.new_owner == me => return no("this recovery is already on its way"),
            Some(_) => return no("somebody already recovers that wallet; open it with its words and cancel that first"),
            None => {}
        }
        let action = Action::Recover { from: from.clone() };
        let fee = self.protocol.fee(&action, 1, true)?;
        let mut plain = self.chain.reported_notes(&from).await?;
        plain.retain(|n| n.lock.is_none() && n.value > fee);
        plain.sort_by_key(|n| (n.value, n.id));
        let ids: Vec<Id> = plain.iter().take(MAX_LOOK).map(|n| n.id).collect();
        let Some(note) = self.chain.prove_notes(&mut trust, &from, &ids).await?.into_iter().find(|n| n.value > fee && n.lock.is_none())
            else { return no("that wallet has no ordinary money to pay the fee; send it a little first") };
        let same_as_pending = self.open_session()?.state.payments.iter().rev()
            .find(|p| p.status == Status::Pending && p.action == action).map(|p| p.id);
        let change = note.value.checked_sub(fee).ok_or(WalletError::Internal("change"))?;
        let mut preview = Preview { draft: hex::encode(random::<16>()?), amount: 0, fee, total: 0, receives: 0, change,
            notes_used: 1, left: self.balance()?.available, paid_before: Vec::new(), notices: Vec::new(), asked: None, says: Default::default(), call: None, same_as_pending, action: action.clone() };
        preview.says = self.words(&action, &preview, &me).await?;
        self.keep_draft(&preview.draft, Draft { action, order: None, private: false, notes: vec![note], extra: None, claims: vec![],
            change, fee, income: 0, turn: 0, leads: None, duty: Id::default(), lost: Some(lost), base, base_ms, at: now, deposit: 0, total: 0, asked: None });
        Ok(preview)
    }

    /// Look for rights that another wallet has passed to this one, for
    /// example after restoring this wallet from its words.
    pub async fn adopt(&mut self, address: &str) -> Result<()> {
        if !self.protocol.valid_address(address) { return Err(WalletError::BadAddress("check it for a missing or wrong letter".into())); }
        let s = self.session_mut()?;
        if s.vault.address() == address || s.state.takes.contains_key(address) { return Ok(()); }
        if s.state.takes.len() >= MAX_WATCHED { return Err(WalletError::NotAllowed("too many recovered wallets".into())); }
        s.state.takes.insert(address.into(), None);
        self.save().await
    }

    /// Who holds the rights of this wallet, and whose rights it holds.
    /// If nobody can tell, the last known answer stays and the reason is
    /// given back.
    pub(super) async fn sync_recovery(chain: &C, st: &mut State, fresh: &[TxFact], me: &str, trust: &mut String) -> Option<String> {
        // Started on another device, or before a restore.
        let known: Vec<String> = st.history.iter().chain(fresh).filter(|t| t.kind == TAKES).flat_map(|t| t.with.iter().cloned()).collect();
        for a in known { if a != me { st.takes.entry(a).or_insert(None); } }
        let mut trouble = None;
        match chain.recovery(trust, me).await { Ok(t) => st.taken = t, Err(e) => trouble = Some(e.to_string()) }
        for (a, t) in &mut st.takes {
            match chain.recovery(trust, a).await { Ok(n) => *t = n, Err(e) => trouble = Some(e.to_string()) }
        }
        trouble
    }
}
