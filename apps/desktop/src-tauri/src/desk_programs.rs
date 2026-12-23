//! Contracts and the assets they make. Everything shown of a contract was
//! proven against a certified block by the wallet; its words are its
//! author's.
use super::*;
use bhram_wallet::programs::{format_units, parse_units, ActionView, AssetBalance, CallPreview, Code, CodeChange, ContractView, Named, PackageView};

/// Contracts followed on the Contracts screen; the newest ones.
const SHOWN: usize = 30;
/// Largest file read as a contract.
pub const MAX_CODE: usize = 1024 * 1024;

/// The contract behind the Vault screen.
fn savings() -> Answer<&'static Code> {
    static CODE: std::sync::OnceLock<Option<Code>> = std::sync::OnceLock::new();
    CODE.get_or_init(|| {
        let (_, source) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "savings")?;
        Code::read(bhram_lang::compile(source).ok()?.bytes).ok()
    }).as_ref().ok_or_else(|| "The vault's rules are missing from this build.".into())
}
/// A vault as its contract says it, if one of `mine` owns it: this wallet
/// or one it has taken over.
fn safe_view(c: &ContractView, mine: &[String]) -> Option<SafeView> {
    if savings().ok()?.id != c.package {
        return None;
    }
    let get = |list: &[Named], n: &str| list.iter().find(|x| x.name == n).and_then(|x| x.value.clone());
    let address = |list: &[Named], n: &str| get(list, n).and_then(|v| v.strip_prefix('@').map(str::to_owned));
    let sum = |list: &[Named], n: &str| get(list, n).and_then(|v| amount::parse(v.strip_suffix(" BHRAM")?).ok()).map(Micro);
    let owner = address(&c.terms, "owner")?;
    if !mine.contains(&owner) {
        return None;
    }
    let mut leaving = Vec::new();
    if get(&c.state, "asked")? == "true" {
        leaving.push(SafeLeaving {
            amount: sum(&c.state, "sum")?,
            to: address(&c.state, "target")?,
            ready_ms: get(&c.state, "ready")?.strip_suffix(" ms")?.parse().ok()?,
        });
    }
    Some(SafeView { id: c.contract.to_string(), inherited: Some(owner).filter(|o| mine.first() != Some(o)), amount: sum(&c.holds, "money")?, recovery: address(&c.terms, "recovery")?, wait_ms: DAY_MS, leaving })
}
/// As written in savings.bhs; a test compares them.
const DAY_MS: u64 = 24 * 3_600_000;

fn action(a: &ActionView) -> ProgramAction {
    ProgramAction { name: a.name.clone(), needs: a.params.iter().map(|p| (p.name.clone(), p.kind.clone())).collect(), fee: Micro(a.fee) }
}
fn rows(list: &[Named]) -> impl Iterator<Item = (String, String)> + '_ {
    list.iter().map(|n| (n.name.clone(), n.value.clone().unwrap_or_default()))
}
fn view(c: &ContractView) -> ProgramView {
    ProgramView {
        id: c.contract.to_string(),
        code: c.package.to_string(),
        name: c.name.clone(),
        holds: rows(&c.holds).collect(),
        rows: rows(&c.terms).chain(rows(&c.state)).collect(),
        promises: c.promises.clone(),
        can_change: c.can_change,
        next: c.pending.as_ref().map(|p| NextCode { code: p.package.to_string(), from_ms: p.from_ms }),
        actions: c.actions.iter().map(action).collect(),
    }
}
fn code(c: &PackageView) -> CodeView {
    CodeView {
        id: c.package.to_string(),
        name: c.name.clone(),
        bytes: c.bytes,
        promises: c.promises.clone(),
        can_change: c.can_change,
        create: action(&c.create),
        actions: c.actions.iter().map(action).collect(),
        open_assets: c.open_assets.clone(),
        publish_fee: Micro(c.publish_fee),
    }
}
fn asset(a: &AssetBalance) -> AssetView {
    AssetView {
        id: a.asset.to_string(),
        symbol: a.symbol.clone(),
        amount: format_units(a.units, a.decimals),
        issuer: a.issuer.map(|i| i.to_string()),
    }
}
pub fn call_view(c: &CallPreview) -> CallView {
    CallView {
        name: c.name.clone(),
        changes: c.changes.iter().map(|x| CallChange {
            gives: x.gives,
            amount: format_units(x.units, x.decimals),
            symbol: x.symbol.clone(),
            asset: x.asset.map(|i| i.to_string()),
        }).collect(),
        signs_inside: c.signs_inside,
        promises: c.promises.clone(),
        can_change: c.can_change,
    }
}

impl<C: Chain> Desk<C> {
    /// Look at the contracts again. What cannot be read now keeps its last
    /// proven state.
    pub(super) fn programs_sync(&mut self, height: u64) {
        if self.programs_at == Some(height) {
            return;
        }
        let ids = self.wallet.contracts().unwrap_or_default();
        let mine = self.wallet.signs_for().unwrap_or_default();
        let rules = savings().map(|c| c.id).ok();
        let mut whole = true;
        let mut now = Vec::new();
        let mut vaults: Vec<SafeView> = Vec::new();
        for (n, id) in ids.into_iter().enumerate() {
            // Old vaults are still found, every one; what else is old is
            // not asked again.
            if n >= SHOWN && self.no_vault.contains(&id) {
                continue;
            }
            match block_on(self.wallet.contract(id)) {
                Ok(c) => {
                    let safe = safe_view(&c, &mine);
                    // Whose a vault is can change by a recovery.
                    if Some(c.package) != rules {
                        self.no_vault.insert(id);
                    }
                    if n < SHOWN && safe.is_none() {
                        now.push(view(&c));
                    }
                    vaults.extend(safe);
                }
                // It ended: the network has no record of it any more.
                Err(WalletError::NotAllowed(_)) => {
                    self.no_vault.insert(id);
                }
                Err(_) => {
                    whole = false;
                    vaults.extend(self.vaults.iter().find(|v| v.id == id.to_string()).cloned());
                    now.extend(self.programs.iter().find(|p| p.id == id.to_string()).cloned());
                }
            }
        }
        self.programs = now;
        self.vaults = vaults;
        if !self.vault_rules {
            self.vault_rules = savings().is_ok_and(|c| block_on(self.wallet.package(c.id)).is_ok());
        }
        self.codes = self.published();
        self.programs_at = whole.then_some(height);
    }
    pub(super) fn programs_show(&self, v: &mut View) {
        v.programs = self.programs.clone();
        v.codes = self.codes.clone();
        v.safes = self.vaults.clone();
        v.safe_rules = self.vault_rules;
        v.assets = self.wallet.assets().unwrap_or_default().iter().map(asset).collect();
    }

    /// Any contract on the network, by its number.
    pub fn program(&self, number: &str) -> Answer<ProgramView> {
        block_on(self.wallet.contract(number_of(number)?)).map(|c| view(&c)).map_err(say)
    }
    pub(super) fn safe_action(&self, act: &Act) -> Answer<Action> {
        let code = savings()?;
        let coins = |t: &str| Self::money(t).map(|n| format!("{} BHRAM", format_units(n, 6)));
        let find = |id: &str| self.vaults.iter().find(|v| v.id == id).ok_or("This vault is closed.");
        let ask = |vault: &str, call: &str, values: Vec<String>| -> Answer<Action> {
            Ok(Action::ProgramCall { contract: number_of(&find(vault)?.id)?, call: call.into(), values, budget: None, slip_bps: 0 })
        };
        match act {
            Act::SafeRules => Ok(Action::ProgramPublish { package: bhram_core::hash::to_hex(&code.bytes) }),
            Act::SafeIn { vault, amount, .. } if !vault.is_empty() => ask(vault, "deposit", vec![coins(amount)?]),
            Act::SafeIn { amount, recovery, .. } => {
                let (me, back) = (self.address()?, self.recipient(recovery)?.address);
                if me == back {
                    return Err("The recovery address has to belong to another wallet, kept somewhere else.".into());
                }
                Ok(Action::ProgramStart { package: code.id, assets: Vec::new(), values: vec![format!("@{me}"), format!("@{back}"), coins(amount)?], budget: None })
            }
            Act::SafeOut { vault, amount, to } => {
                let v = find(vault)?;
                let n = Self::money(amount)?;
                if n > v.amount.0 {
                    return Err(format!("The vault holds {}.", amount::format(v.amount.0)));
                }
                let to = if to.trim().is_empty() { self.address()? } else { self.recipient(to)?.address };
                ask(vault, "ask", vec![format!("{} BHRAM", format_units(n, 6)), format!("@{to}")])
            }
            Act::SafeFinish { vault } => ask(vault, "finish", Vec::new()),
            Act::SafeKeep { vault } => ask(vault, "take_request_back", Vec::new()),
            Act::SafeStop { vault } => ask(vault, "rescue", Vec::new()),
            _ => Err("This is not about a vault.".into()),
        }
    }

    /// Published code, by its number.
    pub fn code(&self, number: &str) -> Answer<CodeView> {
        block_on(self.wallet.package(number_of(number)?)).map(|c| code(&c)).map_err(say)
    }

    /// Code out of a file: written text or a finished package. It is kept
    /// until it is published or another one is opened.
    pub fn open_code(&mut self, bytes: Vec<u8>, text: bool) -> Answer<CodeView> {
        let bytes = if text {
            let source = String::from_utf8(bytes).map_err(|_| "That file is not text.")?;
            bhram_lang::compile(&source).map_err(|e| e.show(&source))?.bytes
        } else {
            bytes
        };
        let c = Code::read(bytes).map_err(say)?;
        let shown = code(&c.view());
        self.opened = Some(c);
        Ok(shown)
    }
    pub fn template(&mut self, name: &str) -> Answer<CodeView> {
        let (_, source) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == name).ok_or("There is no such contract.")?;
        self.open_code(source.as_bytes().to_vec(), true)
    }

    pub(super) fn program_action(&self, act: &ProgramAct) -> Answer<Action> {
        let budget = |t: &str| if t.trim().is_empty() { Ok(None) } else { Self::money(t).map(Some) };
        Ok(match act {
            ProgramAct::Publish { code } => {
                let c = self.opened.as_ref().filter(|c| c.id.to_string() == *code).ok_or("Open the file again.")?;
                Action::ProgramPublish { package: bhram_core::hash::to_hex(&c.bytes) }
            }
            ProgramAct::Start { code, assets, values, budget: b } => {
                let package = number_of(code)?;
                let c = block_on(self.wallet.package(package)).map_err(say)?;
                let assets = assets.iter().map(|a| asset_of(a)).collect::<Answer<Vec<_>>>()?;
                let given: Vec<(String, Id)> = c.open_assets.into_iter().zip(assets.iter().copied()).collect();
                Action::ProgramStart { package, assets, values: self.written(&c.create, values, &given), budget: budget(b)? }
            }
            ProgramAct::Call { program, name, values, budget: b, slip_bps } => {
                let contract = number_of(program)?;
                let c = block_on(self.wallet.contract(contract)).map_err(say)?;
                let a = c.actions.iter().find(|a| a.name == *name).ok_or("This contract has no such action.")?;
                let code = block_on(self.wallet.package(c.package)).map_err(say)?;
                let given: Vec<(String, Id)> = c.assets.iter().filter(|(n, _)| code.open_assets.contains(n))
                    .map(|(n, i)| (n.clone(), i.unwrap_or(Id(bhram_programs::NATIVE.0)))).collect();
                Action::ProgramCall { contract, call: name.clone(), values: self.written(a, values, &given), budget: budget(b)?, slip_bps: *slip_bps }
            }
            ProgramAct::Announce { program, code } =>
                Action::ProgramUpgrade { contract: number_of(program)?, change: CodeChange::Announce { package: number_of(code)? } },
            ProgramAct::Unannounce { program } => Action::ProgramUpgrade { contract: number_of(program)?, change: CodeChange::Withdraw },
            ProgramAct::Activate { program } => Action::ProgramUpgrade { contract: number_of(program)?, change: CodeChange::Activate },
            ProgramAct::SendAsset { asset, amount, to } => {
                let id = number_of(asset)?;
                let all = self.wallet.assets().map_err(say)?;
                let held = all.iter().find(|a| a.asset == id).ok_or("This wallet has none of that asset.")?;
                let units = if amount.trim() == "max" { held.units } else { parse_units(&amount.trim().replace(',', "."), held.decimals).map_err(say)? };
                Action::AssetSend { asset: id, units, to: self.recipient(to)?.address }
            }
        })
    }

    /// What a person types, as BHRAM Script writes it: an address needs its
    /// sign, an amount its asset. Anything else is passed on as it is.
    fn written(&self, a: &ActionView, values: &[String], given: &[(String, Id)]) -> Vec<String> {
        let held = self.wallet.assets().unwrap_or_default();
        let places = |id: Id| if id.0 == bhram_programs::NATIVE.0 { Some(6) } else { held.iter().find(|h| h.asset == id).map(|h| h.decimals) };
        values.iter().enumerate().map(|(i, v)| {
            a.params.get(i).map_or_else(|| v.clone(), |p| write_value(&p.kind, v, |n| given.iter().find(|g| g.0 == n).map(|g| places(g.1))))
        }).collect()
    }

    /// Code this wallet published, newest first, as (number, name).
    fn published(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for p in self.wallet.payments().unwrap_or_default() {
            let (Action::ProgramPublish { package }, Status::Final { .. }) = (&p.action, &p.status) else { continue };
            let Some(c) = bhram_core::hash::from_hex(package, MAX_CODE).ok().and_then(|b| Code::read(b).ok()) else { continue };
            let entry = (c.id.to_string(), c.package.name);
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
        out
    }
}

/// `open`: for an asset its starter chose, the decimals, if known.
fn write_value(kind: &str, text: &str, open: impl Fn(&str) -> Option<Option<u8>>) -> String {
    let t = text.trim();
    if kind == "Key" && t.starts_with("bhr1") {
        return format!("@{t}");
    }
    let asset = kind.strip_prefix("Coin<").or(kind.strip_prefix("Amount<")).and_then(|k| k.strip_suffix('>'));
    let number = t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
    let Some(asset) = asset.filter(|_| number) else { return t.into() };
    // The same rule as for BHRAM: 1,250 means two different sums.
    if t.split_once(',').is_some_and(|(_, after)| after.len() == 3) {
        return t.into();
    }
    let t = t.replace(',', ".");
    match open(asset) {
        None => format!("{t} {asset}"),
        Some(places) => places.and_then(|p| parse_units(&t, p).ok()).map_or(t, |units| format!("amount<{asset}>({units})")),
    }
}

fn number_of(text: &str) -> Answer<Id> {
    text.trim().parse().map_err(|()| "That is not a contract number. One has 64 letters and digits.".to_string())
}
/// Empty means BHRAM itself.
fn asset_of(text: &str) -> Answer<Id> {
    if text.trim().is_empty() || text.trim().eq_ignore_ascii_case("bhram") { Ok(Id(bhram_programs::NATIVE.0)) } else { number_of(text) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_become_bhram_script() {
        let open = |n: &str| match n { "A" => Some(Some(6)), "B" => Some(None), _ => None };
        let to = format!("bhr1{}", "q".repeat(20));
        for (kind, typed, want) in [
            ("Coin<BHRAM>", " 10.5 ", "10.5 BHRAM"), ("Amount<BHRAM>", "10,5", "10.5 BHRAM"), ("Coin<BHRAM>", "1,250", "1,250"),
            ("Coin<A>", "2.5", "amount<A>(2500000)"), ("Coin<B>", "2", "2"), ("Coin<BHRAM>", "3.0 BHRAM", "3.0 BHRAM"),
            ("Key", to.as_str(), "@"), ("Int", "24 hours", "24 hours"), ("Side", "Side.Heads", "Side.Heads"),
        ] {
            let got = write_value(kind, typed, open);
            assert!(if want == "@" { got == format!("@{to}") } else { got == want }, "{kind} {typed}: {got}");
        }
    }

    #[test]
    fn the_vault_is_read_from_its_contract() {
        let c = savings().unwrap();
        let source = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "savings").unwrap().1;
        assert!(source.contains("const WAIT: Int = 24 hours;"));
        assert!(bhram_lang::compile(source).unwrap().test().iter().all(|r| r.failed.is_none()));
        let named = |n: &str, v: &str| Named { name: n.into(), kind: String::new(), value: Some(v.into()) };
        let mut v = ContractView {
            contract: Id([1; 32]), package: c.id, name: "Savings".into(), promises: vec![], terms: vec![named("owner", "@me"), named("recovery", "@cold")],
            state: vec![named("asked", "false"), named("sum", "0.000000 BHRAM"), named("target", "@cold"), named("ready", "5 ms")],
            holds: vec![named("money", "90.500000 BHRAM")], assets: vec![], actions: vec![], changes_so_far: 0, can_change: false, pending: None,
        };
        let who = |a: &[&str]| a.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let s = safe_view(&v, &who(&["me"])).unwrap();
        assert_eq!(s.inherited, None);
        assert_eq!(safe_view(&v, &who(&["new", "me"])).unwrap().inherited.as_deref(), Some("me"));
        assert_eq!((s.amount, s.recovery.as_str(), s.leaving.len()), (Micro(90_500_000), "cold", 0));
        assert_eq!(safe_view(&v, &who(&["cold"])), None);
        v.state = vec![named("asked", "true"), named("sum", "1.000000 BHRAM"), named("target", "@shop"), named("ready", "99 ms")];
        assert_eq!(safe_view(&v, &who(&["me"])).unwrap().leaving, [SafeLeaving { amount: Micro(1_000_000), to: "shop".into(), ready_ms: 99 }]);
        v.package = Id([2; 32]);
        assert_eq!(safe_view(&v, &who(&["me"])), None);
    }

    /// The language itself takes what is written here, with the ready
    /// contracts, and every one of them can be opened.
    #[test]
    fn ready_contracts_open_and_take_typed_values() {
        for (name, source) in bhram_lang::TEMPLATES {
            let c = Code::read(bhram_lang::compile(source).unwrap().bytes).unwrap();
            assert_eq!(code(&c.view()).create.needs.len(), c.package.create.params.len(), "{name}");
        }
        let (_, source) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "pool").unwrap();
        let c = Code::read(bhram_lang::compile(source).unwrap().bytes).unwrap();
        let v = c.view();
        assert_eq!(v.open_assets, ["A", "B"]);
        let to = bhram_core::Address(bhram_core::OwnerCommit([7; 32])).to_string();
        let typed: Vec<String> = v.create.params.iter().zip(["2", "0,5", &to])
            .map(|(p, t)| write_value(&p.kind, t, |_| Some(Some(6)))).collect();
        bhram_lang::read_arguments(&c.package, &c.package.create.params, &typed).unwrap();
        for whole in ["5", "5.25"] {
            let kind = bhram_vm::Type::Coin(0);
            let (_, e) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "escrow").unwrap();
            let p = bhram_lang::compile(e).unwrap().package;
            bhram_lang::read_value(&p, &kind, &write_value("Coin<BHRAM>", whole, |_| None)).unwrap();
        }
    }
}
