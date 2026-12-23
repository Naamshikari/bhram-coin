//! Zones: moving in, paying inside, moving out and across, going past the
//! witnesses, making a late zone's step, and opening one. The rules are in
//! docs/ZONES2.md.
//!
//! What the node says about a zone is believed only if it hashes to the
//! root in the zone's record, and that record is proven in a certified
//! block. It could hide a note, never invent or change one.
use super::*;
use crate::joint;
use bhram_core::hash::tagged_hash;
use bhram_core::{Address, Amount, Decode, Encode, Hash32, ModuleProof, Note, NoteId, OwnerCommit, Payload, Tx};
use bhram_zones::{draft, network_of, Ask, Exit, Go, Open, Step, StepData, Tree, ASK, ENTER, ITEM_FEE, MIN_ENTRY, OPEN, STEP};

/// Longer than a plain payment: seven people have to sign.
const OPEN_BLOCKS: u64 = 2_400;

/// This wallet's coins in a zone, as last proven.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ZoneHeld {
    pub height: u64,
    /// Note and value; those of unfinished payments included.
    pub notes: BTreeMap<Id, u64>,
}

/// A zone on a screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ZoneRow {
    pub id: Id,
    #[serde(with = "crate::amount::micro")] pub reserve: u64,
    /// Of this wallet, free to use.
    #[serde(with = "crate::amount::micro")] pub mine: u64,
    pub waiting: u64,
    pub witnesses: u32,
    /// Anybody may finish what waits: `zone_finish`.
    pub late: bool,
    /// The node keeps its coins, so this wallet can pay there.
    pub kept: bool,
}

/// An opening of a zone on its way round the witnesses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ZoneOpening {
    pub id: Id,
    #[serde(with = "crate::amount::micro")] pub reserve: u64,
    /// Validator address, signed, this wallet's.
    pub witnesses: Vec<(String, bool, bool)>,
    pub complete: bool,
    /// The last block that can hold it.
    pub valid_until: u64,
}

pub(super) struct ZoneDraft { action: Action, tx: Tx, input_total: u64, change: u64, base: u64, at: u64 }

fn no<T>(w: &str) -> Result<T> { Err(WalletError::NotAllowed(w.into())) }
fn core(e: bhram_core::CoreError) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn ledger(e: bhram_ledger::Error) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn owner(a: &str) -> Result<OwnerCommit> {
    a.parse::<Address>().map(|a| a.commit()).map_err(|_| WalletError::BadAddress("check it for a missing or wrong letter".into()))
}
fn micro(v: u64) -> Result<Amount> { Amount::from_micro(v).map_err(|_| WalletError::BadAmount("too large")) }

impl Action {
    /// The zone whose coins this spends. Such a payment is no transaction
    /// of the main network by itself.
    pub fn inside_zone(&self) -> Option<Id> {
        match self { Self::ZonePay { zone, .. } | Self::ZoneOut { zone, .. } => Some(*zone), _ => None }
    }
    /// What a person must have read before confirming it, in these words.
    pub fn tells(&self) -> &'static [&'static str] {
        match self {
            Self::ZoneIn { .. } => &[
                "Your coins are as safe as on the main network. The zone's witnesses cannot take them.",
                "They can keep you waiting, for up to two epochs. After that you can finish it yourself.",
                "Payments in a zone are public.",
                "0.001 BHRAM of it pays for the zone's next step.",
            ],
            Self::ZonePay { .. } => &["Final when the main network has the zone's next step. Payments in a zone are public."],
            Self::ZoneOut { into: None, .. } => &["Final when the main network has the zone's next step. The coins are yours there in the same block."],
            Self::ZoneOut { into: Some(_), .. } => &[
                "The coins leave with this zone's next step and arrive with the next step of the other.",
                "0.001 BHRAM of it pays for that step.",
            ],
            Self::ZoneAsk { .. } => &[
                "This puts your payment into the zone's queue on the main network, where the witnesses must take it in turn.",
                "If they do not within two epochs, you can finish it yourself.",
            ],
            Self::ZoneOpen { .. } => &[
                "Nothing is sent before every witness has signed.",
                "The coins belong to you inside the zone. The witnesses cannot take them.",
            ],
            _ => &[],
        }
    }
}

impl State {
    /// Free coins of this wallet in a zone.
    fn zone_free(&self, zone: Id) -> BTreeMap<Id, u64> {
        let used = self.reserved();
        self.zones.get(&zone).map(|z| z.notes.iter().filter(|(n, _)| !used.contains(n)).map(|(n, v)| (*n, *v)).collect()).unwrap_or_default()
    }
    pub(crate) fn merge_zones(&mut self, other: BTreeMap<Id, ZoneHeld>) {
        for (id, z) in other {
            let mine = self.zones.entry(id).or_default();
            if z.height > mine.height { *mine = z; }
        }
    }
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// The ledger call behind an action on the main network's side.
    pub(super) fn zone_call(&self, a: &Action) -> Result<Option<ModuleCall>> {
        let me = self.info()?.address;
        let (kind, body, deposit) = match a {
            Action::ZoneIn { zone, amount, to } => {
                let to = owner(to.as_deref().unwrap_or(&me))?;
                (ENTER, bhram_zones::Enter { zone: Hash32(zone.0), to, amount: micro(*amount)? }.to_bytes(), *amount)
            }
            Action::ZoneAsk { payment } => {
                let p = self.payment(*payment)?;
                let zone = p.action.inside_zone().ok_or(WalletError::UnknownPayment)?;
                (ASK, Ask { zone: Hash32(zone.0), tx: stored(&p.raw)? }.to_bytes(), ITEM_FEE)
            }
            Action::ZoneOpen { witnesses, amount } => {
                let mut w = witnesses.iter().map(|a| owner(a)).collect::<Result<Vec<_>>>()?;
                w.sort();
                (OPEN, Open { owner: owner(&me)?, reserve: micro(*amount)?, witnesses: w }.to_bytes(), *amount)
            }
            _ => return Ok(None),
        };
        Ok(Some(ModuleCall { kind, body, deposit, release: 0, pays_fee: false }))
    }
    /// Refuses what the chain would refuse, and says what goes in.
    pub(super) async fn zone_terms(&mut self, a: &Action) -> Result<Option<u64>> {
        let small = "at least 0.1 BHRAM";
        Ok(match a {
            Action::ZoneIn { zone, amount, to } => {
                if *amount < MIN_ENTRY { return Err(WalletError::BadAmount(small)); }
                if let Some(t) = to { owner(t)?; }
                // Whoever moves in has to be able to get out by himself.
                self.zone_use(*zone).await?;
                Some(*amount)
            }
            Action::ZoneAsk { payment } => {
                let p = self.payment(*payment)?;
                if p.action.inside_zone().is_none() || p.status != Status::Pending { return no("this is no unfinished payment of a zone"); }
                Some(ITEM_FEE)
            }
            Action::ZoneOpen { witnesses, amount } => {
                if *amount < MIN_ENTRY { return Err(WalletError::BadAmount(small)); }
                let mut w = witnesses.clone();
                w.sort();
                w.dedup();
                if w.len() != witnesses.len() || !(bhram_zones::MIN_WITNESSES..=bhram_zones::MAX_WITNESSES).contains(&w.len()) {
                    return no("a zone needs 7 to 15 different validators as witnesses");
                }
                Some(*amount)
            }
            _ => None,
        })
    }
    pub(super) fn open_joint(&self, a: &Action, base: u64) -> Result<Option<(Joint, u64)>> {
        if !matches!(a, Action::ZoneOpen { .. }) { return Ok(None); }
        // The height alone ends it, so no time may end it before.
        let joint = Joint { payer: self.info()?.address, until_ms: u64::MAX, waits: true };
        Ok(Some((joint, base.saturating_add(OPEN_BLOCKS))))
    }

    /// Follow a zone with this wallet; the node keeps its coins from now on.
    pub async fn zone_use(&mut self, zone: Id) -> Result<()> {
        if self.open_session()?.state.zones.contains_key(&zone) { return Ok(()); }
        self.chain.zone_keep(zone).await?;
        self.session_mut()?.state.zones.insert(zone, ZoneHeld::default());
        self.save().await
    }
    pub async fn zones(&self) -> Result<Vec<ZoneRow>> {
        let st = &self.open_session()?.state;
        let mut all = self.chain.zones().await?;
        for z in &mut all { z.mine = st.zone_free(z.id).values().fold(0, |a, v| a.saturating_add(*v)); }
        Ok(all)
    }

    async fn zone_read(&mut self, zone: Id, ids: &[Id]) -> Result<Option<(u64, Tree)>> {
        let me = self.info()?.address;
        let mut trust = self.open_session()?.state.trust.clone();
        let got = self.chain.zone_tree(&mut trust, zone, &me, ids).await?;
        self.session_mut()?.state.trust = trust;
        Ok(got)
    }
    /// Coins and unfinished payments of every zone this wallet uses.
    pub(super) async fn sync_zones(&mut self) -> Result<()> {
        let me = owner(&self.info()?.address)?;
        let zones: Vec<Id> = self.open_session()?.state.zones.keys().copied().collect();
        for zone in zones {
            let mine = |p: &&Payment| p.status == Status::Pending && p.action.inside_zone() == Some(zone);
            let open: Vec<(Id, Vec<Id>, u64)> = self.open_session()?.state.payments.iter().filter(mine)
                .map(|p| (p.id, p.inputs.clone(), p.valid_until)).collect();
            let ids: Vec<Id> = open.iter().flat_map(|o| o.1.clone()).collect();
            // A zone that everybody left has no record any more.
            let (height, tree) = match self.zone_read(zone, &ids).await? { Some((h, t)) => (Some(h), t), None => (None, Tree::new()) };
            let mut done = Vec::new();
            for (id, inputs, until) in open {
                let there = |i: &Id| tree.get(&NoteId(i.0)).map(|n| n.is_some());
                let here = inputs.iter().map(there).collect::<core::result::Result<Vec<_>, _>>()
                    .map_err(|_| WalletError::BadNode("it hides coins of a zone".into()))?;
                if here.iter().all(|h| *h) {
                    // Still unspent after its last block: it can never happen.
                    if height.is_some_and(|h| until > 0 && h >= until) { done.push((id, Status::Refused { by: None })); }
                } else if let Some((height, time_ms)) = self.chain.zone_paid(id).await? {
                    done.push((id, Status::Final { height, time_ms }));
                } else {
                    // Its coins are gone and it was not this: another device
                    // of this wallet was faster.
                    done.push((id, Status::Refused { by: None }));
                }
            }
            let notes = tree.notes().into_iter().filter(|n| n.owner == me && n.lock.is_none()).map(|n| (Id(n.id.0), n.value.micro())).collect();
            let st = &mut self.session_mut()?.state;
            for (id, s) in done {
                for p in st.payments.iter_mut().filter(|p| p.id == id && p.status == Status::Pending) { p.status = s; p.node_said = None; }
            }
            st.zones.insert(zone, ZoneHeld { height: height.unwrap_or(0), notes });
        }
        self.save().await
    }

    /// A payment inside a zone: what it costs, nothing signed.
    pub(super) async fn zone_prepare(&mut self, action: Action) -> Result<Preview> {
        let zone = action.inside_zone().ok_or(WalletError::Internal("no zone"))?;
        let (now, base, me) = (self.clock.now_ms(), self.current_height().await?, self.info()?.address);
        let go = match &action {
            Action::ZonePay { to, amount, .. } => Go::Pay { to: owner(to)?, amount: micro(*amount)? },
            Action::ZoneOut { to, amount, into, .. } => {
                if into.is_some() && *amount < MIN_ENTRY { return Err(WalletError::BadAmount("at least 0.1 BHRAM into another zone")); }
                if *into == Some(zone) { return no("that is the same zone"); }
                Go::Leave(Exit { to: owner(to.as_deref().unwrap_or(&me))?, amount: micro(*amount)?, zone: into.map(|z| Hash32(z.0)) })
            }
            _ => return Err(WalletError::Internal("no zone payment")),
        };
        let amount = action.amount();
        if amount == 0 { return Err(WalletError::BadAmount("must be more than zero")); }
        if self.open_session()?.state.is_taken() { return no("this wallet was taken over with its backup key"); }
        self.sync_zones().await?;
        let st = &self.open_session()?.state;
        let mine = owner(&me)?;
        let notes: Vec<Note> = st.zone_free(zone).into_iter()
            .map(|(id, v)| Ok(Note { id: NoteId(id.0), value: micro(v)?, owner: mine, lock: None })).collect::<Result<_>>()?;
        let fee = bhram_core::params::MIN_FEE_MICRO;
        let main = self.protocol.main_network();
        let tx = draft(&notes, &main, &Hash32(zone.0), mine, &go, micro(fee)?, base.saturating_add(LIFE_BLOCKS)).map_err(ledger)?;
        let used = |n: &&Note| tx.inputs.iter().any(|i| i.note == n.id);
        let input_total = notes.iter().filter(used).try_fold(0u64, |a, n| a.checked_add(n.value.micro())).ok_or(WalletError::Internal("sum"))?;
        let total = amount.checked_add(fee).ok_or(WalletError::Internal("total"))?;
        let change = input_total.checked_sub(total).ok_or(WalletError::Internal("change"))?;
        let same_as_pending = st.payments.iter().rev().find(|p| p.status == Status::Pending && p.action == action).map(|p| p.id);
        let name = hex::encode(random::<16>()?);
        let preview = Preview { draft: name.clone(), amount, fee, total, receives: 0, change, notes_used: tx.inputs.len(), same_as_pending,
            action: action.clone(), call: None };
        self.zone_drafts.retain(|_, d| now.saturating_sub(d.at) < DRAFT_LIFE_MS);
        if self.zone_drafts.len() >= MAX_DRAFTS { self.zone_drafts.clear(); }
        self.zone_drafts.insert(name, ZoneDraft { action, tx, input_total, change, base, at: now });
        Ok(preview)
    }
    /// Sign, save, send, in that order, as `confirm` does.
    pub(super) async fn zone_confirm(&mut self, name: &str, d: ZoneDraft) -> Result<Payment> {
        let now = self.clock.now_ms();
        if now.saturating_sub(d.at) >= DRAFT_LIFE_MS { return Err(WalletError::StaleDraft("it is too old; make a new one")); }
        let zone = d.action.inside_zone().ok_or(WalletError::Internal("no zone"))?;
        let inputs: Vec<Id> = d.tx.inputs.iter().map(|i| Id(i.note.0)).collect();
        let s = self.open_session()?;
        if s.state.payments.len() >= MAX_LOCAL_PAYMENTS { return no("the payment list is full"); }
        let free = s.state.zone_free(zone);
        if inputs.iter().any(|i| !free.contains_key(i)) { return Err(WalletError::NoteUsed); }
        let mut tx = d.tx;
        self.protocol.sign_inside(&s.keys, &mut tx)?;
        let id = Id(tx.hash().0);
        let p = Payment { id, draft: name.into(), action: d.action, inputs, input_total: d.input_total, change: d.change, fee: tx.fee.micro(),
            raw: hex::encode(tx.to_bytes()), created_ms: now, base_height: d.base, valid_until: tx.valid_until, private: false, joint: None,
            status: Status::Pending, sends: 0, last_send_ms: 0, node_said: None };
        self.session_mut()?.state.payments.push(p);
        if let Err(e) = self.save().await {
            // Not on disk, so it must not be sent.
            if let Some(s) = self.session.as_mut() { s.state.payments.retain(|p| p.draft != name); }
            return Err(e);
        }
        self.send(id).await?;
        self.payment(id)
    }

    /// Make the next step of a zone whose witnesses are late, with this
    /// wallet's signature. It costs nothing: what waits pays for it.
    pub async fn zone_finish(&mut self, zone: Id) -> Result<Id> {
        let me = self.info()?.address;
        let raw = self.chain.zone_step(zone, &me).await?;
        let odd = |w: &str| WalletError::BadNode(format!("its step for the zone is wrong: {w}"));
        let mut tx = Tx::from_bytes(&raw).map_err(|_| odd("unreadable"))?;
        let mine = owner(&me)?;
        // This signature may do nothing but this step.
        let Payload::Module { kind: STEP, body } = &tx.payload else { return Err(odd("it is something else")) };
        let s = Step::from_bytes(body).map_err(|_| odd("unreadable"))?;
        if tx.network != self.protocol.main_network() || s.zone.0 != zone.0 || s.author != mine || !tx.inputs.is_empty() || !tx.signers.is_empty()
            || tx.outputs.iter().any(|o| o.owner != mine || o.lock.is_some()) || tx.proof.commitment() != Some(s.data) {
            return Err(odd("it says something else"));
        }
        let ModuleProof::Raw(data) = &tx.proof else { return Err(odd("no data")) };
        StepData::from_bytes(data).map_err(|_| odd("unreadable data"))?;
        self.protocol.sign_step(&self.open_session()?.keys, &mut tx)?;
        match self.chain.submit(&tx.to_bytes()).await {
            Submitted::Taken => Ok(Id(tx.hash().0)),
            Submitted::Rejected { message, .. } => Err(WalletError::NotAllowed(message)),
            Submitted::NoAnswer => Err(WalletError::Offline),
        }
    }
}

impl<S: Storage, C: Chain, K: Clock> Wallet<S, C, crate::bhram::Bhram, K> {
    /// This wallet's validator, as others name it when they open a zone.
    pub fn zone_witness(&self) -> Result<String> { Ok(Address(self.open_session()?.keys.validator.commit()).to_string()) }

    /// Look at an opening before signing it.
    pub fn zone_opening(&self, text: &str) -> Result<ZoneOpening> { self.opening(&joint::from_text(text)?) }
    fn opening(&self, tx: &Tx) -> Result<ZoneOpening> {
        let main = self.protocol.main_network();
        if tx.network != main { return Err(WalletError::WrongNetwork(tx.network.to_string())); }
        tx.check(&main).map_err(core)?;
        let Payload::Module { kind: OPEN, body } = &tx.payload else { return no("this opens no zone") };
        let o = Open::from_bytes(body).map_err(core)?;
        let s = self.open_session()?;
        let (mine, me, signed) = (s.keys.validator.commit(), owner(s.vault.address())?, tx.signer_commits());
        if tx.valid_until == 0 { return no("this opening never ends; do not sign it"); }
        if o.owner != me && (signed.contains(&me) || tx.inputs.iter().any(|i| s.state.notes.contains_key(&Id(i.note.0)))) {
            return no("it would take money out of this wallet");
        }
        if signed.iter().any(|k| *k != o.owner && !o.witnesses.contains(k)) || !signed.contains(&o.owner) {
            return no("the signatures do not belong to it");
        }
        let witnesses: Vec<_> = o.witnesses.iter().map(|w| (Address(*w).to_string(), signed.contains(w), *w == mine)).collect();
        Ok(ZoneOpening { id: Id(tx.hash().0), reserve: o.reserve.micro(), complete: witnesses.iter().all(|w| w.1), witnesses, valid_until: tx.valid_until })
    }
    /// The text for the next witness.
    pub fn zone_open_text(&self, payment: Id) -> Result<String> { Ok(joint::to_text(&stored(&self.payment(payment)?.raw)?)) }
    /// Sign as a witness. A witness can lose nothing by it: he is only
    /// asked to serve. The last signature sends it.
    pub async fn zone_open_sign(&mut self, text: &str) -> Result<(String, bool)> {
        let mut tx = joint::from_text(text)?;
        let v = self.opening(&tx)?;
        if v.witnesses.iter().any(|w| w.2 && !w.1) {
            tx.sign(&self.open_session()?.keys.validator).map_err(core)?;
        } else if !v.complete {
            return no("this wallet's validator is not asked, or has signed already");
        }
        let v = self.opening(&tx)?;
        let text = joint::to_text(&tx);
        if v.complete { self.zone_open_send(v.id, &tx).await?; }
        Ok((text, v.complete))
    }
    async fn zone_open_send(&mut self, id: Id, tx: &Tx) -> Result<()> {
        let raw = hex::encode(tx.to_bytes());
        let known = self.payment(id).is_ok();
        if known {
            for p in self.session_mut()?.state.payments.iter_mut().filter(|p| p.id == id && p.status == Status::Pending) {
                p.raw.clone_from(&raw);
                if let Some(j) = &mut p.joint { j.waits = false; }
            }
            self.save().await?;
            return self.send(id).await;
        }
        match self.chain.submit(&tx.to_bytes()).await {
            Submitted::Taken => Ok(()),
            Submitted::Rejected { message, .. } => Err(WalletError::NotAllowed(message)),
            Submitted::NoAnswer => Err(WalletError::Offline),
        }
    }
}

fn stored(raw: &str) -> Result<Tx> {
    hex::decode(raw).ok().and_then(|b| Tx::from_bytes(&b).ok()).ok_or(WalletError::Internal("stored bytes"))
}
/// A zone's short name on a screen.
pub fn zone_name(id: &Id) -> String {
    let h = hex::encode(tagged_hash("zone-name", &[&id.0]));
    let part = |a: usize, b: usize| h.get(a..b).unwrap_or_default().to_uppercase();
    format!("{}-{}", part(0, 4), part(4, 8))
}
#[cfg(test)]
mod tests {
    #[test]
    fn a_zone_payment_is_for_its_zone_alone() {
        use bhram_core::{GenesisHash, Hash32};
        let n = |g, z| super::network_of(&GenesisHash([g; 32]), &Hash32([z; 32]));
        assert_ne!(n(1, 1), n(1, 2));
        assert_ne!(n(1, 1), n(2, 1));
        assert_ne!(n(1, 1), GenesisHash([1; 32]));
    }
}
