//! Contracts written in BHRAM Script: the ready ones that come with the app,
//! their data as a person reads it, and what a person types as the language
//! wants it. What a call would change comes from the wallet, proven.
use crate::types::{id, WalletAction, WalletPayment};
use crate::{PhoneError, PhoneWallet, Result};
use bhram_core::hash;
use bhram_wallet::programs::{self, format_units, parse_units, ActionView, Code};
use bhram_wallet::{Action, Id, Status, WalletError};
use pollster::block_on;

/// Largest package a wallet reads.
const MAX_CODE: usize = 256 * 1024;
const NATIVE: Id = Id(bhram_programs::NATIVE.0);

fn no(t: &str) -> PhoneError { WalletError::NotAllowed(t.into()).into() }
/// Empty means BHRAM itself.
pub(crate) fn asset(text: &str) -> Result<Id> { if text.trim().is_empty() || text.trim().eq_ignore_ascii_case("bhram") { Ok(NATIVE) } else { id(text.trim()) } }

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NamedNumber { pub id: String, pub name: String }
/// One value of a contract. `kind`: its type, as in BHRAM Script.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NamedValue { pub name: String, pub kind: String, pub value: Option<String> }
impl From<programs::Named> for NamedValue { fn from(n: programs::Named) -> Self { Self { name: n.name, kind: n.kind, value: n.value } } }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ContractAction { pub name: String, pub needs: Vec<NamedValue>, pub fee: u64 }
impl From<ActionView> for ContractAction { fn from(a: ActionView) -> Self { Self { name: a.name, needs: a.params.into_iter().map(Into::into).collect(), fee: a.fee } } }

/// Code: published once, then anyone starts contracts from it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ContractCode {
    pub id: String, pub name: String, pub bytes: u32, pub promises: Vec<String>, pub can_change: bool,
    /// Assets its starter has to name, in this order.
    pub open_assets: Vec<String>,
    pub create: ContractAction, pub actions: Vec<ContractAction>, pub publish_fee: u64,
    /// For `PublishCode`. Empty if it came from the network.
    pub package: Vec<u8>,
}
impl ContractCode {
    fn of(p: programs::PackageView, package: Vec<u8>) -> Self {
        Self { id: p.package.to_string(), name: p.name, bytes: u32::try_from(p.bytes).unwrap_or(u32::MAX), promises: p.promises, can_change: p.can_change, open_assets: p.open_assets,
            create: p.create.into(), actions: p.actions.into_iter().map(Into::into).collect(), publish_fee: p.publish_fee, package }
    }
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct ContractInfo {
    pub id: String, pub code: String, pub name: String, pub promises: Vec<String>,
    pub terms: Vec<NamedValue>, pub state: Vec<NamedValue>, pub holds: Vec<NamedValue>,
    pub actions: Vec<ContractAction>, pub can_change: bool,
    /// New rules are announced: their code, and from when they can apply.
    pub next: Option<NamedNumber>, pub next_from_ms: Option<u64>,
}
impl From<programs::ContractView> for ContractInfo {
    fn from(c: programs::ContractView) -> Self {
        let list = |v: Vec<programs::Named>| v.into_iter().map(NamedValue::from).collect();
        Self { id: c.contract.to_string(), code: c.package.to_string(), name: c.name, promises: c.promises, terms: list(c.terms), state: list(c.state), holds: list(c.holds),
            actions: c.actions.into_iter().map(Into::into).collect(), can_change: c.can_change,
            next_from_ms: c.pending.as_ref().map(|p| p.from_ms), next: c.pending.map(|p| NamedNumber { id: p.package.to_string(), name: String::new() }) }
    }
}
/// Anybody can give an asset any name, also "BHRAM". Always show part of
/// the number beside the name.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AssetItem { pub id: String, pub symbol: String, pub decimals: u8, pub units: u64, /** As a person reads it. */ pub amount: String }
impl From<programs::AssetBalance> for AssetItem {
    fn from(a: programs::AssetBalance) -> Self { Self { id: a.asset.to_string(), symbol: a.symbol, decimals: a.decimals, units: a.units, amount: trimmed(&format_units(a.units, a.decimals)) } }
}
/// `gives`: at most this leaves. Otherwise at least this comes. The network
/// refuses the call if it would be worse.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChangeView { pub asset: Option<String>, pub symbol: String, pub gives: bool, pub amount: String }
impl From<programs::AssetChange> for ChangeView {
    fn from(c: programs::AssetChange) -> Self { Self { amount: trimmed(&format_units(c.units, c.decimals)), asset: c.asset.map(|a| a.to_string()), symbol: c.symbol, gives: c.gives } }
}
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CallView {
    pub name: String, pub changes: Vec<ChangeView>,
    /// The contract sees this wallet's signature and may act on it.
    pub signs_inside: bool,
    pub promises: Vec<String>, pub can_change: bool,
    /// Other wallets that have to sign, and until when.
    pub with: Vec<String>, pub until_ms: Option<u64>,
}
impl From<programs::CallPreview> for CallView {
    fn from(c: programs::CallPreview) -> Self { Self { name: c.name, changes: c.changes.into_iter().map(Into::into).collect(), signs_inside: c.signs_inside, promises: c.promises, can_change: c.can_change, with: c.with, until_ms: c.until_ms } }
}
/// "12.500000" is 12.5.
fn trimmed(t: &str) -> String { if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').into() } else { t.into() } }

/// What the app offers under "New contract": name in the code, what it is.
#[uniffi::export]
pub fn ready_contracts() -> Vec<NamedNumber> {
    [("escrow", "Escrow: a purchase with a referee"), ("subscription", "Subscription: a fixed sum per period"), ("loyalty", "Loyalty: points of a shop"),
        ("vault", "Shared vault: several owners must agree"), ("savings", "Vault: savings with a day to say no"), ("safe", "Guarded vault: the same with a third key"), ("auction", "Auction: the highest bid wins"),
        ("pool", "Swap pool: exchange two assets"), ("lending", "Lending: borrow against a deposit"), ("clearing", "Clearing: settle debts in a circle"), ("flip", "Coin flip: a fair bet between two")]
        .iter().map(|(id, name)| NamedNumber { id: (*id).into(), name: (*name).into() }).collect()
}
#[uniffi::export]
pub fn ready_contract(name: &str) -> Result<ContractCode> {
    let (_, source) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == name).ok_or_else(|| no("there is no such contract"))?;
    open_code(source.as_bytes().to_vec(), true)
}
/// A file the person chose: BHRAM Script (`source`), or a compiled package.
#[uniffi::export]
pub fn open_code(file: Vec<u8>, source: bool) -> Result<ContractCode> {
    if file.len() > MAX_CODE { return Err(no("this file is too large for a contract")); }
    let package = if source {
        let text = String::from_utf8(file).map_err(|_| no("this file is not text"))?;
        bhram_lang::compile(&text).map_err(|e| no(&match &e.help { Some(h) => format!("{} ({h})", e.message), None => e.message.clone() }))?.bytes
    } else { file };
    Ok(ContractCode::of(bhram_wallet::wallet::read_package(package.clone())?, package))
}
/// "least_a" reads as "Least a".
#[uniffi::export]
pub fn plain_name(name: &str) -> String {
    let t = name.replace('_', " ");
    let mut c = t.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}
/// Values come as BHRAM Script writes them; addresses read better this way.
/// A time stays "1767225600000 ms": the app writes it as a date.
#[uniffi::export]
pub fn plain_value(value: &str) -> String {
    if let Some(a) = value.strip_prefix(['@', '#']).filter(|a| a.len() >= 40 && a.bytes().all(|b| b.is_ascii_alphanumeric())) { return crate::short_address(a); }
    let (number, rest) = value.split_once(' ').unwrap_or((value, ""));
    if number.starts_with(|c: char| c.is_ascii_digit()) && number.contains('.') { return format!("{}{}{rest}", trimmed(number), if rest.is_empty() { "" } else { " " }); }
    value.into()
}

/// What a person types, as the language reads it: an address needs its sign,
/// an amount its asset. `open`: for an asset the contract leaves open, its
/// decimals if they are known. Anything else is passed on as it is.
fn written(kind: &str, text: &str, open: impl Fn(&str) -> Option<Option<u8>>) -> String {
    let t = text.trim();
    if kind == "Key" && t.starts_with("bhr1") { return format!("@{t}"); }
    let asset = kind.strip_prefix("Coin<").or(kind.strip_prefix("Amount<")).and_then(|k| k.strip_suffix('>'));
    let number = t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
    let Some(asset) = asset.filter(|_| number) else { return t.into() };
    // The same rule as for BHRAM: 1,250 means two different sums.
    if t.split_once(',').is_some_and(|(_, after)| after.len() == 3) { return t.into(); }
    let t = t.replace(',', ".");
    match open(asset) {
        None => format!("{t} {asset}"),
        Some(places) => places.and_then(|p| parse_units(&t, p).ok()).map_or(t, |units| format!("amount<{asset}>({units})")),
    }
}
fn all_written(a: &ActionView, values: &[String], given: &[(String, Id)], held: &[programs::AssetBalance]) -> Vec<String> {
    let places = |i: Id| if i == NATIVE { Some(6) } else { held.iter().find(|h| h.asset == i).map(|h| h.decimals) };
    values.iter().enumerate().map(|(i, v)| a.params.get(i).map_or_else(|| v.clone(), |p| written(&p.kind, v, |n| given.iter().find(|g| g.0 == n).map(|g| places(g.1))))).collect()
}
/// Code this wallet published, newest first.
pub(crate) fn published(payments: &[bhram_wallet::Payment]) -> Vec<NamedNumber> {
    let mut out: Vec<NamedNumber> = Vec::new();
    for p in payments {
        let (Action::ProgramPublish { package }, Status::Final { .. }) = (&p.action, &p.status) else { continue };
        let Some(c) = hash::from_hex(package, MAX_CODE).ok().and_then(|b| Code::read(b).ok()) else { continue };
        let n = NamedNumber { id: c.id.to_string(), name: c.package.name };
        if !out.contains(&n) { out.push(n); }
    }
    out
}

#[uniffi::export]
impl PhoneWallet {
    /// Published code. Asks the node and checks the answer.
    pub fn contract_code(&self, code: &str) -> Result<ContractCode> { Ok(ContractCode::of(block_on(self.w()?.package(id(code.trim())?))?, Vec::new())) }
    /// A contract as proven against a finished block.
    pub fn contract_info(&self, contract: &str) -> Result<ContractInfo> { Ok(block_on(self.w()?.contract(id(contract.trim())?))?.into()) }

    /// Turns the filled-in form into the action to show and confirm.
    /// `assets`: numbers for `open_assets`, empty for BHRAM. `budget`: empty
    /// lets the wallet work it out.
    pub fn write_start(&self, code: &str, assets: Vec<String>, values: Vec<String>, budget: &str) -> Result<WalletAction> {
        let w = self.w()?;
        let c = block_on(w.package(id(code)?))?;
        let ids = assets.iter().map(|a| asset(a)).collect::<Result<Vec<Id>>>()?;
        let given: Vec<(String, Id)> = c.open_assets.iter().cloned().zip(ids.iter().copied()).collect();
        Ok(WalletAction::StartContract { code: code.into(), assets: ids.iter().map(ToString::to_string).collect(), values: all_written(&c.create, &values, &given, &w.assets()?), budget: money(budget)? })
    }
    pub fn write_call(&self, contract: &str, call: &str, values: Vec<String>, budget: &str, slip_bps: u16) -> Result<WalletAction> {
        let w = self.w()?;
        let c = block_on(w.contract(id(contract)?))?;
        let a = c.actions.iter().find(|a| a.name == call).ok_or_else(|| no("this contract has no such action"))?;
        let code = block_on(w.package(c.package))?;
        let given: Vec<(String, Id)> = c.assets.iter().filter(|(n, _)| code.open_assets.contains(n)).map(|(n, i)| (n.clone(), i.unwrap_or(NATIVE))).collect();
        Ok(WalletAction::CallContract { contract: contract.into(), call: call.into(), values: all_written(a, &values, &given, &w.assets()?), budget: money(budget)?, slip_bps })
    }
    /// `amount` in the asset's own places.
    pub fn write_asset_send(&self, asset: &str, amount: &str, to: &str) -> Result<WalletAction> {
        let r = self.read_request(to)?;
        if r.private { return Err(no("an asset needs a public address")); }
        let i = id(asset)?;
        let held = self.w()?.assets()?.into_iter().find(|a| a.asset == i).ok_or_else(|| no("this wallet has none of that asset"))?;
        Ok(WalletAction::SendAsset { asset: asset.into(), units: parse_units(&amount.trim().replace(',', "."), held.decimals)?, to: r.to })
    }
    /// The money of a wallet's own payment is safe to show again; this is
    /// one payment as it stands now.
    pub fn payment(&self, payment: &str) -> Result<WalletPayment> { Ok(self.w()?.payment(id(payment)?)?.into()) }
}
fn money(t: &str) -> Result<Option<u64>> { if t.trim().is_empty() { Ok(None) } else { Ok(Some(bhram_wallet::amount::parse(t)?)) } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_values_become_bhram_script() {
        let open = |n: &str| match n { "A" => Some(Some(6)), "B" => Some(None), _ => None };
        let to = format!("bhr1{}", "q".repeat(20));
        for (kind, typed, want) in [("Coin<BHRAM>", " 10.5 ", "10.5 BHRAM"), ("Amount<BHRAM>", "10,5", "10.5 BHRAM"), ("Coin<BHRAM>", "1,250", "1,250"), ("Coin<A>", "2.5", "amount<A>(2500000)"),
            ("Coin<B>", "2", "2"), ("Coin<BHRAM>", "3.0 BHRAM", "3.0 BHRAM"), ("Int", "24 hours", "24 hours"), ("Side", "Side.Heads", "Side.Heads")] {
            assert_eq!(written(kind, typed, open), want, "{kind} {typed}");
        }
        assert_eq!(written("Key", &to, open), format!("@{to}"));
    }
    #[test]
    fn every_ready_contract_opens() {
        let all = ready_contracts();
        assert_eq!(all.len(), bhram_lang::TEMPLATES.len());
        for c in all {
            let x = ready_contract(&c.id).unwrap_or_else(|e| panic!("{}: {e}", c.id));
            assert!(!x.package.is_empty() && !x.actions.is_empty() && x.publish_fee > 0, "{}", c.id);
            let again = open_code(x.package.clone(), false).unwrap();
            assert_eq!(again.id, x.id);
        }
        assert!(ready_contract("bank").is_err() && open_code(vec![1, 2, 3], false).is_err() && open_code(b"contract".to_vec(), true).is_err() && open_code(vec![0; MAX_CODE + 1], false).is_err());
    }
    #[test]
    fn values_read_as_people_write() {
        assert_eq!(plain_name("least_a"), "Least a");
        assert_eq!(plain_value("10.500000 BHRAM"), "10.5 BHRAM");
        assert_eq!(plain_value("10.0"), "10");
        assert_eq!(plain_value(&format!("@bhr1{}", "q".repeat(50))), "bhr1qqqqqq…qqqqqq");
        assert_eq!((plain_value("1767225600000 ms").as_str(), plain_value("Side.Heads").as_str(), plain_value("100").as_str()), ("1767225600000 ms", "Side.Heads", "100"));
        assert_eq!(asset("").unwrap(), NATIVE);
        assert!(asset("gold").is_err());
    }
}
