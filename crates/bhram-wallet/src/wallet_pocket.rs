//! The safe every wallet starts with: how payments go through its contract,
//! what it does by itself, and the second set of words for its recovery.
use super::*;
use crate::policy::{self, DAY_MS, LIFE_SIGN_MS};
use crate::programs;
use crate::savings::{self, Act, Stage};

impl State {
    /// This device's own payment behind the request that waits in a safe.
    fn request_of(&self, vault: Id) -> Option<&Payment> {
        let ready = self.vaults.get(&vault).filter(|r| r.stage == Stage::Owner)?.ready_ms;
        self.payments.iter().find(|p| match (&p.action, &p.status) {
            (Action::ProgramCall { contract, call, .. }, Status::Final { time_ms, .. }) =>
                *contract == vault && call == "ask" && time_ms.saturating_add(savings::OWNER_WAIT_MS) == ready,
            _ => false,
        })
    }
}

/// Most chores done in one go.
const MAX_CHORES: usize = 4;

/// A payment as the person asked for it, when a safe is part of it. Stays
/// on this device, with the payment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Asked {
    /// As the person typed it.
    pub to: String,
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub note: Option<String>,
    /// Out of this wallet's own safe.
    pub from_safe: bool,
    /// More than the pocket has left: it leaves after 24 hours, and can be
    /// stopped until then.
    pub waits: bool,
}

fn names_safe(a: &str) -> bool { a.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("bhrv1")) }
fn safe_id(a: &str) -> Result<Id> { bhram_core::contract_from_text(a).map(Id).map_err(|e| WalletError::BadAddress(e.to_string())) }

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// The safe behind an address, if it takes coins now.
    async fn open_safe(&self, id: Id) -> Result<()> {
        let mut trust = self.open_session()?.state.trust.clone();
        let gone = || WalletError::NotAllowed("this safe is closed or takes no coins now; ask for another address".into());
        let c = programs::contract(&self.chain.program_record(&mut trust, id).await?.ok_or_else(gone)?)?;
        if !savings::known(Id(c.package.0)) { return Err(WalletError::BadAddress("it names a contract that is not a safe".into())); }
        if savings::read(&c)?.takes_coins() { Ok(()) } else { Err(gone()) }
    }

    /// A payment as the person asked for it, turned into the one to make:
    /// straight into the receiver's safe if the address names one, and out
    /// of the own safe if there is not enough ordinary money.
    pub(super) async fn by_safe(&self, a: Action, chain_ms: u64) -> Result<(Action, Option<Asked>)> {
        let Action::Send { to, amount, note } = &a else {
            // One of these that comes back after a wait, or as a chore.
            let st = &self.open_session()?.state;
            let asked = match &a {
                // It counts as waited, so it has to be what was asked for:
                // this receiver, this amount.
                Action::SafeToSafe { from, to, amount, finish: true } => {
                    let asked = st.request_of(*from).and_then(|p| p.asked.clone()).filter(|x| x.amount == *amount && safe_id(&x.to).is_ok_and(|i| i == *to));
                    if asked.is_none() { return Err(WalletError::NotAllowed("nobody asked for this payment on this device".into())); }
                    asked
                }
                _ => st.wait_of(&a, st.chain_ms.max(chain_ms)).and_then(|w| w.asked.clone()),
            };
            return Ok((a, asked));
        };
        let amount = *amount;
        if let Some(n) = note { crate::request::clean_note(n)?; }
        let safe = if names_safe(to) { Some(safe_id(to)?) } else { None };
        if let Some(id) = safe { self.open_safe(id).await?; }
        let asked = |from_safe, waits| Some(Asked { to: to.clone(), amount, note: note.clone(), from_safe, waits });
        let coins = format!("{} BHRAM", programs::format_units(amount, 6));
        let run = |contract, call: &str, values| Action::ProgramCall { contract, call: call.into(), values, budget: None, slip_bps: 0, with: Vec::new() };
        let plain = || match safe { Some(id) => (run(id, "deposit", vec![coins.clone()]), asked(false, false)), None => (a.clone(), None) };
        let s = self.open_session()?;
        let me = s.vault.address();
        let Some((own, r)) = s.state.own_pocket(me) else { return Ok(plain()) };
        if self.max_sendable()? >= amount || amount == 0 || safe == Some(own) || safe.is_none() && !self.protocol.valid_address(to) { return Ok(plain()); }
        let waits = r.left(self.chain_now()?) < amount;
        if waits && (r.stage != Stage::Quiet || r.amount < amount) { return Ok(plain()); }
        let call = match safe {
            // A request can only name a person. This one names the owner, and
            // when its day is over the coins go on to the other safe.
            Some(_) if waits => run(own, "ask", vec![coins, format!("@{me}")]),
            Some(id) => Action::SafeToSafe { from: own, to: id, amount, finish: false },
            None => run(own, if waits { "ask" } else { "spend" }, vec![coins, format!("@{to}")]),
        };
        self.after_restore(&call)?;
        Ok((call, asked(true, waits)))
    }

    /// The action as the notices have to see it: a request that goes on to
    /// another safe names its owner, and the hints are about the receiver.
    pub(super) fn meant(action: &Action, asked: Option<&Asked>) -> Action {
        let mut a = action.clone();
        if let (Action::ProgramCall { call, values, .. }, Some(x)) = (&mut a, asked.filter(|x| x.from_safe && x.waits)) {
            if let (true, Ok(id), Some(to)) = (call == "ask", safe_id(&x.to), values.get_mut(1)) { *to = format!("@{id}"); }
        }
        a
    }

    /// Look at this safe too: this wallet is its heir. `address`: the
    /// owner's `bhrv1...` address.
    pub async fn follow_safe(&mut self, address: &str) -> Result<()> {
        let id = safe_id(address)?;
        let st = &mut self.session_mut()?.state;
        if st.followed.len() >= MAX_WATCHED { return Err(WalletError::NotAllowed("too many watched addresses".into())); }
        st.followed.insert(id);
        st.no_vaults.remove(&id);
        self.save().await
    }

    /// Everything but the fees, for a new safe. 0: not worth one yet.
    pub fn first_amount(&self) -> Result<u64> { Ok(policy::to_pocket(self.max_sendable()?).unwrap_or(0)) }

    // ---- recovery on paper ----

    /// A new wallet for recovery, as 24 words to write down. It has nothing
    /// to do with this wallet's own words, which are on this device. It is
    /// kept in memory until `second_words_written`, and never saved.
    pub fn second_words(&mut self) -> Result<Zeroizing<String>> {
        self.open_session()?;
        let s = Secret::generate()?;
        let words = s.words()?;
        self.second = Some(s);
        Ok(words)
    }
    /// Asks for at least three of them, counted from 1. Right: gives the
    /// recovery address, and forgets the words.
    pub fn second_words_written(&mut self, answers: &[(usize, &str)]) -> Result<String> {
        let s = self.second.as_ref().ok_or(WalletError::NotAllowed("make the words first".into()))?;
        s.check_answers(answers)?;
        let address = self.protocol.address(s)?;
        self.second = None;
        Ok(address)
    }

    // ---- by itself ----

    /// What the wallet does without being asked, after a refresh: pay out a
    /// request of this device whose wait is over, put coins that came in
    /// into the safe, give the recovery wallet its fees, and a sign of life
    /// once in half a year. Call it only after the owner opened the wallet:
    /// the sign of life keeps the heir away.
    ///
    /// Nothing here pays anybody but the owner's own safe, the recovery
    /// address in it, and what the owner asked for on this device.
    pub async fn chores(&mut self) -> Result<Vec<Payment>> {
        let mut done = Vec::new();
        let mut stuck = false;
        for _ in 0..MAX_CHORES {
            let Some(a) = self.next_chore(stuck)? else { break };
            let to_safe = matches!(a, Action::SafeToSafe { .. });
            // One that cannot be done now is tried again after the next
            // refresh. A receiver's closed safe must not hold up the rest:
            // without the sign of life the heir could ask.
            let p = match self.prepare(a).await {
                Ok(p) => p,
                Err(_) if to_safe => { stuck = true; continue; }
                Err(_) => break,
            };
            match self.confirm(&p.draft).await {
                Ok(x) => done.push(x),
                Err(WalletError::Waits { .. } | WalletError::RestoredWait(_) | WalletError::NoteUsed | WalletError::Insufficient { .. }) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(done)
    }
    /// `stuck`: the payment into another safe cannot go now.
    fn next_chore(&self, stuck: bool) -> Result<Option<Action>> {
        let s = self.open_session()?;
        let st = &s.state;
        if st.is_taken() { return Ok(None); }
        let now = self.chain_now()?;
        let Some((vault, r)) = st.own_pocket(s.vault.address()) else { return Ok(None) };
        let Some(v) = self.vaults()?.into_iter().find(|v| v.vault == vault) else { return Ok(None) };
        // Anything of ours at this contract that is not decided yet.
        let busy = |c: &str| st.payments.iter().any(|p| p.status == Status::Pending
            && match &p.action {
                Action::ProgramCall { contract, call, .. } => *contract == vault && call == c,
                Action::SafeToSafe { from, finish, .. } => *from == vault && c == if *finish { "finish" } else { "spend" },
                _ => false,
            });
        if !stuck && v.leaving.as_ref().is_some_and(|l| l.asked_here && l.left_ms == 0) && r.stage == Stage::Owner && !busy("finish") {
            // For another safe: straight on. If that one takes nothing any
            // more, the request stays here, seen by its owner.
            return match st.request_of(vault).and_then(|p| p.asked.as_ref()).filter(|a| names_safe(&a.to)) {
                Some(a) => Ok(Some(Action::SafeToSafe { from: vault, to: safe_id(&a.to)?, amount: a.amount, finish: true })),
                None => self.vault_action(&Act::Finish { vault }).map(Some),
            };
        }
        let fed = st.payments.iter().any(|p| matches!(&p.action, Action::Send { to, amount, .. } if *to == r.recovery && *amount == savings::FEE_COINS)
            && match p.status { Status::Pending => true, Status::Final { time_ms, .. } => time_ms.saturating_add(DAY_MS.saturating_mul(7)) > now, _ => false });
        if v.recovery_empty && !fed && self.max_sendable()? > savings::FEE_COINS { return self.vault_action(&Act::Feed { vault }).map(Some); }
        if r.pocket.as_ref().is_some_and(|p| p.seen_ms.saturating_add(LIFE_SIGN_MS) <= now) && !busy("alive") { return self.vault_action(&Act::Alive { vault }).map(Some); }
        // Coins the owner has just taken out are meant for something.
        let out = st.history.iter().any(|t| t.contracts.contains(&vault) && t.received > t.sent && t.time_ms.saturating_add(DAY_MS) > now);
        if !out && r.takes_coins() && !busy("deposit") && !busy("spend") {
            if let Some(amount) = policy::to_pocket(self.max_sendable()?) { return self.vault_action(&Act::PutIn { vault, amount }).map(Some); }
        }
        Ok(None)
    }
}
