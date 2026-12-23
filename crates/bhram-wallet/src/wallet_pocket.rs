//! The safe every wallet starts with: how payments go through its contract,
//! what it does by itself, and the second set of words for its recovery.
use super::*;
use crate::policy::{self, DAY_MS, LIFE_SIGN_MS};
use crate::programs;
use crate::savings::{self, Act, Stage};

/// Most chores done in one go.
const MAX_CHORES: usize = 4;

/// A payment that leaves through the wallet's own contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ByPocket {
    /// As the person typed it.
    pub to: String,
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    /// More than the pocket has left: it leaves after 24 hours, and can be
    /// stopped until then.
    pub waits: bool,
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// A payment as the person asked for it, turned into the one to make:
    /// straight into the receiver's contract if the address names one, and
    /// out of the own contract if there is not enough ordinary money.
    pub(super) async fn by_pocket(&self, a: Action) -> Result<(Action, Option<ByPocket>)> {
        let Action::Send { to, amount, note } = &a else { return Ok((a, None)) };
        let (typed, amount) = (to.clone(), *amount);
        let free = self.max_sendable()?;
        let coins = format!("{} BHRAM", programs::format_units(amount, 6));
        let mut to = typed.clone();
        if to.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("bhrv1")) {
            let id = Id(bhram_core::contract_from_text(&to).map_err(|e| WalletError::BadAddress(e.to_string()))?);
            let mut trust = self.open_session()?.state.trust.clone();
            let gone = || WalletError::NotAllowed("this safe is closed or takes no coins now; ask for another address".into());
            let c = programs::contract(&self.chain.program_record(&mut trust, id).await?.ok_or_else(gone)?)?;
            if !savings::known(Id(c.package.0)) { return Err(WalletError::BadAddress("it names a contract that is not a safe".into())); }
            let r = savings::read(&c)?;
            if !r.takes_coins() { return Err(gone()); }
            if free >= amount {
                return Ok((Action::ProgramCall { contract: id, call: "deposit".into(), values: vec![coins], budget: None, slip_bps: 0, with: Vec::new() }, None));
            }
            // The own contract pays people, not contracts. The receiver's
            // wallet moves it into the safe.
            to = r.owner;
        }
        let plain = Action::Send { to: to.clone(), amount, note: note.clone() };
        let s = self.open_session()?;
        let Some((contract, r)) = s.state.own_pocket(s.vault.address()) else { return Ok((plain, None)) };
        if free >= amount || amount == 0 || !self.protocol.valid_address(&to) { return Ok((plain, None)); }
        let waits = r.left(self.chain_now()?) < amount;
        if waits && (r.stage != Stage::Quiet || r.amount < amount) { return Ok((plain, None)); }
        let call = Action::ProgramCall { contract, call: if waits { "ask" } else { "spend" }.into(), values: vec![coins, format!("@{to}")],
            budget: None, slip_bps: 0, with: Vec::new() };
        // A second payment like the first may be meant twice; the preview
        // shows that. After a restore it must not go out unseen.
        self.after_restore(&call)?;
        Ok((call, Some(ByPocket { to: typed, amount, waits })))
    }

    /// Look at this safe too: this wallet is its heir. `address`: the
    /// owner's `bhrv1...` address.
    pub async fn follow_safe(&mut self, address: &str) -> Result<()> {
        let id = Id(bhram_core::contract_from_text(address).map_err(|e| WalletError::BadAddress(e.to_string()))?);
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
        for _ in 0..MAX_CHORES {
            let Some(act) = self.next_chore()? else { break };
            // One that cannot be done now is tried again after the next refresh.
            let Ok(p) = self.prepare_vault(&act).await else { break };
            match self.confirm(&p.draft).await {
                Ok(x) => done.push(x),
                Err(WalletError::Waits { .. } | WalletError::RestoredWait(_) | WalletError::NoteUsed | WalletError::Insufficient { .. }) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(done)
    }
    fn next_chore(&self) -> Result<Option<Act>> {
        let s = self.open_session()?;
        let st = &s.state;
        if st.is_taken() { return Ok(None); }
        let now = self.chain_now()?;
        let Some((vault, r)) = st.own_pocket(s.vault.address()) else { return Ok(None) };
        let Some(v) = self.vaults()?.into_iter().find(|v| v.vault == vault) else { return Ok(None) };
        // Anything of ours at this contract that is not decided yet.
        let busy = |c: &str| st.payments.iter().any(|p| p.status == Status::Pending
            && matches!(&p.action, Action::ProgramCall { contract, call, .. } if *contract == vault && call == c));
        if v.leaving.as_ref().is_some_and(|l| l.asked_here && l.left_ms == 0) && r.stage == Stage::Owner && !busy("finish") { return Ok(Some(Act::Finish { vault })); }
        let fed = st.payments.iter().any(|p| matches!(&p.action, Action::Send { to, amount, .. } if *to == r.recovery && *amount == savings::FEE_COINS)
            && match p.status { Status::Pending => true, Status::Final { time_ms, .. } => time_ms.saturating_add(DAY_MS.saturating_mul(7)) > now, _ => false });
        if v.recovery_empty && !fed && self.max_sendable()? > savings::FEE_COINS { return Ok(Some(Act::Feed { vault })); }
        if r.pocket.as_ref().is_some_and(|p| p.seen_ms.saturating_add(LIFE_SIGN_MS) <= now) && !busy("alive") { return Ok(Some(Act::Alive { vault })); }
        // Coins the owner has just taken out are meant for something.
        let out = st.history.iter().any(|t| t.contracts.contains(&vault) && t.received > t.sent && t.time_ms.saturating_add(DAY_MS) > now);
        if !out && r.takes_coins() && !busy("deposit") && !busy("spend") {
            if let Some(amount) = policy::to_pocket(self.max_sendable()?) { return Ok(Some(Act::PutIn { vault, amount })); }
        }
        Ok(None)
    }
}
