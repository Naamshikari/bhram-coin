//! Contracts and the assets they make. Everything shown of a contract was
//! proven against a certified block by the wallet; its words are its
//! author's.
use super::*;
use bhram_wallet::programs::{format_units, parse_units, ActionView, AssetBalance, Code, CodeChange, ContractView, Named, PackageView};
use bhram_wallet::savings;

/// Contracts followed on the Contracts screen; the newest ones.
const SHOWN: usize = 30;
/// Largest file read as a contract.
pub const MAX_CODE: usize = 1024 * 1024;

/// A vault as the wallet has proven it, for the screen.
fn safe(v: savings::VaultView) -> SafeView {
    let heir = v.pocket.as_ref().filter(|_| v.stage != savings::Stage::Closed).map(|p| HeirView {
        address: p.heir.clone().unwrap_or_default(),
        mine: v.is_heir,
        seen_ms: p.seen_ms,
        asks_from_ms: p.heir_from_ms,
        ready_ms: p.heir_ready_ms,
        can: v.can.iter().filter_map(|m| Some(match m {
            savings::Move::SetHeir => HeirMove::Name,
            savings::Move::Alive => HeirMove::Alive,
            savings::Move::Inherit => HeirMove::Inherit,
            savings::Move::FinishInherit => HeirMove::FinishInherit,
            _ => return None,
        })).collect(),
    });
    use savings::{Move as M, Stage as S};
    let left = v.leaving.as_ref().map_or(0, |l| l.left_ms);
    SafeView {
        daily: v.pocket.is_some(),
        heir,
        recovery_empty: v.recovery_empty,
        id: v.vault.to_string(),
        amount: Micro(v.amount),
        owner: v.owner,
        recovery: v.recovery,
        is_owner: v.is_owner,
        is_recovery: v.is_recovery,
        inherited: v.inherited,
        stage: match v.stage {
            S::Quiet => SafeStage::Quiet,
            S::Owner => SafeStage::Owner,
            S::Recovery => SafeStage::Recovery,
            S::Both => SafeStage::Both,
            S::Dispute => SafeStage::Dispute,
            S::Closed => SafeStage::Closed,
        },
        alarm: v.alarm,
        can: v.can.into_iter().filter_map(|m| Some(match m {
            // These have buttons of their own, or are done by themselves.
            M::Feed | M::Spend | M::SetLimit | M::SetHeir | M::Alive | M::Inherit | M::FinishInherit => return None,
            M::PutIn => SafeMove::PutIn,
            M::Ask => SafeMove::Ask,
            M::TakeBack => SafeMove::TakeBack,
            M::Rescue => SafeMove::Rescue,
            M::RefuseFetch => SafeMove::RefuseFetch,
            M::Refuse => SafeMove::Refuse,
            M::Fetch => SafeMove::Fetch,
            M::Agree => SafeMove::Agree,
            M::Finish => SafeMove::Finish,
        })).collect(),
        wait_ms: match v.stage {
            S::Recovery if left > savings::RECOVERY_WAIT_MS => savings::DISPUTE_WAIT_MS,
            S::Recovery => savings::RECOVERY_WAIT_MS,
            _ => savings::OWNER_WAIT_MS,
        },
        leaving: v.leaving.map(|l| SafeLeaving {
            amount: Micro(l.amount),
            to: l.to,
            to_me: l.to_me,
            ready_ms: SystemClock.now_ms().saturating_add(l.left_ms),
            over: l.left_ms == 0,
            asked_here: l.asked_here,
            shut: l.shut,
        }),
    }
}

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
/// The name of an asset never stands alone: anybody can give theirs the
/// name of another. BHRAM itself has no number.
pub fn marked(symbol: &str, asset: Option<&Id>) -> String {
    match asset {
        Some(id) if !symbol.is_empty() => format!("{symbol} #{}", id.to_string().chars().take(6).collect::<String>()),
        _ => symbol.into(),
    }
}
fn asset(a: &AssetBalance) -> AssetView {
    AssetView {
        id: a.asset.to_string(),
        symbol: marked(&a.symbol, Some(&a.asset)),
        amount: format_units(a.units, a.decimals),
        issuer: a.issuer.map(|i| i.to_string()),
    }
}
impl<C: Chain> Desk<C> {
    /// Look at the contracts again. What cannot be read now keeps its last
    /// proven state.
    pub(super) fn programs_sync(&mut self, height: u64) {
        if self.programs_at == Some(height) {
            return;
        }
        // Vaults have a screen of their own.
        let vaults: BTreeSet<Id> = self.wallet.vaults().unwrap_or_default().into_iter().map(|v| v.vault).collect();
        let rules = savings::code().map(|c| c.id).ok();
        let ids = self.wallet.contracts().unwrap_or_default().into_iter().filter(|i| !vaults.contains(i));
        let mut whole = true;
        let mut now = Vec::new();
        for id in ids.take(SHOWN) {
            match block_on(self.wallet.contract(id)) {
                Ok(c) if Some(c.package) == rules => {}
                Ok(c) => now.push(view(&c)),
                // It ended: the network has no record of it any more.
                Err(WalletError::NotAllowed(_)) => {}
                Err(_) => {
                    whole = false;
                    now.extend(self.programs.iter().find(|p| p.id == id.to_string()).cloned());
                }
            }
        }
        self.programs = now;
        self.codes = self.published();
        self.programs_at = whole.then_some(height);
    }
    pub(super) fn programs_show(&self, v: &mut View) {
        v.programs = self.programs.clone();
        v.codes = self.codes.clone();
        v.safes = self.wallet.vaults().unwrap_or_default().into_iter().map(safe).collect();
        v.assets = self.wallet.assets().unwrap_or_default().iter().map(asset).collect();
    }

    /// Any contract on the network, by its number.
    pub fn program(&self, number: &str) -> Answer<ProgramView> {
        block_on(self.wallet.contract(number_of(number)?)).map(|c| view(&c)).map_err(say)
    }
    pub(super) fn safe_action(&self, act: &Act) -> Answer<Action> {
        let act = match act {
            Act::SafeIn { vault, amount, .. } if !vault.is_empty() => savings::Act::PutIn { vault: number_of(vault)?, amount: Self::money(amount)? },
            Act::SafeIn { amount, recovery, .. } => savings::Act::Start { amount: Self::money(amount)?, recovery: self.recipient(recovery)?.address },
            Act::SafeOut { vault, amount, to } => {
                let to = if to.trim().is_empty() { None } else { Some(self.recipient(to)?.address) };
                savings::Act::Ask { vault: number_of(vault)?, amount: Self::money(amount)?, to }
            }
            Act::SafeMove { vault, step, to } => {
                let vault = number_of(vault)?;
                match step {
                    SafeStep::TakeBack => savings::Act::TakeBack { vault },
                    SafeStep::Rescue => savings::Act::Rescue { vault },
                    SafeStep::RefuseFetch => savings::Act::RefuseFetch { vault },
                    SafeStep::Refuse => savings::Act::Refuse { vault },
                    SafeStep::Fetch => savings::Act::Fetch { vault },
                    SafeStep::Agree => savings::Act::Agree { vault, to: self.recipient(to)?.address },
                    SafeStep::Finish => savings::Act::Finish { vault },
                }
            }
            _ => return Err("This is not about a vault.".into()),
        };
        self.wallet.vault_action(&act).map_err(say)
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
                Action::ProgramStart { package, assets, values: self.written(&c.create, values, &given), budget: budget(b)?, with: Vec::new() }
            }
            ProgramAct::Call { program, name, values, budget: b, slip_bps } => {
                let contract = number_of(program)?;
                let c = block_on(self.wallet.contract(contract)).map_err(say)?;
                let a = c.actions.iter().find(|a| a.name == *name).ok_or("This contract has no such action.")?;
                let code = block_on(self.wallet.package(c.package)).map_err(say)?;
                let given: Vec<(String, Id)> = c.assets.iter().filter(|(n, _)| code.open_assets.contains(n))
                    .map(|(n, i)| (n.clone(), i.unwrap_or(Id(bhram_programs::NATIVE.0)))).collect();
                Action::ProgramCall { contract, call: name.clone(), values: self.written(a, values, &given), budget: budget(b)?, slip_bps: *slip_bps, with: Vec::new() }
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
