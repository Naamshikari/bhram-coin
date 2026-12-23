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
    /// The recovery address of the safe behind an address, if it takes coins
    /// now. What cannot go into the safe any more goes there, where `rescue`
    /// sends the rest of it: the owner's daily key may be stolen by then.
    async fn open_safe(&self, id: Id) -> Result<String> {
        let mut trust = self.open_session()?.state.trust.clone();
        let gone = || WalletError::NotAllowed("this safe is closed or takes no coins now; ask for another address".into());
        let c = programs::contract(&self.chain.program_record(&mut trust, id).await?.ok_or_else(gone)?)?;
        if !savings::known(Id(c.package.0)) { return Err(WalletError::BadAddress("it names a contract that is not a safe".into())); }
        let r = savings::read(&c)?;
        if r.takes_coins() { Ok(r.recovery) } else { Err(gone()) }
    }

    /// A payment as the person asked for it, turned into the one to make:
    /// straight into the receiver's safe if the address names one, and out
    /// of the own safe if there is not enough ordinary money.
    pub(super) async fn by_safe(&self, a: Action, chain_ms: u64) -> Result<(Action, Option<Asked>)> {
        let Action::Send { to, amount, note } = &a else {
            // One of these that comes back after a wait, or as a chore.
            let st = &self.open_session()?.state;
            let asked = match &a {
                Action::ProgramCall { contract, call, .. } if call == "finish" => st.request_of(*contract).and_then(|p| p.asked.clone()),
                _ => st.wait_of(&a, st.chain_ms.max(chain_ms)).and_then(|w| w.asked.clone()),
            };
            // The address in it gets the coins if the safe takes none, so it
            // has to be the one that safe names itself.
            if let Action::ProgramCall { contract, call, values, .. } = &a {
                let door = values.get(2).and_then(|d| savings::door_of(d)).filter(|_| st.vaults.contains_key(contract) && (call == "spend" || call == "ask"));
                if let Some(id) = door {
                    if values.get(1).map(|t| t.trim_start_matches('@')) != Some(self.open_safe(id).await?.as_str()) {
                        return Err(WalletError::NotAllowed("that safe has another recovery address".into()));
                    }
                }
            }
            return Ok((a, asked));
        };
        let amount = *amount;
        if let Some(n) = note { crate::request::clean_note(n)?; }
        let safe = if names_safe(to) { Some(safe_id(to)?) } else { None };
        // Who gets the coins if that safe takes none any more.
        let or_to = match safe { Some(id) => self.open_safe(id).await?, None => to.clone() };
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
        let call = run(own, if waits { "ask" } else { "spend" }, vec![coins, format!("@{or_to}"), savings::door(safe)]);
        self.after_restore(&call)?;
        Ok((call, asked(true, waits)))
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
    /// A request into a safe that has been closed since waits for a person.
    ///
    /// Nothing here pays anybody but the owner's own safe, the recovery
    /// address in it, and what the owner asked for on this device.
    pub async fn chores(&mut self) -> Result<Vec<Payment>> {
        let mut done = Vec::new();
        for _ in 0..MAX_CHORES {
            let Some(a) = self.next_chore()? else { break };
            // One that cannot be done now is tried again after the next refresh.
            let Ok(p) = self.prepare(a).await else { break };
            match self.confirm(&p.draft).await {
                Ok(x) => done.push(x),
                Err(WalletError::Waits { .. } | WalletError::RestoredWait(_) | WalletError::NoteUsed | WalletError::Insufficient { .. }) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(done)
    }
    fn next_chore(&self) -> Result<Option<Action>> {
        let s = self.open_session()?;
        let st = &s.state;
        if st.is_taken() { return Ok(None); }
        let now = self.chain_now()?;
        let Some((vault, r)) = st.own_pocket(s.vault.address()) else { return Ok(None) };
        let Some(v) = self.vaults()?.into_iter().find(|v| v.vault == vault) else { return Ok(None) };
        // Anything of ours at this contract that is not decided yet.
        let busy = |c: &str| st.payments.iter().any(|p| p.status == Status::Pending
            && matches!(&p.action, Action::ProgramCall { contract, call, .. } if *contract == vault && call == c));
        if v.leaving.as_ref().is_some_and(|l| l.asked_here && l.left_ms == 0 && !l.shut) && r.stage == Stage::Owner && !busy("finish") { return self.vault_action(&Act::Finish { vault }).map(Some); }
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
