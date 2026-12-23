//! Contracts and their assets in the wallet: reading them, preparing a
//! call, keeping the asset notes up to date.
use super::*;
use crate::programs::{self, AssetBalance, AssetChange, Code, ContractView, Facts, Order, PackageView};
use bhram_core::{Address, Hash32, OwnerCommit};

fn owner(a: &str) -> Result<OwnerCommit> {
    a.parse::<Address>().map(|a| a.commit()).map_err(|e| WalletError::BadAddress(e.to_string()))
}
fn gone(w: &str) -> WalletError { WalletError::NotAllowed(format!("this network knows no such {w}")) }

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    pub(super) async fn code(&self, trust: &mut String, id: Id) -> Result<Code> {
        programs::code(id, self.chain.program_record(trust, programs::package_key(id)).await?.ok_or_else(|| gone("contract code"))?)
    }
    pub(super) async fn contract_at(&self, trust: &mut String, id: Id) -> Result<(Code, bhram_programs::Contract)> {
        let c = programs::contract(&self.chain.program_record(trust, id).await?.ok_or_else(|| gone("contract"))?)?;
        Ok((self.code(trust, Id(c.package.0)).await?, c))
    }

    /// Contracts whose number stands in these values: coins may go into
    /// them, so the person has to see whose they are.
    pub(super) async fn others_named(&self, trust: &mut String, values: &[String], own: Option<Id>) -> Result<Vec<programs::OtherContract>> {
        let mut out: Vec<programs::OtherContract> = Vec::new();
        for id in values.iter().filter_map(|v| crate::savings::door_of(v.trim())) {
            if Some(id) == own || out.iter().any(|o| o.contract == id) { continue; }
            // Most hashes are no contract.
            let Some(c) = self.chain.program_record(trust, id).await?.and_then(|r| programs::contract(&r).ok()) else { continue };
            let v = self.code(trust, Id(c.package.0)).await?.contract(id, &c)?;
            out.push(programs::OtherContract { contract: id, name: v.name, terms: v.terms });
        }
        Ok(out)
    }

    /// A contract, proven: its code's promises, its data, what can be called.
    pub async fn contract(&self, id: Id) -> Result<ContractView> {
        let mut trust = self.open_session()?.state.trust.clone();
        let (code, c) = self.contract_at(&mut trust, id).await?;
        code.contract(id, &c)
    }
    /// Published code, proven.
    pub async fn package(&self, id: Id) -> Result<PackageView> {
        let mut trust = self.open_session()?.state.trust.clone();
        Ok(self.code(&mut trust, id).await?.view())
    }
    /// Contracts this wallet started or called, newest first; then those
    /// of wallets it has taken over, then others that name one of these.
    pub fn contracts(&self) -> Result<Vec<Id>> {
        let mut out = Vec::new();
        for i in self.open_session()?.state.history.iter().rev().flat_map(|t| &t.contracts) { if !out.contains(i) { out.push(*i); } }
        for i in self.open_session()?.state.theirs.values().flat_map(|(_, l)| l.iter().rev()).chain(&self.open_session()?.state.named) { if !out.contains(i) { out.push(*i); } }
        Ok(out)
    }
    /// Addresses whose rights this wallet holds now, its own first.
    pub fn signs_for(&self) -> Result<Vec<String>> {
        let s = self.open_session()?;
        Ok(s.state.signs_for(s.vault.address()))
    }
    /// A wallet taken over keeps its contracts, and they know only its old
    /// address.
    pub(super) async fn sync_theirs(chain: &C, st: &mut State, me: &str, height: u64, trust: &mut String) -> Result<()> {
        for a in st.signs_for(me).into_iter().skip(1) {
            let from = st.theirs.get(&a).map_or(0, |t| t.0);
            let fresh = chain.history(trust, &a, from).await?;
            let t = st.theirs.entry(a).or_default();
            for i in fresh.into_iter().flat_map(|t| t.contracts) { if !t.1.contains(&i) { t.1.push(i); } }
            t.0 = height;
        }
        Ok(())
    }
    /// As whom to sign inside a contract: under every name the contract
    /// has for this wallet, its own or that of one it has taken over. If it
    /// has none, as this wallet.
    fn names(&self, texts: &[String]) -> Result<Vec<OwnerCommit>> {
        let mut all = self.signs_for()?;
        let me = all.first().cloned().ok_or(WalletError::Internal("address"))?;
        all.retain(|a| texts.iter().any(|t| t.contains(&format!("@{a}"))));
        if all.is_empty() { all.push(me); }
        all.iter().map(|a| owner(a)).collect()
    }
    /// The other wallets of a joint call.
    fn others(&self, with: &[String]) -> Result<Vec<OwnerCommit>> {
        let mine = self.signs_for()?;
        if with.iter().any(|w| mine.contains(w)) { return Err(WalletError::NotAllowed("this wallet signs for that address itself".into())); }
        let all: std::collections::BTreeSet<OwnerCommit> = with.iter().map(|w| owner(w)).collect::<Result<_>>()?;
        if all.len() != with.len() { return Err(WalletError::NotAllowed("a signer is listed twice".into())); }
        Ok(all.into_iter().collect())
    }
    /// Who signs for an address now: itself, or whoever took it over.
    pub(super) async fn holder(&self, trust: &mut String, address: &str) -> Result<String> {
        const MOST: usize = 16;
        let now = self.open_session()?.state.chain_ms;
        let mut a = address.to_string();
        for _ in 0..MOST {
            match self.chain.recovery(trust, &a).await? {
                Some(t) if t.at_ms <= now => a = t.new_owner,
                _ => return Ok(a),
            }
        }
        Err(WalletError::BadNode("an endless chain of recoveries".into()))
    }
    /// Assets this wallet holds that contracts created.
    pub fn assets(&self) -> Result<Vec<AssetBalance>> {
        let st = &self.open_session()?.state;
        let used = st.reserved();
        let mut sum: BTreeMap<Id, u64> = BTreeMap::new();
        for (i, n) in &st.assets {
            let s = sum.entry(n.asset).or_default();
            if !used.contains(i) { *s = s.saturating_add(n.units); }
        }
        Ok(sum.into_iter().map(|(asset, units)| { let n = st.asset_names.get(&asset);
            AssetBalance { asset, units, symbol: n.map(|n| n.symbol.clone()).unwrap_or_default(), decimals: n.map_or(0, |n| n.decimals), issuer: n.map(|n| n.issuer) } }).collect())
    }

    /// The module transaction behind a contract action.
    pub(super) async fn order(&self, a: &Action, now_ms: u64) -> Result<Option<Order>> {
        let s = self.open_session()?;
        let st = &s.state;
        let mut trust = st.trust.clone();
        let used = st.reserved();
        let free = |i: &Id| !used.contains(i);
        let f = || owner(s.vault.address()).map(|me| Facts { me, names: vec![me], with: Vec::new(), now_ms, held: &st.assets, free: &free });
        Ok(Some(match a {
            Action::ProgramPublish { package } => {
                let code = Code::read(hex::decode(package).map_err(|_| WalletError::NotAllowed("the package is not hex".into()))?)?;
                if self.chain.program_record(&mut trust, programs::package_key(code.id)).await?.is_some() {
                    return Err(WalletError::NotAllowed("this code is published already; start a contract from it".into()));
                }
                programs::publish(&code)
            }
            Action::ProgramStart { package, assets, values, budget, with } => {
                let code = self.code(&mut trust, *package).await?;
                let into = self.others_named(&mut trust, values, None).await?;
                let mut o = programs::call(&Facts { names: self.names(values)?, with: self.others(with)?, ..f()? }, &code, None, assets, "create", values, *budget)?;
                if let Some(c) = &mut o.call { c.into = into; }
                o
            }
            Action::ProgramCall { contract, call, values, budget, with, .. } => {
                let (code, c) = self.contract_at(&mut trust, *contract).await?;
                let v = code.contract(*contract, &c)?;
                let said: Vec<String> = v.terms.into_iter().chain(v.state).filter_map(|n| n.value).collect();
                let f = Facts { names: self.names(&said)?, with: self.others(with)?, ..f()? };
                let mut o = programs::call(&f, &code, Some((*contract, &c)), &[], call, values, *budget)?;
                // Those it knows already may get something too.
                let all: Vec<String> = values.iter().cloned().chain(said).collect();
                let into = self.others_named(&mut trust, &all, Some(*contract)).await?;
                if let Some(c) = &mut o.call { c.into = into; }
                o
            }
            Action::ProgramUpgrade { contract, change } => {
                self.contract_at(&mut trust, *contract).await?;
                programs::upgrade(*contract, *change)
            }
            Action::AssetSend { asset, units, to } => {
                if *units == 0 { return Err(WalletError::BadAmount("must be more than zero")); }
                programs::send(&f()?, *asset, *units, owner(to)?)?
            }
            _ => return Ok(None),
        }))
    }

    /// Ask the node what the call would do and write that into it as a
    /// limit. Afterwards nothing worse can happen, whoever lied. A call
    /// that pays many people needs a larger fee than it was planned with:
    /// then nothing is written, and that fee comes back instead.
    pub(super) async fn limit(&self, o: &mut Order, notes: &[NoteFact], change: u64, valid_until_ms: u64, slip_bps: u16) -> Result<Limited> {
        if o.run.is_none() { return Ok(Limited::Net(0i128.saturating_sub(o.fee.into()))); }
        let s = self.open_session()?;
        let me = s.vault.address();
        let raw = self.protocol.unsigned(me, notes, change, o, valid_until_ms)?;
        let mut others = Vec::new();
        let mut trust = s.state.trust.clone();
        for w in o.call.iter().flat_map(|c| &c.with) {
            let w = self.holder(&mut trust, w).await?;
            if w == me { return Err(WalletError::NotAllowed("this wallet signs for that address itself".into())); }
            if !others.contains(&w) { others.push(w); }
        }
        let signers: Vec<String> = std::iter::once(me.to_string()).chain(others.iter().cloned()).collect();
        let tried = self.chain.try_call(&raw, &signers).await?;
        if tried.fee > o.fee {
            if tried.fee > o.fee.saturating_add(MOST_FOR_NOTES) { return Err(WalletError::BadNode("a fee no call can need".into())); }
            return Ok(Limited::NeedsFee(tried.fee));
        }
        let all = tried.changes;
        let of = |who: &str| all.iter().filter(|c| c.0 == who).map(|c| (c.1, c.2)).collect::<Vec<(Id, i128)>>();
        let expected = of(me);
        let mut spends: BTreeMap<Hash32, u64> = BTreeMap::new();
        for n in o.notes.iter().filter_map(|i| s.state.assets.get(i)) {
            let e = spends.entry(Hash32(n.asset.0)).or_default();
            *e = e.saturating_add(n.units);
        }
        let Some(run) = &mut o.run else { return Err(WalletError::Internal("run")) };
        let worst = programs::agree(run, owner(me)?, &expected, slip_bps, o.fee, &spends)?;
        for w in &others { programs::agree_with(run, owner(w)?, &of(w), slip_bps)?; }
        o.body = bhram_core::Encode::to_bytes(run);
        let mut native = 0i128;
        let mut shown = Vec::new();
        for (asset, gives, units) in worst {
            let bhram = asset == bhram_programs::NATIVE;
            if bhram { native = if gives { 0i128.saturating_sub(units.into()) } else { units.into() }; }
            let id = Id(asset.0);
            let name = s.state.asset_names.get(&id).cloned();
            shown.push(if bhram { AssetChange { asset: None, symbol: "BHRAM".into(), decimals: 6, gives, units } } else {
                AssetChange { asset: Some(id), symbol: name.as_ref().map(|n| n.symbol.clone()).unwrap_or_default(),
                    decimals: name.map_or(0, |n| n.decimals), gives, units } });
        }
        if let Some(c) = &mut o.call {
            for a in shown.iter_mut().filter(|a| a.symbol.is_empty()) {
                let (Some(id), mut trust) = (a.asset, s.state.trust.clone()) else { continue };
                if let Some(n) = self.chain.program_record(&mut trust, programs::asset_key(id)).await?.and_then(|r| programs::asset_name(&r)) {
                    a.symbol = n.symbol;
                    a.decimals = n.decimals;
                }
            }
            c.changes = shown;
        }
        Ok(Limited::Net(native))
    }

    /// Asset notes: the node says which, a certified state says whether.
    pub(super) async fn sync_assets(chain: &C, st: &mut State, address: &str, trust: &mut String) -> Result<()> {
        let Some(ids) = chain.asset_notes(address).await? else { return Ok(()) };
        let me = owner(address)?;
        st.assets.retain(|i, _| ids.contains(i));
        let fresh: Vec<Id> = ids.into_iter().filter(|i| !st.assets.contains_key(i)).take(MAX_PROOFS).collect();
        for i in fresh {
            // Spent a moment ago: it is simply not there any more.
            let Some(n) = chain.program_record(trust, i).await?.and_then(|r| programs::held(&r, &me)) else { continue };
            st.assets.insert(i, n);
        }
        let unnamed: std::collections::BTreeSet<Id> = st.assets.values().map(|n| n.asset).filter(|a| !st.asset_names.contains_key(a)).collect();
        for a in unnamed {
            if let Some(n) = chain.program_record(trust, programs::asset_key(a)).await?.and_then(|r| programs::asset_name(&r)) {
                st.asset_names.insert(a, n);
            }
        }
        Ok(())
    }
}

/// See `Wallet::limit`.
pub(super) enum Limited {
    /// What the call costs this wallet at worst, below zero, or brings.
    Net(i128),
    NeedsFee(u64),
}
/// One call makes 64 payments and what is left over for its owner.
const MOST_FOR_NOTES: u64 = 100_000;

/// Code before it is published: name, promises, parameters, costs.
pub fn read_package(bytes: Vec<u8>) -> Result<PackageView> { Ok(Code::read(bytes)?.view()) }
