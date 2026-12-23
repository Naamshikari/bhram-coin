//! BHRAM Script contracts and the assets they create.
//!
//! What a call does is decided by code the wallet did not write, so it is
//! handled like this: contract and code are read with proofs, the node is
//! asked what the call would do now, the person sees that, and exactly
//! that goes into the signed transaction as a limit. If the node lied, or
//! the contract changed in between, the network refuses the call. The node
//! is never trusted with more than the choice of what to show.
use crate::amount::MICRO;
use crate::error::{Result, WalletError};
use crate::model::*;
use bhram_core::{Address, Amount, Decode, Encode, Hash32, OwnerCommit};
use bhram_programs::{Contract, Guarantee, Limit, Run, Step, NATIVE, PUBLISH, RUN, UPGRADE};
use bhram_vm::{effect, fees, Asset, Func, Package, Type, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A run is refused in blocks later than this after it was prepared.
const RUN_LIFE_MS: u64 = 60 * 60_000;
/// The same if other people have to sign too: collecting signatures takes
/// their time. An hour less than the network allows, for wallets that are
/// not up to date.
pub const JOINT_LIFE_MS: u64 = bhram_core::params::MAX_TX_LIFE_MS - RUN_LIFE_MS;
/// Most a wallet lets a moving price slip: a tenth.
const MAX_SLIP_BPS: u16 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum CodeChange {
    /// Say in public that this code comes after the contract's waiting time.
    Announce { package: Id },
    /// Take the announcement back.
    Withdraw,
    /// The waiting time is over: use the new code. Anyone may.
    Activate,
}

/// A note of an asset that a contract created.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetHeld { pub asset: Id, #[serde(with = "crate::amount::micro")] pub units: u64 }

/// How an asset calls itself. Anybody can give an asset any name, also
/// "BHRAM" or that of a bank: only `asset`, its id, tells two apart, and a
/// screen has to show that too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetName { pub symbol: String, pub decimals: u8, /** The contract that can make more of it. */ pub issuer: Id }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssetBalance {
    pub asset: Id,
    pub symbol: String,
    pub decimals: u8,
    pub issuer: Option<Id>,
    /// Smallest units, not used by an unfinished payment.
    #[serde(with = "crate::amount::micro")] pub units: u64,
}

/// What a call changes for this wallet, at worst.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssetChange {
    /// None: BHRAM itself, fee included.
    pub asset: Option<Id>,
    pub symbol: String,
    pub decimals: u8,
    /// True: this much leaves at most. False: this much comes at least.
    pub gives: bool,
    #[serde(with = "crate::amount::micro")] pub units: u64,
}

/// The part of a preview that only calls of contracts have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CallPreview {
    pub contract: Option<Id>,
    pub package: Id,
    pub name: String,
    /// The network refuses the call if it would be worse than this.
    pub changes: Vec<AssetChange>,
    /// The contract sees this wallet's signature and may act on it.
    pub signs_inside: bool,
    /// What the code promises, in its author's words; checked by the
    /// network at every call.
    pub promises: Vec<String>,
    /// Contracts named in the values. SHOW THEM, with whose they are, before
    /// a yes: coins may go into them.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub into: Vec<OtherContract>,
    /// Somebody can replace the code after a public waiting time.
    pub can_change: bool,
    /// Wallets that have to sign too, by their name in the contract. Then
    /// `confirm` sends nothing; hand over `joint_text`.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub with: Vec<String>,
    /// What the person has to know before saying yes; may be empty.
    pub fee_note: &'static str,
    /// The network refuses it from then on.
    #[serde(skip_serializing_if = "Option::is_none")] pub until_ms: Option<u64>,
}

/// Its terms say whose it is; its author chose their names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OtherContract { pub contract: Id, pub name: String, pub terms: Vec<Named> }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Named { pub name: String, #[serde(rename = "type")] pub kind: String, #[serde(skip_serializing_if = "Option::is_none")] pub value: Option<String> }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ActionView { pub name: String, pub params: Vec<Named>, pub uses: Vec<&'static str>,
    #[serde(with = "crate::amount::micro")] pub fee: u64 }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pending { pub package: Id, pub from_ms: u64 }

/// A contract as proven against a certified block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContractView {
    pub contract: Id,
    pub package: Id,
    pub name: String,
    pub promises: Vec<String>,
    pub terms: Vec<Named>,
    pub state: Vec<Named>,
    pub holds: Vec<Named>,
    /// Ids of its assets, by the name its code uses. None: BHRAM.
    pub assets: Vec<(String, Option<Id>)>,
    pub actions: Vec<ActionView>,
    pub changes_so_far: u64,
    pub can_change: bool,
    pub pending: Option<Pending>,
}

/// Code as published, or about to be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PackageView { pub package: Id, pub name: String, pub bytes: usize, pub promises: Vec<String>, pub can_change: bool,
    /// Assets its starter has to name, in this order.
    pub open_assets: Vec<String>,
    pub create: ActionView, pub actions: Vec<ActionView>, #[serde(with = "crate::amount::micro")] pub publish_fee: u64 }

fn no<T>(w: impl Into<String>) -> Result<T> { Err(WalletError::NotAllowed(w.into())) }
fn bad(w: &str) -> WalletError { WalletError::BadNode(w.into()) }
fn h(i: Id) -> Hash32 { Hash32(i.0) }

/// Code and what follows from it.
pub struct Code { pub id: Id, pub bytes: Vec<u8>, pub package: Package }

impl Code {
    /// The bytes are checked again although the network did: this wallet
    /// signs what they say.
    pub fn read(bytes: Vec<u8>) -> Result<Self> {
        let package = Package::from_bytes(&bytes).map_err(|e| WalletError::NotAllowed(format!("this is not a contract package: {e}")))?;
        if package.to_bytes() != bytes { return no("this package is not in its one encoding"); }
        bhram_vm::verify(&package).map_err(|e| WalletError::NotAllowed(format!("this contract breaks the rules: {e}")))?;
        Ok(Self { id: Id(Package::hash(&bytes)), bytes, package })
    }

    /// Who may call what, then the promises: only what was found in the
    /// code. A package whose own words say more than its code does is
    /// shown without any.
    pub fn promises(&self) -> Vec<String> {
        let needs = bhram_lang::conditions(&self.package).into_iter()
            .flat_map(|(f, all)| all.into_iter().map(move |c| format!("{f} needs: {c}")));
        // Whoever may replace the code can undo every line below.
        let change = self.package.upgrade.as_ref().map(|u| {
            let who = self.package.terms.get(usize::from(u.by)).map_or("?", |f| f.name.as_str());
            format!("new code: `{who}` can put it in place {} days after announcing it", u.delay_ms / bhram_vm::DAY_MS)
        });
        change.into_iter().chain(needs).chain(bhram_lang::promises(&self.package).unwrap_or_default()).collect()
    }

    fn arguments(&self, f: &Func, values: &[String]) -> Result<Vec<Value>> {
        bhram_lang::read_arguments(&self.package, &f.params, values)
            .map_err(|e| WalletError::NotAllowed(match &e.help { Some(x) => format!("{} ({x})", e.message), None => e.message.clone() }))
    }

    fn action(&self, f: &Func, assets: u64) -> ActionView {
        let sizes = self.package.sizes();
        let args = f.params.iter().fold(0u64, |s, q| s.saturating_add(sizes.measure(&q.ty).bytes));
        ActionView { name: f.name.clone(),
            params: f.params.iter().map(|q| Named { name: q.name.clone(), kind: bhram_lang::show_type(&self.package, &q.ty), value: None }).collect(),
            uses: effect::ALL.iter().filter(|e| f.effects & e.0 != 0).map(|e| e.1).collect(),
            fee: self.fee(fees::call_cost(&self.package, f), usize::try_from(args).unwrap_or(usize::MAX), fees::notes_needed(&self.package, f), assets) }
    }

    /// The same sum as `bhram_programs::price`.
    fn fee(&self, own: u64, args: usize, notes: usize, assets: u64) -> u64 {
        let bytes = u64::try_from(self.bytes.len()).unwrap_or(u64::MAX);
        fees::run(fees::run_cost(notes).saturating_add(own)
            .saturating_add(fees::step_cost(bytes, fees::load_cost(&self.package), args)), assets)
    }

    pub fn view(&self) -> PackageView {
        PackageView { package: self.id, name: self.package.name.clone(), bytes: self.bytes.len(), promises: self.promises(),
            can_change: self.package.upgrade.is_some(),
            open_assets: self.package.assets.iter().filter_map(|a| match a { Asset::Param { name } => Some(name.clone()), _ => None }).collect(),
            create: self.action(&self.package.create, fees::own_assets(&self.package)),
            actions: self.package.actions.iter().map(|a| self.action(a, 0)).collect(), publish_fee: fees::publish(self.bytes.len()) }
    }

    /// Values in the contract's own encoding, readable.
    pub fn named(&self, fields: &[bhram_vm::Field], bytes: &[u8]) -> Result<Vec<Named>> {
        let p = &self.package;
        let v = p.decode_values(fields, bytes).map_err(|_| bad("a contract that does not fit its code"))?;
        Ok(fields.iter().zip(&v).map(|(f, v)| Named { name: f.name.clone(), kind: bhram_lang::show_type(p, &f.ty),
            value: Some(bhram_lang::show_value(p, &f.ty, v)) }).collect())
    }

    pub fn contract(&self, id: Id, c: &Contract) -> Result<ContractView> {
        let p = &self.package;
        let named = |fields: &[bhram_vm::Field], bytes: &[u8]| self.named(fields, bytes);
        Ok(ContractView { contract: id, package: self.id, name: p.name.clone(), promises: self.promises(),
            terms: named(&p.terms, &c.terms)?, state: named(&p.state, &c.state)?,
            holds: p.holds.iter().zip(&c.holds).filter_map(|(f, n)| match f.ty {
                Type::Coin(a) => Some(Named { name: f.name.clone(), kind: bhram_lang::show_type(p, &f.ty), value: Some(bhram_lang::show_amount(p, a, *n)) }),
                _ => None }).collect(),
            assets: p.assets.iter().zip(&c.assets).map(|(a, id)| (match a {
                Asset::Native => "BHRAM".into(), Asset::Own { symbol, .. } => symbol.clone(), Asset::Param { name } => name.clone() },
                (*id != NATIVE).then_some(Id(id.0)))).collect(),
            actions: self.view().actions, changes_so_far: c.seq, can_change: p.upgrade.is_some(),
            pending: c.pending.first().map(|x| Pending { package: Id(x.package.0),
                from_ms: x.at_ms.saturating_add(p.upgrade.as_ref().map_or(0, |u| u.delay_ms)) }) })
    }
}

/// A module transaction worked out before its BHRAM notes are chosen.
#[derive(Clone)]
pub struct Order {
    pub kind: u8,
    pub body: Vec<u8>,
    /// BHRAM into the purse, from the notes.
    pub deposit: u64,
    pub fee: u64,
    /// Asset notes it uses up.
    pub notes: Vec<Id>,
    pub run: Option<Run>,
    pub call: Option<CallPreview>,
}

/// Everything about the wallet and the chain a call is built from.
/// `names`: those to sign with inside a contract, this wallet's own and
/// others it has taken over. `with`: those of other wallets that sign too.
pub struct Facts<'a> { pub me: OwnerCommit, pub names: Vec<OwnerCommit>, pub with: Vec<OwnerCommit>, pub now_ms: u64, pub held: &'a BTreeMap<Id, AssetHeld>, pub free: &'a dyn Fn(&Id) -> bool }

/// Asset notes worth at least `units`, the largest first.
fn pick(f: &Facts<'_>, need: &BTreeMap<Hash32, u64>) -> Result<Vec<Hash32>> {
    let mut out = Vec::new();
    for (asset, units) in need {
        let mut mine: Vec<(u64, Id)> = f.held.iter().filter(|(i, n)| n.asset.0 == asset.0 && (f.free)(i)).map(|(i, n)| (n.units, *i)).collect();
        mine.sort_by(|a, b| b.cmp(a));
        let mut sum = 0u64;
        for (n, i) in mine {
            if sum >= *units { break; }
            sum = sum.saturating_add(n);
            out.push(h(i));
        }
        if sum < *units { return no(format!("there is not enough of the asset {asset}: {sum} of {units} units")); }
    }
    if out.len() > bhram_programs::MAX_ASSET_NOTES { return no("too many small asset notes for one payment; send some to yourself first"); }
    Ok(out)
}

pub fn publish(code: &Code) -> Order {
    Order { kind: PUBLISH, body: code.bytes.clone(), deposit: 0, fee: fees::publish(code.bytes.len()), notes: Vec::new(), run: None,
        call: Some(CallPreview { contract: None, package: code.id, name: code.package.name.clone(), changes: Vec::new(), into: Vec::new(), signs_inside: false,
            promises: code.promises(), can_change: code.package.upgrade.is_some(), with: Vec::new(), fee_note: "", until_ms: None }) }
}

pub fn upgrade(contract: Id, change: CodeChange) -> Order {
    let change = match change {
        CodeChange::Announce { package } => bhram_programs::Change::Announce(h(package)),
        CodeChange::Withdraw => bhram_programs::Change::Withdraw,
        CodeChange::Activate => bhram_programs::Change::Activate,
    };
    Order { kind: UPGRADE, body: bhram_programs::Upgrade { instance: h(contract), change }.to_bytes(), deposit: 0, fee: fees::MIN_FEE,
        notes: Vec::new(), run: None, call: None }
}

fn order(f: &Facts<'_>, deposit: u64, fee: u64, notes: Vec<Hash32>, step: Step, call: Option<CallPreview>) -> Result<Order> {
    let life = if f.with.is_empty() { RUN_LIFE_MS } else { JOINT_LIFE_MS };
    let run = Run { version: bhram_programs::RUN_VERSION, owner: f.me,
        deposit: Amount::from_micro(deposit).map_err(|_| WalletError::BadAmount("more than can ever exist"))?,
        notes: notes.clone(), steps: vec![step], guarantees: Vec::new(), before_ms: f.now_ms.saturating_add(life) };
    Ok(Order { kind: RUN, body: run.to_bytes(), deposit, fee, notes: notes.iter().map(|n| Id(n.0)).collect(), run: Some(run), call })
}

/// Pay an asset to somebody.
pub fn send(f: &Facts<'_>, asset: Id, units: u64, to: OwnerCommit) -> Result<Order> {
    let notes = pick(f, &BTreeMap::from([(h(asset), units)]))?;
    let fee = fees::run(fees::run_cost(notes.len()).saturating_add(SEND_COST), 0);
    order(f, 0, fee, notes, Step::Send { asset: h(asset), units, to }, None)
}
const SEND_COST: u64 = fees::COST_PER_NOTE;

/// Start a contract (`at`: None) or call one.
pub fn call(f: &Facts<'_>, code: &Code, at: Option<(Id, &Contract)>, given: &[Id], action: &str, values: &[String], budget: Option<u64>) -> Result<Order> {
    let p = &code.package;
    let (index, func) = match at {
        None => (0, &p.create),
        Some(_) => match p.action(action).and_then(|i| Some((i, p.actions.get(usize::from(i))?))) {
            Some(x) => x,
            None => return no(format!("this contract has no action \"{action}\"; it has: {}",
                p.actions.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "))),
        },
    };
    let args = code.arguments(func, values)?;
    // Which asset a coin among the arguments is.
    let mut more = given.iter();
    let ids: Vec<Option<Hash32>> = match at {
        Some((_, c)) => c.assets.iter().copied().map(Some).collect(),
        None => p.assets.iter().map(|a| match a {
            Asset::Native => Some(NATIVE), Asset::Param { .. } => more.next().map(|i| h(*i)), Asset::Own { .. } => None }).collect(),
    };
    let mut need: BTreeMap<Hash32, u64> = BTreeMap::new();
    for a in &args {
        if let Value::Coin { asset, amount } = a {
            let id = ids.get(usize::from(*asset)).copied().flatten().ok_or_else(|| WalletError::NotAllowed("an asset of this contract is not chosen".into()))?;
            let n = need.entry(id).or_default();
            *n = n.checked_add(*amount).ok_or(WalletError::BadAmount("too large"))?;
        }
    }
    let coins = need.remove(&NATIVE).unwrap_or(0);
    // Storage money. What is not needed comes straight back.
    let sizes = p.sizes();
    let bytes = |t: &Type| usize::try_from(sizes.measure(t).bytes).unwrap_or(usize::MAX);
    let storage = match at {
        None => fees::contract_deposit(p.terms.iter().fold(0usize, |s, t| s.saturating_add(bytes(&t.ty))), fees::state_bytes(p), p.holds.len(), p.assets.len()),
        Some(_) => p.maps.iter().fold(0u64, |s, m| s.saturating_add(fees::entry_deposit(bytes(&m.key), sizes.measure(&m.value).bytes))),
    };
    let deposit = match budget {
        Some(b) if b < coins => return no("the budget is less than the BHRAM this call pays in"),
        Some(b) => b,
        None => coins.checked_add(storage.min(100 * MICRO)).ok_or(WalletError::BadAmount("too large"))?,
    };
    let notes = pick(f, &need)?;
    let raw: Vec<u8> = args.iter().flat_map(Value::to_bytes).collect();
    let signs = func.effects & effect::SIGNERS != 0;
    if !signs && !f.with.is_empty() { return no("this action asks nobody for a signature"); }
    let lend: Vec<OwnerCommit> = if signs { f.names.iter().chain(&f.with).copied().collect() } else { Vec::new() };
    if lend.len() > bhram_programs::MAX_LENT { return no("too many signatures for one call"); }
    let fee = code.fee(fees::call_cost(p, func), raw.len(), notes.len(), if at.is_none() { fees::own_assets(p) } else { 0 });
    let step = match at {
        None => Step::Create { package: h(code.id), assets: given.iter().map(|i| h(*i)).collect(), lend, args: raw },
        Some((id, _)) => Step::Call { instance: h(id), package: h(code.id), action: index, seq: None, lend, args: raw },
    };
    let view = CallPreview { contract: at.map(|a| a.0), package: code.id, name: p.name.clone(), changes: Vec::new(), into: Vec::new(), signs_inside: signs,
        promises: code.promises(), can_change: p.upgrade.is_some(), with: f.with.iter().map(|w| Address(*w).to_string()).collect(), fee_note: FEE_WARNING,
        until_ms: (!f.with.is_empty()).then(|| f.now_ms.saturating_add(JOINT_LIFE_MS)) };
    order(f, deposit, fee, notes, step, Some(view))
}

/// Turn what the node expects into what this wallet agrees to.
pub fn agree(run: &mut Run, me: OwnerCommit, expected: &[(Id, i128)], slip_bps: u16, fee: u64, spends: &BTreeMap<Hash32, u64>) -> Result<Vec<(Hash32, bool, u64)>> {
    if slip_bps > MAX_SLIP_BPS { return no("a price may slip by a tenth at most"); }
    let mut net: BTreeMap<Hash32, i128> = BTreeMap::new();
    for (a, n) in expected {
        if net.insert(h(*a), *n).is_some() { return Err(bad("the same asset twice in a preview")); }
    }
    let part = |n: u64| u64::try_from(u128::from(n).saturating_mul(slip_bps.into()) / 10_000).unwrap_or(u64::MAX);
    let mut out = Vec::new();
    let (mut gives, mut gets) = (Vec::new(), Vec::new());
    for (asset, n) in net {
        let units = u64::try_from(n.unsigned_abs()).map_err(|_| bad("an impossible amount in a preview"))?;
        if units == 0 { continue; }
        if n < 0 {
            // Never more than what goes into the purse, whatever the node says.
            let all = if asset == NATIVE { run.deposit.micro().saturating_add(fee) } else { spends.get(&asset).copied().unwrap_or(0) };
            if units > all { return Err(bad("a preview that spends more than the payment holds")); }
            let units = units.saturating_add(part(units)).min(all);
            gives.push(Limit { asset, units });
            out.push((asset, true, units));
        } else {
            let units = units.saturating_sub(part(units));
            gets.push(Limit { asset, units });
            out.push((asset, false, units));
        }
    }
    if gives.len().max(gets.len()) > bhram_programs::MAX_LIMITS { return no("this call moves too many different assets at once"); }
    run.guarantees = vec![Guarantee { account: me, gives, gets }];
    Ok(out)
}

/// The same for another wallet that signs too. It pays nothing, whatever
/// the node says, and the network holds it to that.
pub fn agree_with(run: &mut Run, who: OwnerCommit, expected: &[(Id, i128)], slip_bps: u16) -> Result<()> {
    if expected.iter().any(|(_, n)| *n < 0) { return no("the other wallet would have to pay for this, and only one wallet can"); }
    let mut purse = Run { deposit: Amount::ZERO, ..run.clone() };
    agree(&mut purse, who, expected, slip_bps, 0, &BTreeMap::new())?;
    run.guarantees.extend(purse.guarantees);
    Ok(())
}

/// Money a contract paid out is not in the transaction itself, only in the
/// state. Its note's id says in which block it was made, so it is put down
/// as received by the call in that block; by the first of several. Only
/// for display: a note spent before this wallet saw it stays out.
pub fn credit(genesis: &bhram_core::GenesisHash, history: &mut [TxFact], paid: &[(Id, u64)]) {
    if paid.is_empty() { return; }
    let mut last = 0;
    for t in history.iter_mut().rev().filter(|t| t.kind == CALLED).take(MAX_CREDITED) {
        if t.height == last { continue; }
        last = t.height;
        for n in 1..=MAX_PAID_IN_BLOCK {
            let id = Id(bhram_core::hash::tagged_hash("module-note", &[&genesis.0, &[bhram_ledger::ModuleId::Programs as u8], &t.height.to_le_bytes(), &n.to_le_bytes()]));
            if let Some((_, v)) = paid.iter().find(|p| p.0 == id) { t.received = t.received.saturating_add(*v); }
        }
    }
}
/// Calls and publications that a block took and the contract refused. The
/// notes that came back have numbers only such a refusal gives, and they
/// are proven, so no node has to be believed. The change this wallet
/// expected from the call was never made.
pub fn refunds(state: &mut crate::model::State, paid: &[(Id, u64)]) {
    if paid.is_empty() { return; }
    let own = [CALLED, "asset_sent", "program_published"];
    let mut gone = Vec::new();
    for t in state.history.iter_mut().rev().filter(|t| own.contains(&t.kind.as_str())).take(MAX_CREDITED) {
        let hash = bhram_core::TxHash(t.id.0);
        let number = |i: usize| u32::try_from(i).unwrap_or(u32::MAX);
        let back = (0..bhram_core::params::MAX_TX_INPUTS).map(|i| Id(bhram_core::NoteId::refund(&hash, number(i)).0))
            .filter_map(|id| paid.iter().find(|p| p.0 == id)).fold(None, |s: Option<u64>, p| Some(s.unwrap_or(0).saturating_add(p.1)));
        let Some(back) = back else { continue };
        if !t.refused {
            t.received = 0;
            t.spent.truncate(t.spent.len().saturating_sub(t.inside));
            t.inside = 0;
        }
        t.received = t.received.saturating_add(back);
        t.refused = true;
        gone.extend((0..bhram_core::params::MAX_TX_OUTPUTS).map(|i| Id(bhram_core::NoteId::from_tx(&hash, number(i)).0)));
        for p in state.payments.iter_mut().filter(|p| p.id == t.id) {
            p.status = crate::model::Status::Refused { by: Some(p.id) };
        }
    }
    for id in gone { state.notes.remove(&id); }
}

/// Said before a call is confirmed.
pub const FEE_WARNING: &str = "This was just tried out and works. If something else changes the contract first and it refuses, nothing happens, but the fee is still taken.";

/// Kind of a transaction that starts or calls a contract.
pub const CALLED: &str = "program_called";
const MAX_CREDITED: usize = 200;
const MAX_PAID_IN_BLOCK: u64 = 512;

/// Asset notes a transaction uses up, and the contracts it starts or calls.
pub fn traces(tx: &bhram_core::Tx) -> (Vec<Id>, Vec<Id>) {
    let bhram_core::Payload::Module { kind: RUN, body } = &tx.payload else { return Default::default() };
    let Ok(run) = Run::from_bytes(body) else { return Default::default() };
    let hash = tx.hash().0;
    let at = run.steps.iter().enumerate().filter_map(|(i, s)| match s {
        Step::Create { .. } => Some(Id(bhram_programs::instance_id(&hash, u32::try_from(i).ok()?).0)),
        Step::Call { instance, .. } => Some(Id(instance.0)),
        Step::Send { .. } | Step::Clear { .. } => None,
    }).collect();
    (run.notes.iter().map(|n| Id(n.0)).collect(), at)
}

pub fn package_key(id: Id) -> Id { Id(bhram_programs::package_key(&h(id)).0) }
pub fn asset_key(id: Id) -> Id { Id(bhram_programs::asset_key(&h(id)).0) }
/// Published code, from its record.
pub fn code(id: Id, record: Vec<u8>) -> Result<Code> {
    let c = Code::read(record.split_first().map(|r| r.1.to_vec()).unwrap_or_default())?;
    if c.id != id { return Err(bad("other code than was asked for")); }
    Ok(c)
}
/// "10.5" of an asset with these decimals, in its smallest units.
pub fn parse_units(text: &str, decimals: u8) -> Result<u64> {
    let bad = || WalletError::BadAmount("not an amount of this asset");
    let (whole, part) = text.trim().split_once('.').unwrap_or((text.trim(), ""));
    let places = usize::from(decimals);
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(part) || part.len() > places || (text.contains('.') && part.is_empty()) { return Err(bad()); }
    format!("{whole}{part:0<places$}").parse().map_err(|_| bad())
}
pub fn format_units(units: u64, decimals: u8) -> String {
    let places = usize::from(decimals);
    if places == 0 { return units.to_string(); }
    let s = format!("{units:0>width$}", width = places.saturating_add(1));
    let (whole, part) = s.split_at(s.len().saturating_sub(places));
    format!("{whole}.{part}")
}
pub fn contract(record: &[u8]) -> Result<Contract> { 
    let c = Contract::from_bytes(record).map_err(|_| WalletError::NotAllowed("this is not a contract".into()))?;
    if c.mode == bhram_programs::MODE_ENDED { return no("this contract has ended"); }
    Ok(c)
}
pub fn held(record: &[u8], me: &OwnerCommit) -> Option<AssetHeld> {
    bhram_programs::AssetNote::from_bytes(record).ok().filter(|n| n.owner == *me).map(|n| AssetHeld { asset: Id(n.asset.0), units: n.units })
}
pub fn asset_name(record: &[u8]) -> Option<AssetName> {
    let a = bhram_programs::AssetRecord::from_bytes(record).ok()?;
    let symbol = String::from_utf8(a.symbol).ok().filter(|s| bhram_vm::is_name(s))?;
    Some(AssetName { symbol, decimals: a.decimals, issuer: Id(a.issuer.0) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn typed_units() {
        assert_eq!((parse_units("10.5", 2), parse_units("7", 0), parse_units(" 0.01 ", 2)), (Ok(1050), Ok(7), Ok(1)));
        for (t, d) in [("1.234", 2), ("", 2), (".5", 2), ("1.", 2), ("1.0", 0), ("-1", 2), ("1e3", 2), ("99999999999999999999", 0)] {
            assert!(parse_units(t, d).is_err(), "{t}");
        }
        assert_eq!((format_units(5, 2), format_units(5, 0)), ("0.05".into(), "5".into()));
    }

    fn run(deposit: u64) -> Run {
        Run { version: 1, owner: OwnerCommit([1; 32]), deposit: Amount::from_micro(deposit).unwrap(), notes: vec![], steps: vec![], guarantees: vec![], before_ms: 1 }
    }
    proptest! {
        #[test]
        fn units_survive_the_text(n: u64, d in 0u8..=12) { prop_assert_eq!(parse_units(&format_units(n, d), d), Ok(n)); }

        /// Whatever a node answers: never more than the purse, never a
        /// limit looser than the allowed slip, never a panic.
        #[test]
        fn a_preview_only_ever_limits(n: i128, have in 0u64..1 << 40, fee in 0u64..1 << 20, slip in 0u16..2_000, native: bool) {
            let asset = if native { Id(NATIVE.0) } else { Id([7; 32]) };
            let mut r = run(have);
            let spends = BTreeMap::from([(h(Id([7; 32])), have)]);
            let all = if native { have + fee } else { have };
            if let Ok(v) = agree(&mut r, OwnerCommit([1; 32]), &[(asset, n)], slip, fee, &spends) {
                prop_assert!(slip <= MAX_SLIP_BPS && r.guarantees.len() == 1);
                if let Some((_, gives, units)) = v.first() {
                    prop_assert_eq!(*gives, n < 0);
                    if *gives { prop_assert!(*units <= all && u128::from(*units) >= n.unsigned_abs()); }
                    else { prop_assert!(u128::from(*units) * 10_000 >= n.unsigned_abs() * 9_000 && u128::from(*units) <= n.unsigned_abs()); }
                }
            }
        }
    }
}
