//! Offline cash in the open wallet: this device's file, what it asks of
//! the chain, and the steps of handing a note over.
use super::*;
use crate::offline::{JoinView, OfflineAccount, OfflineInfo, Seen, Step, PARAMS};
use crate::vault::{open_local, seal_local};
use bhram_core::hash::tagged_hash;
use bhram_core::{Address, Decode, Hash32, OwnerCommit};
use crate::model::ModuleCall;
use bhram_offline::module::{self, Call};
use bhram_offline::{ChipSigner, Lot};

/// Lots and flags looked at in one refresh; the next one goes on.
const MAX_LOTS: usize = 64;
const MAX_FLAGS: usize = 2_000;

/// A message to the other device, as text for a screen or a QR code.
pub type NoteText = Vec<u8>;

fn owner(a: &str) -> Result<OwnerCommit> {
    a.parse::<Address>().map(|a| a.commit()).map_err(|e| WalletError::BadAddress(e.to_string()))
}
fn off(e: bhram_offline::Error) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn bad(_: impl Sized) -> WalletError { WalletError::BadNode("an offline record that cannot be read".into()) }

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    fn phone_box(&self) -> Result<(Zeroizing<[u8; 32]>, Vec<u8>)> {
        let s = self.open_session()?;
        Ok((Zeroizing::new(tagged_hash("wallet-phone-file", &[s.secret.bytes()])),
            format!("bhram-phone/{}/{}", s.vault.network(), s.vault.address()).into_bytes()))
    }

    /// This device's offline side; made on first use.
    async fn phone(&mut self) -> Result<&mut Phone> {
        if self.phone.is_none() {
            let genesis = self.protocol.offline().ok_or_else(|| WalletError::NotAllowed("this network has no offline cash".into()))?;
            let (key, about) = self.phone_box()?;
            let p = match self.storage.load(Slot::Phone).await.map_err(storage)? {
                None => Phone::new(genesis)?,
                Some(b) => {
                    // Never overwritten: it may hold another wallet's money.
                    let plain = open_local(&key, &about, &b).ok_or_else(|| WalletError::NotAllowed(
                        "this device holds the offline cash of another wallet; open that wallet first".into()))?;
                    Phone::load(genesis, &plain, digest(&b))?
                }
            };
            self.phone = Some(p);
        }
        self.phone.as_mut().ok_or(WalletError::Internal("offline side"))
    }

    /// Write this device's file. If that is not certain, or another window
    /// was first, forget what is in memory: nothing signed may leave.
    async fn save_phone(&mut self) -> Result<()> {
        let (key, about) = self.phone_box()?;
        let Some(p) = self.phone.as_mut() else { return Ok(()) };
        let bytes = seal_local(&key, &about, &p.save()?)?;
        let expect = p.disk.map_or(Expect::Nothing, Expect::Digest);
        match self.storage.swap(Slot::Phone, expect, &bytes).await {
            Ok(Swap::Done) => { p.disk = Some(digest(&bytes)); Ok(()) }
            Ok(Swap::Conflict) => { self.phone = None; Err(WalletError::ChangedElsewhere) }
            Err(e) => { self.phone = None; Err(storage(e)) }
        }
    }

    /// The ledger call behind an offline action.
    pub(super) async fn offline_call(&mut self, a: &Action, now_ms: u64) -> Result<Option<ModuleCall>> {
        let me = owner(&self.info()?.address).unwrap_or(OwnerCommit::ZERO);
        let micro = |v: u64| bhram_core::Amount::from_micro(v).map_err(|_| WalletError::BadAmount("more than can ever exist"));
        let call = match a {
            Action::OfflineDeposit { amount } => Call::Deposit { owner: me, amount: micro(*amount)? },
            Action::OfflineWithdraw { amount } => Call::Withdraw { owner: me, amount: micro(*amount)? },
            Action::OfflineRegister { evidence } => {
                let evidence = evidence.as_deref().map(|e| hex::decode(e).ok().and_then(|b| Decode::from_bytes(&b).ok())
                    .ok_or_else(|| WalletError::NotAllowed("the security chip's answer cannot be read".into()))).transpose()?;
                let device = self.phone().await?.device();
                // The key must be on disk before the chain knows it.
                self.save_phone().await?;
                Call::Device { owner: me, device, evidence }
            }
            Action::OfflineMake { amount } => {
                let c = self.phone().await?.make(me, *amount, now_ms)?;
                self.save_phone().await?;
                c
            }
            Action::OfflineClaim { note } => {
                let c = self.phone().await?.claim(*note, me)?;
                self.save_phone().await?;
                c
            }
            _ => return Ok(None),
        };
        Ok(Some(call.into()))
    }

    async fn record<T: Decode>(&self, trust: &mut String, key: Hash32) -> Result<Option<T>> {
        self.chain.offline_record(trust, Id(key.0)).await?.map(|r| T::from_bytes(&r.value).map_err(bad)).transpose()
    }

    pub(super) async fn sync_offline(&mut self) -> Result<()> {
        // Devices that never used it do not get a file from looking.
        if self.protocol.offline().is_none()
            || (self.phone.is_none() && self.storage.load(Slot::Phone).await.map_err(storage)?.is_none()) { return Ok(()); }
        self.phone().await?;
        let now = self.clock.now_ms();
        let me = self.info()?.address;
        let mut trust = self.open_session()?.state.trust.clone();
        let Some(phone) = self.phone.as_mut() else { return Ok(()) };
        let mine = owner(&me)?;
        let ids = self.chain.offline_lots(&me).await?;
        let fresh: Vec<Id> = ids.into_iter().filter(|i| phone.lacks_proof(*i)).take(MAX_LOTS).collect();
        for id in fresh {
            let Some(r) = self.chain.offline_record(&mut trust, Id(module::lot_key(&Hash32(id.0)).0)).await? else { continue };
            let lot = Lot::from_bytes(&r.value).map_err(bad)?;
            if lot.owner == mine && lot.id.0 == id.0 { phone.learn_lot(&lot, &r.certificate); }
        }
        for id in phone.open_notes() {
            let was = phone.seen(id);
            let seen = match self.chain.offline_record(&mut trust, Id(module::state_key(&Hash32(id.0)).0)).await? {
                Some(r) => {
                    let s = module::state_from(&r.value).map_err(off)?;
                    let settled = s.leaves > 0 && s.settle_ms == 0 && s.value.is_zero() && s.pool.is_zero();
                    Seen { shown: s.leaves > 0, settle_ms: if s.settle_ms > 0 { s.settle_ms } else { was.settle_ms },
                        paid: was.paid || (settled && !s.closed), contested: s.contested, closed: s.closed }
                }
                // The record is deleted when everything is paid and done.
                None if was.settle_ms > 0 && now > was.settle_ms => Seen { paid: true, ..was },
                None => was,
            };
            phone.learn_state(id, &seen);
        }
        let mut complete = false;
        let mut looked = 0usize;
        while looked < MAX_FLAGS {
            let page = self.chain.offline_flags(phone.wants_flags_after()).await?;
            if page.is_empty() { complete = true; break; }
            let mut last = None;
            let mut who = Vec::new();
            for (key, name) in &page {
                let w = owner(name)?;
                // A node must not be able to blacken honest people.
                if module::flag_key(&w).0 != key.0 || self.chain.offline_record(&mut trust, *key).await?.is_none() {
                    return Err(WalletError::BadNode("it calls someone a copier without proof".into()));
                }
                who.push(w);
                last = Some(*key);
            }
            if last <= phone.wants_flags_after() { return Err(WalletError::BadNode("a list of copiers out of order".into())); }
            phone.learn_flags(&who, last);
            looked = looked.saturating_add(page.len());
        }
        if let Some(set) = self.chain.validators_now(&mut trust).await?.filter(|_| complete) { phone.synced(&set, now); }
        self.open_session()?;
        self.session_mut()?.state.trust = trust;
        self.save_phone().await
    }

    /// The offline account as the chain has it, for deciding what to offer.
    pub async fn offline_account(&mut self) -> Result<OfflineAccount> {
        let device = self.phone().await?.device();
        let me = owner(&self.info()?.address)?;
        let mut trust = self.open_session()?.state.trust.clone();
        let (_, now) = self.chain.tip(&mut trust).await?;
        let raw = self.chain.offline_record(&mut trust, Id(module::account_key(&me).0)).await?;
        let account = raw.map(|r| module::account_from(&r.value).map_err(off)).transpose()?;
        let d: Option<module::Device> = self.record(&mut trust, module::device_key(&device)).await?;
        let flagged = self.chain.offline_record(&mut trust, Id(module::flag_key(&me).0)).await?.is_some();
        Ok(OfflineAccount { opened: account.is_some(), free: account.as_ref().map_or(0, |a| a.free.micro()),
            can_make_from_ms: account.as_ref().map_or(0, |a| a.opened_ms.saturating_add(PARAMS.wallet_age_ms)),
            device_registered: d.as_ref().is_some_and(|d| d.owner == me),
            chip: d.is_some_and(|d| d.chip.is_some() && now.saturating_sub(d.attested_ms) <= PARAMS.attest_ms), chain_ms: now, flagged })
    }

    /// Refuses what the chain would refuse today. Once signed it would stay
    /// pending, and happen by itself on the day the chain allows it.
    pub(super) async fn offline_allowed(&mut self, a: &Action) -> Result<()> {
        let no = |m: String| Err(WalletError::NotAllowed(m));
        let tier = |chip| PARAMS.tier(if chip { bhram_offline::Tier::Chip } else { bhram_offline::Tier::Plain });
        let (Action::OfflineMake { amount } | Action::OfflineWithdraw { amount }) = a else { return Ok(()) };
        let o = self.offline_account().await?;
        let t = tier(o.chip);
        let uses = |a: &Action| match a {
            Action::OfflineMake { amount } => amount.saturating_mul(t.bond_ratio),
            Action::OfflineWithdraw { amount } => *amount,
            _ => 0,
        };
        if !o.opened { return no("make an offline deposit first".into()); }
        if matches!(a, Action::OfflineMake { .. }) {
            if o.flagged { return no("this wallet was proven to have copied an offline note".into()); }
            if !o.device_registered { return no("register this device for offline payments first".into()); }
            if o.chain_ms < o.can_make_from_ms {
                let hours = o.can_make_from_ms.saturating_sub(o.chain_ms).div_ceil(3_600_000);
                return no(format!("a new offline account waits seven days before its first note; {hours} hours are left"));
            }
            if *amount > 0 && !(PARAMS.min_note..=t.limit).contains(amount) {
                return no(format!("on this device an offline note can be {} to {}", crate::amount::format(PARAMS.min_note), crate::amount::format(t.limit)));
            }
        }
        // What is on its way uses the deposit too.
        let waiting = self.open_session()?.state.payments.iter().filter(|p| p.status == Status::Pending)
            .fold(0u64, |n, p| n.saturating_add(uses(&p.action)));
        let (free, needed) = (o.free.saturating_sub(waiting), uses(a));
        if needed > free {
            return no(format!("this needs {} of the offline deposit; {} is free", crate::amount::format(needed), crate::amount::format(free)));
        }
        Ok(())
    }

    // Without internet from here on.

    pub async fn offline_info(&mut self) -> Result<OfflineInfo> {
        let now = self.clock.now_ms();
        // From here on this device can get ready to be paid, and the key
        // it shows is kept.
        if self.phone().await?.disk.is_none() { self.save_phone().await?; }
        Ok(self.phone().await?.info(now))
    }
    /// The phone's security chip, if the app can reach one.
    pub async fn set_chip(&mut self, chip: Option<Box<dyn ChipSigner>>) -> Result<()> {
        self.phone().await?.set_chip(chip);
        Ok(())
    }
    /// Receiver: ask for exactly this amount.
    pub async fn offline_invite(&mut self, amount: u64) -> Result<NoteText> {
        let now = self.clock.now_ms();
        self.phone().await?.invite(amount, now)
    }
    /// Giver: answer an invitation. Send both messages, in order.
    pub async fn offline_join(&mut self, invite: &[u8]) -> Result<(JoinView, Vec<NoteText>)> {
        let now = self.clock.now_ms();
        self.phone().await?.join(invite, now)
    }
    /// Either side: a message arrived. Some steps come with a reply to
    /// send. A reply is only returned after this device's file is saved.
    pub async fn offline_receive(&mut self, bytes: &[u8]) -> Result<(Step, Option<NoteText>)> {
        let now = self.clock.now_ms();
        let (step, reply, save) = self.phone().await?.receive(bytes, now)?;
        if save { self.save_phone().await?; }
        Ok((step, reply))
    }
    /// Receiver: take the offered note, or not.
    pub async fn offline_answer(&mut self, yes: bool) -> Result<NoteText> { self.phone().await?.answer(yes) }
    /// Giver: hand it over. This cannot be undone.
    pub async fn offline_give(&mut self) -> Result<NoteText> {
        let now = self.clock.now_ms();
        let m = self.phone().await?.give(now)?;
        self.save_phone().await?;
        Ok(m)
    }
    /// For the app's radios while a payment is going on: frame key, key and
    /// token for measuring the distance, and what a measurement means.
    pub fn offline_frame_key(&self) -> Option<[u8; 32]> { self.phone.as_ref()?.frame_key() }
    pub fn offline_ranging_key(&self) -> Option<[u8; 16]> { self.phone.as_ref()?.ranging_key() }
    pub fn offline_token(&mut self, token: Vec<u8>) -> Result<NoteText> {
        self.phone.as_mut().ok_or(WalletError::Internal("no offline payment"))?.token(token)
    }
    pub fn offline_how_far(&self, report: Option<bhram_offline::proximity::Ranging>) -> bhram_offline::proximity::Distance {
        let now = self.clock.now_ms();
        self.phone.as_ref().map_or(bhram_offline::proximity::Distance::NotChecked, |p| p.how_far(report, now))
    }
    /// The question whether another phone near here holds the same note:
    /// what the receiver asks, what any phone answers, what an answer
    /// means. It only ever warns; silence proves nothing.
    pub fn offline_nearby_question(&self) -> Option<Vec<u8>> { self.phone.as_ref()?.nearby_question() }
    pub fn offline_nearby_reply(&self, question: &[u8]) -> Result<Option<Vec<u8>>> { self.phone.as_ref().map_or(Ok(None), |p| p.nearby_reply(question)) }
    pub fn offline_nearby_is_copy(&self, answer: &[u8]) -> bool { self.phone.as_ref().is_some_and(|p| p.nearby_is_copy(answer)) }
    pub fn offline_stop(&mut self) { if let Some(p) = &mut self.phone { p.hang_up(); } }
}
