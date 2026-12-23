//! One transaction signed by wallets on different devices, for contracts
//! that ask two people, or two keys of one, at once.
//!
//! The first wallet prepares and confirms a call with `with` set. That
//! signs and saves it but sends nothing. `joint_text` is handed over. The
//! next wallet looks at `joint_view`, signs, and whoever has the last
//! signature sends. The first wallet pays; the network lets nothing leave
//! any other wallet that signs.
use super::*;
use crate::programs::{self, AssetChange, CallPreview, Named};
use crate::says;
use crate::joint;
use bhram_core::{Address, Decode, Encode, OwnerCommit, Payload, Tx};
use bhram_programs::{Run, Step, NATIVE, RUN};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JointSigner {
    /// As the contract knows it.
    pub address: String,
    pub signed: bool,
    /// This wallet signs for it.
    pub mine: bool,
}

/// What a joint transaction does, worked out from its bytes, the proven
/// code and the proven contract. Nothing is taken from the sender's word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JointView {
    pub id: Id,
    /// None: it starts a contract.
    pub contract: Option<Id>,
    pub package: Id,
    pub name: String,
    pub call: String,
    /// Every value it is called with, in plain letters.
    pub values: Vec<Named>,
    /// The contract before the call.
    pub terms: Vec<Named>,
    pub state: Vec<Named>,
    pub holds: Vec<Named>,
    pub promises: Vec<String>,
    pub can_change: bool,
    /// Set if the contract is a vault.
    pub vault: Option<crate::savings::Record>,
    /// What this wallet gets at least. It can give nothing: only the payer
    /// can, and the network checks that.
    pub gets: Vec<AssetChange>,
    pub payer: String,
    #[serde(with = "crate::amount::micro")] pub fee: u64,
    pub signers: Vec<JointSigner>,
    /// Nobody is missing any more; it can be sent.
    pub complete: bool,
    pub until_ms: u64,
    pub expired: bool,
    /// Why the network would refuse it at this moment, says the node.
    pub refused_now: Option<String>,
    /// PRINT ALL OF IT before asking for a yes, and nothing of your own.
    pub says: crate::says::Says,
}

fn odd(w: &str) -> WalletError { WalletError::NotAllowed(format!("this joint transaction is not acceptable: {w}")) }
fn name(c: &OwnerCommit) -> String { Address(*c).to_string() }

/// The parts of the only shape that is accepted: one call, signed for one
/// network, that ends at a given time.
struct Read { tx: Tx, run: Run, contract: Option<Id>, package: Id, action: u8, lend: Vec<OwnerCommit>, args: Vec<u8> }
fn read(text: &str, genesis: &bhram_core::GenesisHash) -> Result<Read> {
    let tx = joint::from_text(text)?;
    if tx.network != *genesis { return Err(WalletError::WrongNetwork(tx.network.to_string())); }
    let core = |e: bhram_core::CoreError| odd(&e.to_string());
    tx.check(genesis).map_err(core)?;
    let Payload::Module { kind: RUN, body } = &tx.payload else { return Err(odd("it calls no contract")) };
    let run = Run::from_bytes(body).map_err(core)?;
    if run.to_bytes() != *body { return Err(odd("it can be read in two ways")); }
    let [step] = run.steps.as_slice() else { return Err(odd("it does more than one thing")) };
    let (contract, package, action, lend, args) = match step {
        Step::Create { package, assets, lend, args } if assets.is_empty() => (None, Id(package.0), 0, lend.clone(), args.clone()),
        Step::Call { instance, package, action, lend, args, .. } => (Some(Id(instance.0)), Id(package.0), *action, lend.clone(), args.clone()),
        _ => return Err(odd("it does something else")),
    };
    Ok(Read { tx, run, contract, package, action, lend, args })
}

impl<S: Storage, C: Chain, K: Clock> Wallet<S, C, crate::bhram::Bhram, K> {
    /// The text for the other wallet. `payment`: a confirmed one with
    /// `joint`. Show it as it is, or as QR codes of `joint::to_parts`.
    pub fn joint_text(&self, payment: Id) -> Result<String> {
        let p = self.payment(payment)?;
        if p.joint.is_none() { return Err(WalletError::NotAllowed("no other wallet signs this payment".into())); }
        Ok(joint::to_text(&stored(&p.raw)?))
    }

    /// Show this before signing, all of it.
    pub async fn joint_view(&self, text: &str) -> Result<JointView> {
        let r = read(text, self.protocol.genesis())?;
        self.joint_look(&r).await
    }
    async fn joint_look(&self, r: &Read) -> Result<JointView> {
        let s = self.open_session()?;
        let mut trust = s.state.trust.clone();
        let (_, chain_ms) = self.chain.tip(&mut trust).await?;
        let end = r.tx.valid_until_ms;
        if end == 0 || end > chain_ms.saturating_add(bhram_core::params::MAX_TX_LIFE_MS) { return Err(odd("it does not end within a day")); }
        let mine = s.state.signs_for(s.vault.address());
        let payer = name(&r.run.owner);
        let signed: Vec<String> = r.tx.signer_commits().iter().map(name).collect();

        let mut signers = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        for a in std::iter::once(&r.run.owner).chain(&r.lend).map(name) {
            if signers.iter().any(|s: &JointSigner| s.address == a) { continue; }
            let key = self.holder(&mut trust, &a).await?;
            signers.push(JointSigner { signed: signed.contains(&key), mine: mine.contains(&a), address: a });
            if !keys.contains(&key) { keys.push(key); }
        }
        if signed.iter().any(|k| !keys.contains(k)) { return Err(odd("somebody signed it who has no part in it")); }
        if !signers.first().is_some_and(|s| s.signed) { return Err(odd("whoever pays for it has not signed it")); }
        // The network counts what each signer loses and allows only what is
        // in these limits. This says it before anybody signs.
        let me = s.vault.address();
        let i_pay = mine.contains(&payer);
        let limits = r.run.guarantees.iter().filter(|g| mine.contains(&name(&g.account)));
        if !i_pay && (limits.clone().any(|g| !g.gives.is_empty())
            || r.tx.inputs.iter().any(|i| s.state.notes.contains_key(&Id(i.note.0))) || r.run.notes.iter().any(|n| s.state.assets.contains_key(&Id(n.0)))) {
            return Err(odd("it would take money out of this wallet"));
        }
        let mut gets = Vec::new();
        for l in limits.flat_map(|g| &g.gets) {
            let asset = (l.asset != NATIVE).then_some(Id(l.asset.0));
            let n = match asset {
                None => None,
                Some(a) => self.chain.program_record(&mut trust, programs::asset_key(a)).await?.and_then(|r| programs::asset_name(&r)),
            };
            gets.push(AssetChange { symbol: n.as_ref().map(|n| n.symbol.clone()).unwrap_or(if asset.is_none() { "BHRAM".into() } else { String::new() }),
                decimals: n.map_or(if asset.is_none() { 6 } else { 0 }, |n| n.decimals), asset, gives: false, units: l.units });
        }

        let (code, c) = match r.contract {
            None => (self.code(&mut trust, r.package).await?, None),
            Some(i) => {
                let (code, c) = self.contract_at(&mut trust, i).await?;
                if code.id != r.package { return Err(odd("the contract runs other code by now")); }
                (code, Some(c))
            }
        };
        let f = match r.contract { None => &code.package.create, Some(_) => code.package.actions.get(usize::from(r.action)).ok_or_else(|| odd("the contract has no such action"))? };
        let v = c.as_ref().zip(r.contract).map(|(c, i)| code.contract(i, c)).transpose()?;
        let vault = match &c { Some(c) if crate::savings::code()?.id == code.id => Some(crate::savings::read(c)?), _ => None };
        let refused_now = match self.chain.try_call(&r.tx.to_bytes(), &keys).await {
            Ok(_) => None,
            Err(WalletError::Node { message, .. }) => Some(message),
            Err(e) => return Err(e),
        };
        let values = code.named(&f.params, &r.args).map_err(|_| odd("its values do not fit the action"))?;
        // Being named in a contract is not having used it.
        let known = r.contract.is_none_or(|i| s.state.history.iter().any(|t| t.contracts.contains(&i)) || s.state.vaults.contains_key(&i));
        let asked = CallPreview { contract: r.contract, package: r.package, name: code.package.name.clone(), action: f.name.clone(), values: values.clone(), assets: Vec::new(),
            changes: gets.clone(), signs_inside: true, promises: code.package.claims.clone(), can_change: code.package.upgrade.is_some(), with: Vec::new(), until_ms: None };
        let says = says::joint(&says::Joint { call: &asked, vault: vault.as_ref(), payer: &payer, until_ms: r.run.before_ms.min(end), known })?;
        let (terms, state, holds) = v.map(|v| (v.terms, v.state, v.holds)).unwrap_or_default();
        Ok(JointView { id: Id(r.tx.hash().0), contract: r.contract, package: r.package, name: code.package.name.clone(), call: f.name.clone(),
            values, terms, state, holds,
            promises: code.package.claims.clone(), can_change: code.package.upgrade.is_some(), vault, gets,
            fee: if i_pay || payer == me { r.tx.fee.micro() } else { 0 }, payer,
            complete: signers.iter().all(|s| s.signed), signers, until_ms: r.run.before_ms.min(end),
            expired: chain_ms.max(self.clock.now_ms()) >= r.run.before_ms.min(end), refused_now, says })
    }

    /// Add this wallet's signature. The text goes on to the next signer, or
    /// to `joint_send` if nobody is missing.
    pub async fn joint_sign(&self, text: &str) -> Result<String> {
        let mut r = read(text, self.protocol.genesis())?;
        let v = self.joint_look(&r).await?;
        let no = |w: &str| Err(WalletError::NotAllowed(w.into()));
        if v.expired { return no("its time is over; make a new one"); }
        if !v.signers.iter().any(|s| s.mine) { return no("this wallet's signature is not asked for"); }
        if self.open_session()?.state.is_taken() { return no("this wallet was taken over with its backup key"); }
        if v.signers.iter().all(|s| s.signed || !s.mine) { return Ok(joint::to_text(&r.tx)); }
        self.protocol.sign_too(&self.open_session()?.keys, &mut r.tx)?;
        Ok(joint::to_text(&r.tx))
    }

    /// Save and send once every signature is there. Works on any device
    /// that has a part in it.
    pub async fn joint_send(&mut self, text: &str) -> Result<Payment> {
        let r = read(text, self.protocol.genesis())?;
        let v = self.joint_look(&r).await?;
        let no = |w: &str| Err(WalletError::NotAllowed(w.into()));
        if !v.signers.iter().any(|s| s.mine) { return no("this wallet has no part in it"); }
        if !v.complete { return no("another wallet has to sign first"); }
        let id = v.id;
        let raw = hex::encode(r.tx.to_bytes());
        let known = self.open_session()?.state.payments.iter().find(|p| p.id == id).cloned();
        if let Some(p) = &known {
            if p.status != Status::Pending || p.joint.as_ref().is_none_or(|j| !j.waits) { return Ok(p.clone()); }
        }
        if v.expired { return no("its time is over; make a new one"); }
        let joint = Joint { payer: v.payer.clone(), until_ms: v.until_ms, waits: false };
        let now = self.clock.now_ms();
        let st = &mut self.session_mut()?.state;
        if known.is_some() {
            for p in st.payments.iter_mut().filter(|p| p.id == id) { p.raw.clone_from(&raw); p.joint = Some(joint.clone()); }
        } else {
            if st.payments.len() >= MAX_LOCAL_PAYMENTS { return no("the payment list is full"); }
            let values = v.values.iter().filter_map(|n| n.value.clone()).collect();
            let with = v.signers.iter().filter(|s| !s.mine).map(|s| s.address.clone()).collect();
            let action = match v.contract {
                Some(contract) => Action::ProgramCall { contract, call: v.call, values, budget: None, slip_bps: 0, with },
                None => Action::ProgramStart { package: v.package, assets: Vec::new(), values, budget: None, with },
            };
            // The payer's notes; they say when it has happened.
            let inputs = r.tx.inputs.iter().map(|i| Id(i.note.0)).chain(r.run.notes.iter().map(|n| Id(n.0))).collect();
            st.payments.push(Payment { id, draft: format!("joint-{id}"), action, inputs, input_total: 0, change: 0, fee: v.fee, raw,
                created_ms: now, base_height: st.synced_height, valid_until_ms: r.tx.valid_until_ms, private: false, joint: Some(joint), status: Status::Pending,
                sends: 0, last_send_ms: 0, node_said: None });
        }
        if let Err(e) = self.save().await {
            // Not on disk, so it must not be sent.
            if let Some(s) = self.session.as_mut() {
                s.state.payments.retain(|p| p.id != id);
                s.state.payments.extend(known);
            }
            return Err(e);
        }
        self.send(id).await?;
        self.payment(id)
    }
}

fn stored(raw: &str) -> Result<Tx> {
    hex::decode(raw).ok().and_then(|b| Tx::from_bytes(&b).ok()).ok_or(WalletError::Internal("stored bytes"))
}
