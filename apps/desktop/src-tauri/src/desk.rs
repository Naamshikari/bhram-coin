//! The wallet as the window uses it. All rules are in bhram-wallet; this
//! only orders the steps and words the answers.
use crate::view::*;
use bhram_wallet::bhram::{Bhram, LockView as Terms};
use bhram_wallet::host::files::{Files, SystemClock};
use bhram_wallet::host::Clock;
use bhram_wallet::model::{Chain, NoteFact, PositionKind, TxFact, Unlock};
use bhram_wallet::request::PaymentRequest;
use bhram_wallet::{amount, Action, Id, Presence, Secret, Status, Template, Wallet, WalletError};
use pollster::block_on;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

#[path = "desk_offline.rs"]
mod offline_side;
#[path = "desk_island.rs"]
mod island_side;
#[path = "desk_joint.rs"]
mod joint_side;
#[path = "desk_pocket.rs"]
mod pocket_side;
#[path = "desk_programs.rs"]
mod programs_side;
pub use programs_side::MAX_CODE;

pub type Answer<T> = Result<T, String>;

/// What the window may ask for. Amounts are the typed text.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Act {
    Send { to: String, amount: String },
    Stake { amount: String },
    Unstake { position: String },
    /// Let this node answer for a stake, or nobody. It gets no other right.
    Duty { position: String, on: bool },
    Withdraw { position: String },
    Bond { amount: String },
    Unbond,
    Lock { to: String, amount: String, until_ms: u64 },
    Claim { id: String },
    Cancel { payment: String },
    Budget { name: String, to: String, limit: String, total: String, period_ms: u64, ends_ms: Option<u64>, only: String },
    StopBudget { id: String },
    Hide { amount: String },
    SendHidden { to: String, amount: String },
    Reveal { amount: String },
    Deposit { amount: String },
    Undeposit { amount: String },
    Register,
    Note { amount: String },
    Settle { id: String },
    Collect { from: String },
    StopRecovery,
    Program { act: ProgramAct },
    Island { act: IslandAct },
    /// `vault`: its number; empty for a new one.
    SafeIn { vault: String, amount: String, recovery: String },
    SafeOut { vault: String, amount: String, to: String },
    /// Everything else about a vault. `to` only for `agree`.
    SafeMove { vault: String, step: SafeStep, to: String },
    /// The vault with a pocket: everything here but the fees goes in.
    /// `heir`: empty for nobody.
    SafeStart { recovery: String, limit: String, heir: String },
    Heir { vault: String, heir: String },
    HeirMove { vault: String, step: HeirStep },
    /// Fees for a recovery wallet that has none.
    SafeFeed { vault: String },
    Arm { to: String, amount: String, lasts_ms: u64 },
    ArmedRelease { id: String },
    ArmedBack { id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SafeStep {
    TakeBack,
    Rescue,
    RefuseFetch,
    Refuse,
    Fetch,
    Agree,
    Finish,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HeirStep {
    Alive,
    Inherit,
    FinishInherit,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum IslandAct {
    /// `keepers`: seven keys with spaces between them; `fee` in percent.
    Open { keepers: String, bond: String, cap: String, fee: String },
    Join { island: String, seat: u8, approvals: String },
    Leave,
    Collect,
    Lock { island: String, amount: String, fallback: bool, minutes: u32 },
    Report { sale: String },
}

/// `code` and `program` are numbers; `values` are written as in BHRAM
/// Script: `10.0 BHRAM`, `@bhr1...`, `5`.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum ProgramAct {
    /// Code opened from a file just before.
    Publish { code: String },
    Start { code: String, assets: Vec<String>, values: Vec<String>, budget: String },
    Call { program: String, name: String, values: Vec<String>, budget: String, slip_bps: u16 },
    Announce { program: String, code: String },
    Unannounce { program: String },
    Activate { program: String },
    SendAsset { asset: String, amount: String, to: String },
}

/// Words that were shown and are not a wallet yet.
struct Fresh {
    secret: Secret,
    ask: [usize; 3],
    checked: Option<[String; 3]>,
}

pub struct Desk<C> {
    dir: PathBuf,
    wallet: Wallet<Files, C, Bhram, SystemClock>,
    fresh: Option<Fresh>,
    private_problem: Option<String>,
    recovery_problem: Option<String>,
    /// As of the last look at the chain or at this device's notes.
    offline: Option<OfflineView>,
    account: Option<bhram_wallet::offline::OfflineAccount>,
    islands: Vec<Island>,
    islands_at: Option<u64>,
    island_notes: Vec<IslandNoteView>,
    island_sales: Vec<IslandSale>,
    keeper: Option<KeeperView>,
    /// Contracts as last proven, at this height, and published code.
    programs: Vec<ProgramView>,
    programs_at: Option<u64>,
    codes: Vec<(String, String)>,
    /// Which of the second words are asked for.
    second_ask: [usize; 3],
    /// Code from a file, not published yet.
    opened: Option<bhram_wallet::programs::Code>,
}

const NAMES: &str = "names.json";
const WALLET: &str = "wallet.bhram";
/// The files of one wallet on this computer; the wallet itself last.
const PARTS: [&str; 7] = ["guard.json", "phone.bhram", "island.bhram", "keeper-counter.json", "keeper.bhram", "wallet-network", WALLET];

fn say(e: WalletError) -> String {
    match e {
        WalletError::Offline => "BHRAM is not connected yet. Nothing was sent. Try again in a moment.".into(),
        WalletError::BadAddress(_) => {
            "This is not a BHRAM address. One starts with bhr1. Check for a missing or wrong letter.".into()
        }
        WalletError::BadAmount(_) => "Type an amount above zero, for example 12.5.".into(),
        WalletError::Insufficient { available, needed } => {
            format!("You have {available}. This needs {needed} including the fee.")
        }
        e => e.to_string(),
    }
}

fn random3(n: usize) -> Answer<[usize; 3]> {
    let mut out = [0usize; 3];
    for i in 0..3 {
        loop {
            let mut b = [0u8; 1];
            bhram_random::fill(&mut b).map_err(|e| e.to_string())?;
            // 240 is a multiple of 24, so every position is equally likely.
            let pick = usize::from(b[0]);
            if pick < 240 && !out[..i].contains(&(pick % n)) {
                out[i] = pick % n;
                break;
            }
        }
    }
    out.sort_unstable();
    Ok(out)
}

fn id(text: &str) -> Answer<Id> {
    text.parse().map_err(|()| "That item no longer exists.".to_string())
}

impl<C: Chain> Desk<C> {
    pub fn new(dir: &Path, chain: C, rules: Bhram) -> Desk<C> {
        Self::with(dir, Files::new(dir), chain, rules)
    }
    fn with(dir: &Path, files: Files, chain: C, rules: Bhram) -> Desk<C> {
        Desk { dir: dir.into(), wallet: Wallet::new(files, chain, rules, SystemClock), fresh: None, private_problem: None, recovery_problem: None, offline: None, account: None, programs: Vec::new(), programs_at: None, codes: Vec::new(),
            islands: Vec::new(), islands_at: None, island_notes: Vec::new(), island_sales: Vec::new(), keeper: None,
            second_ask: [0; 3], opened: None }
    }

    /// With another counter for its keeper.
    #[cfg(all(test, unix))]
    pub fn counting(dir: &Path, counter: bhram_counter::Counter, chain: C, rules: Bhram) -> Desk<C> {
        Self::with(dir, Files::new(dir).with_mark(Box::new(counter)), chain, rules)
    }

    pub fn is_open(&self) -> bool {
        self.wallet.info().is_ok()
    }

    // ---- first run ----

    /// New words. Nothing is saved: closing now loses nothing, because
    /// there is nothing yet.
    pub fn words(&mut self) -> Answer<(Vec<String>, [usize; 3])> {
        if block_on(self.wallet.presence()).map_err(say)? != Presence::None {
            return Err(say(WalletError::WalletExists));
        }
        let secret = Secret::generate().map_err(say)?;
        let list: Vec<String> = secret.words().map_err(say)?.split(' ').map(str::to_owned).collect();
        let ask = random3(list.len())?;
        self.fresh = Some(Fresh { secret, ask, checked: None });
        Ok((list, ask))
    }

    pub fn check_words(&mut self, answers: &[String]) -> Answer<()> {
        let f = self.fresh.as_mut().ok_or("Start again: the words are gone.")?;
        let words = f.secret.words().map_err(say)?;
        let list: Vec<&str> = words.split(' ').collect();
        let mut kept: [String; 3] = Default::default();
        for (n, at) in f.ask.iter().enumerate() {
            let given = answers.get(n).map(|a| a.trim().to_lowercase()).unwrap_or_default();
            if list.get(*at) != Some(&given.as_str()) {
                return Err(format!("Word {} does not match. Look at your paper again.", at + 1));
            }
            kept[n] = given;
        }
        f.checked = Some(kept);
        Ok(())
    }

    pub fn create(&mut self, password: &str) -> Answer<()> {
        let f = self.fresh.take().ok_or("Start again: the words are gone.")?;
        let Some(kept) = &f.checked else {
            self.fresh = Some(f);
            return Err("Check the three words first.".into());
        };
        // Keep the words if the password is refused, so nobody has to
        // write down a second set.
        if let Err(e) = block_on(self.wallet.restore(password, f.secret.clone())) {
            self.fresh = Some(f);
            return Err(say(e));
        }
        let proof: Vec<(usize, &str)> =
            f.ask.iter().zip(kept).map(|(at, w)| (at + 1, w.as_str())).collect();
        block_on(self.wallet.confirm_backup(&proof)).map_err(say)
    }

    pub fn cancel_words(&mut self) {
        self.fresh = None;
    }

    /// Bring a wallet back. If a locked one is here, it is set aside under
    /// a dated name first and put back if this fails.
    pub fn restore(&mut self, password: &str, secret: Secret) -> Answer<()> {
        bhram_wallet::password::check(password).map_err(say)?;
        self.replacing(|w| block_on(w.restore(password, secret)).map(|_| ()))?;
        let words = self.wallet_words(password)?;
        let list: Vec<&str> = words.split(' ').collect();
        // Typing all the words is the best proof that they are written down.
        let proof: Vec<(usize, &str)> = list.iter().take(3).enumerate().map(|(i, w)| (i + 1, *w)).collect();
        block_on(self.wallet.confirm_backup(&proof)).map_err(say)
    }

    pub fn restore_words(&mut self, words: &str, password: &str) -> Answer<()> {
        self.restore(password, Secret::from_words(words).map_err(say)?)
    }

    pub fn restore_parts(&mut self, parts: &[&str], password: &str) -> Answer<()> {
        self.restore(password, Secret::from_shares(parts).map_err(say)?)
    }

    pub fn import(&mut self, file: &[u8], password: &str, next: &str) -> Answer<()> {
        bhram_wallet::password::check(next).map_err(say)?;
        self.replacing(|w| block_on(w.import_backup(file, password, next)).map(|_| ()))
    }

    fn replacing(
        &mut self,
        make: impl FnOnce(&mut Wallet<Files, C, Bhram, SystemClock>) -> bhram_wallet::Result<()>,
    ) -> Answer<()> {
        let presence = block_on(self.wallet.presence()).map_err(say)?;
        if presence == Presence::Open {
            return Err(say(WalletError::WalletExists));
        }
        let was = (presence == Presence::Locked).then(|| self.set_aside()).transpose()?;
        make(&mut self.wallet).map_err(|e| {
            if let Some(name) = was.filter(|_| !Files::new(&self.dir).wallet_path().exists()) {
                let _ = self.put_back(&name);
            }
            say(e)
        })
    }

    /// Everything of the wallet that is here, under a dated name. What it was
    /// paid without internet is in files of its own, and belongs with it.
    fn set_aside(&self) -> Answer<String> {
        let name = format!("wallet-set-aside-{}", SystemClock.now_ms());
        let to = self.dir.join(&name);
        let bad = |e: std::io::Error| format!("The old wallet could not be set aside: {e}");
        std::fs::create_dir(&to).map_err(bad)?;
        // The wallet last: until then it is still the one that opens.
        for f in PARTS {
            match std::fs::rename(self.dir.join(f), to.join(f)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    let _ = self.put_back(&name);
                    return Err(bad(e));
                }
                _ => {}
            }
        }
        Ok(name)
    }
    fn put_back(&self, name: &str) -> std::io::Result<()> {
        let from = self.dir.join(name);
        for f in PARTS {
            match std::fs::rename(from.join(f), self.dir.join(f)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        std::fs::remove_dir(from)
    }
    /// Wallets that were set aside here: folder, address, and when.
    pub fn others(&self) -> Vec<(String, String, u64)> {
        let Ok(list) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<_> = list.flatten().filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let ms = name.strip_prefix("wallet-set-aside-")?.parse().ok()?;
            let b = std::fs::read(e.path().join(WALLET)).ok()?;
            Some((name, bhram_wallet::vault::label(&b).ok()?.address, ms))
        }).collect();
        out.sort_by_key(|x| std::cmp::Reverse(x.2));
        out
    }
    /// Change places with one that was set aside. Both stay locked.
    pub fn switch(&mut self, name: &str) -> Answer<()> {
        if !self.others().iter().any(|o| o.0 == name) {
            return Err("That wallet is not here any more.".into());
        }
        self.lock();
        let here = Files::new(&self.dir).wallet_path().exists().then(|| self.set_aside()).transpose()?;
        self.put_back(name).map_err(|e| {
            if let Some(h) = here {
                let _ = self.put_back(&h);
            }
            format!("The other wallet could not be put in place: {e}")
        })
    }

    // ---- safety ----

    pub fn unlock(&mut self, password: &str) -> Answer<()> {
        block_on(self.wallet.open(password)).map(|_| ()).map_err(say)
    }
    pub fn lock(&mut self) {
        self.offline = None;
        self.account = None;
        self.private_problem = None;
        self.recovery_problem = None;
        self.programs = Vec::new();
        self.programs_at = None;
        self.codes = Vec::new();
        self.islands = Vec::new();
        self.islands_at = None;
        self.island_notes = Vec::new();
        self.island_sales = Vec::new();
        self.keeper = None;
        self.opened = None;
        self.wallet.lock();
        self.fresh = None;
    }
    pub fn wallet_words(&self, password: &str) -> Answer<Zeroizing<String>> {
        block_on(self.wallet.reveal(password)).map_err(say)
    }
    pub fn reveal(&self, password: &str) -> Answer<Vec<String>> {
        Ok(self.wallet_words(password)?.split(' ').map(str::to_owned).collect())
    }
    /// Votes, never spends. Goes to this computer's node and nowhere else.
    pub fn voting_seed(&self, password: &str) -> Answer<Zeroizing<String>> {
        block_on(self.wallet.reveal_validator_seed(password)).map_err(say)
    }
    pub fn split(&self, password: &str, need: u8, total: u8) -> Answer<Vec<String>> {
        let parts = block_on(self.wallet.reveal_shares(password, need, total)).map_err(say)?;
        Ok(parts.iter().map(|p| p.to_string()).collect())
    }
    /// The open wallet has seen a network before.
    pub fn was_used(&self) -> bool {
        self.wallet.info().is_ok_and(|i| i.synced_ms > 0) || self.wallet.payments().is_ok_and(|p| !p.is_empty())
    }
    pub fn check_password(&self, password: &str) -> Answer<()> {
        self.wallet_words(password).map(|_| ())
    }
    pub fn change_password(&mut self, old: &str, new: &str) -> Answer<()> {
        block_on(self.wallet.change_password(old, new)).map_err(say)
    }
    pub fn backup(&self, password: &str) -> Answer<Vec<u8>> {
        block_on(self.wallet.export_backup(password, password)).map_err(say)
    }

    // ---- money ----

    fn address(&self) -> Answer<String> {
        Ok(self.wallet.info().map_err(say)?.address)
    }

    /// What payment links call this network.
    fn link_network(&self) -> String {
        bhram_wallet::network::link_name(self.wallet.protocol().genesis())
    }

    /// Text typed or pasted as recipient: an address or a payment link.
    fn recipient(&self, text: &str) -> Answer<PaymentRequest> {
        self.receiver(text, false)
    }
    /// `safe`: also the address of somebody's vault, `bhrv1...`.
    fn receiver(&self, text: &str, safe: bool) -> Answer<PaymentRequest> {
        let ok = |a: &str| bhram_wallet::model::Protocol::valid_address(self.wallet.protocol(), a) || safe && bhram_core::contract_from_text(a).is_ok();
        let network = self.link_network();
        let text = text.trim();
        if text.starts_with("bhram:") {
            return PaymentRequest::from_text(text, &network, ok).map_err(say);
        }
        if !ok(text) {
            return Err(say(WalletError::BadAddress(String::new())));
        }
        Ok(PaymentRequest { address: text.into(), network, amount: None, note: None })
    }

    fn money(text: &str) -> Answer<u64> {
        // "12,5" is how much of the world writes it.
        // But 1,250 is one thousand to others, and to this app when it
        // shows a sum: never guess with money.
        if text.trim().split_once(',').is_some_and(|(_, after)| after.len() == 3) {
            return Err("Write the amount without commas, for example 1250 or 1.25.".into());
        }
        let text = text.trim().replace(',', ".");
        amount::parse(&text).ok().filter(|v| *v > 0).ok_or_else(|| say(WalletError::BadAmount("")))
    }

    fn action(&self, act: &Act) -> Answer<Action> {
        Ok(match act {
            Act::Send { to, amount } => {
                let r = self.receiver(to, true)?;
                let typed = amount.trim();
                // Two sums for one payment: which one is meant is for the
                // person to say.
                if let (Some(asked), false) = (r.amount, typed.is_empty()) {
                    if typed == "max" || Self::money(typed)? != asked {
                        return Err(format!("The link asks for {} BHRAM. Empty the amount to pay that, or use the address alone.", amount::format(asked)));
                    }
                }
                let value = match (typed, r.amount) {
                    ("max", _) => self.wallet.max_sendable().map_err(say)?,
                    ("", Some(asked)) => asked,
                    _ => Self::money(typed)?,
                };
                if value == 0 {
                    return Err("There is nothing to send yet.".into());
                }
                Action::Send { to: r.address, amount: value, note: r.note }
            }
            Act::Stake { amount } => Action::Stake { amount: Self::money(amount)? },
            Act::Unstake { position } => Action::Unstake { position: id(position)? },
            Act::Duty { position, on } => Action::Duty { position: id(position)?, on: *on },
            Act::Withdraw { position } => Action::Withdraw { position: id(position)? },
            Act::Bond { amount } => Action::Bond { amount: Self::money(amount)? },
            Act::Unbond => Action::Unbond { amount: self.wallet.balance().map_err(say)?.bonded, position: None },
            Act::Lock { to, amount, until_ms } => {
                let to = if to.trim().is_empty() { self.address()? } else { self.recipient(to)?.address };
                Action::LockUp {
                    template: Template::Timelock { to, unlock_at_ms: *until_ms },
                    amount: Self::money(amount)?,
                    note: None,
                }
            }
            Act::Claim { id: note } => {
                let note = id(note)?;
                let all = self.wallet.notes().map_err(say)?;
                let n = all.iter().find(|n| n.id == note).ok_or("That item no longer exists.")?;
                let how = self.way_out(n, &self.address()?).ok_or("This cannot be taken yet.")?;
                Action::Release { note, how, to: None }
            }
            Act::Budget { name, to, limit, total, period_ms, ends_ms, only } => {
                let to = self.recipient(to)?.address;
                if to == self.address()? {
                    return Err("That is your own address. Paste the address of the program's wallet.".into());
                }
                let (limit, total) = (Self::money(limit)?, Self::money(total)?);
                if limit > total {
                    return Err("Set aside at least as much as the limit for one period.".into());
                }
                if ends_ms.is_some_and(|t| t <= SystemClock.now_ms()) {
                    return Err("The last day has to be in the future.".into());
                }
                let payees = only.split_whitespace().map(|a| Ok(self.recipient(a)?.address)).collect::<Answer<Vec<_>>>()?;
                self.remember_name(&to, name)?;
                Action::LockUp {
                    template: Template::Allowance { to, limit, period_ms: *period_ms, revocable: true, expires_at_ms: *ends_ms, payees },
                    amount: total,
                    note: None,
                }
            }
            Act::StopBudget { id: note } => {
                let note = id(note)?;
                if !self.wallet.notes().map_err(say)?.iter().any(|n| n.id == note) {
                    return Err("This limit paid someone a moment ago. Close this and press Stop again.".into());
                }
                Action::Release { note, how: Unlock::Key, to: None }
            }
            Act::Hide { amount } => Action::PrivateIn { amount: Self::money(amount)? },
            Act::SendHidden { to, amount } => {
                let to = to.trim();
                if !to.starts_with("bhrp2") {
                    return Err("This is not a private address. One starts with bhrp2 and is very long.".into());
                }
                Action::PrivateSend { to: to.into(), amount: Self::money(amount)?, note: None }
            }
            Act::Reveal { amount } => Action::PrivateOut { amount: Self::money(amount)?, to: None },
            Act::Deposit { amount } => Action::OfflineDeposit { amount: Self::money(amount)? },
            Act::Undeposit { amount } => Action::OfflineWithdraw { amount: Self::money(amount)? },
            // A computer has no security chip to show evidence from.
            Act::Register => Action::OfflineRegister { evidence: None },
            Act::Note { amount } => Action::OfflineMake { amount: Self::money(amount)? },
            Act::Settle { id: note } => Action::OfflineClaim { note: id(note)? },
            Act::Collect { from } => Action::Collect { from: self.recipient(from)?.address },
            Act::StopRecovery => Action::CancelRecovery {},
            Act::Program { act } => self.program_action(act)?,
            Act::Island { act } => self.island_action(act)?,
            Act::SafeIn { .. } | Act::SafeOut { .. } | Act::SafeMove { .. } => self.safe_action(act)?,
            Act::SafeStart { .. } | Act::Heir { .. } | Act::HeirMove { .. } | Act::SafeFeed { .. } | Act::Arm { .. } | Act::ArmedRelease { .. } | Act::ArmedBack { .. } =>
                return Err("This is about the vault.".into()),
            Act::Cancel { payment } => Action::Cancel { payment: id(payment)? },
        })
    }

    pub fn prepare(&mut self, act: &Act) -> Answer<Preview> {
        if let Some(p) = self.pocket_action(act)? {
            return self.preview(p);
        }
        let action = self.action(act)?;
        let p = block_on(self.wallet.prepare(action)).map_err(say)?;
        self.preview(p)
    }
    /// Take over the wallet of these words with its backup key. They are
    /// used once and never saved.
    pub fn recover(&mut self, words: &str) -> Answer<Preview> {
        let p = block_on(self.wallet.prepare_recovery(Secret::from_words(words).map_err(say)?)).map_err(say)?;
        self.preview(p)
    }
    fn preview(&self, p: bhram_wallet::Preview) -> Answer<Preview> {
        // Moves that bring money pay the fee out of what they bring.
        let amount = match (&p.action, p.receives) {
            (Action::Unstake { position }, _) => self
                .wallet.positions().map_err(say)?.iter().find(|x| x.id == *position).map_or(0, |x| x.amount),
            (Action::Unbond { amount, .. }, _) => *amount,
            (_, 0) => p.amount,
            (_, got) => got,
        };
        Ok(Preview { draft: p.draft, amount: Micro(amount), total: Micro(p.total), left: Micro(p.left), says: p.says, notices: p.notices.into_iter().map(pocket_side::notice).collect() })
    }

    pub fn confirm(&mut self, draft: &str) -> Answer<Payment> {
        block_on(self.wallet.confirm(draft)).map(|p| own_payment(&p)).map_err(say)
    }

    /// When a payment was begun and first sent, and whether a proof was
    /// made in between.
    pub fn made(&self, id: &str) -> Option<(u64, u64, bool)> {
        let all = self.wallet.payments().ok()?;
        let p = all.iter().find(|p| p.id.to_string() == id)?;
        let sent = if p.last_send_ms >= p.created_ms { p.last_send_ms } else { p.created_ms };
        Some((p.created_ms, sent, p.private || matches!(p.action, Action::PrivateIn { .. })))
    }

    pub fn faucet(&mut self, micro: u64) -> Answer<Payment> {
        let p = block_on(self.wallet.prepare(Action::Faucet { amount: micro })).map_err(say)?;
        self.confirm(&p.draft)
    }

    /// Coins locked for this wallet sit at the giver's address, so the
    /// wallet has to be told whose.
    pub fn watch(&mut self, address: &str) -> Answer<()> {
        let from = self.recipient(address)?.address;
        block_on(self.wallet.watch(&from)).map_err(say)?;
        // Without a connection the next check finds them.
        let _ = self.sync();
        Ok(())
    }

    pub fn sync(&mut self) -> Result<(), WalletError> {
        let report = block_on(self.wallet.sync())?;
        self.private_problem = report.private_error;
        self.recovery_problem = report.recovery_error;
        self.offline_sync();
        self.programs_sync(report.height);
        self.island_sync(report.height);
        self.pocket_sync();
        Ok(())
    }

    /// What the emergency lock would take: how many received payments are
    /// not claimed yet, and the coins in the offline deposit that can be
    /// taken out. `None` while the wallet is locked.
    pub fn at_risk(&self) -> Option<(usize, u64)> {
        if !self.is_open() {
            return None;
        }
        let notes = self.offline.iter().flat_map(|o| &o.notes)
            .filter(|n| n.role == NoteRole::Received && n.state == NoteState::Bonded).count();
        let sales = self.island_sales.iter().filter(|s| island_side::unclaimed(s)).count();
        Some((notes.saturating_add(sales), self.offline.as_ref().map_or(0, |o| o.free.0)))
    }

    /// (link, side length, dark squares as an SVG path)
    pub fn receive_code(&self, typed: &str) -> Answer<(String, usize, String)> {
        let amount = if typed.trim().is_empty() { None } else { Some(Self::money(typed)?) };
        let r = PaymentRequest {
            // Straight into the vault, if there is one: what lies outside waits
            // there for a thief.
            address: self.wallet.pocket().ok().and_then(|p| p.address).map_or_else(|| self.address(), Ok)?,
            network: self.link_network(),
            amount,
            note: None,
        };
        let squares = r.qr().map_err(say)?;
        Ok((r.to_text().map_err(say)?, squares.len(), dark_path(&squares)))
    }

    /// How this wallet could take a locked note now, if at all.
    fn way_out(&self, n: &NoteFact, me: &str) -> Option<Unlock> {
        let rules = self.wallet.protocol();
        let now = SystemClock.now_ms();
        let mut ways = vec![Unlock::Key, Unlock::Refund];
        if let Ok(Some(Terms::Allowance { to, available_now, .. })) = rules.describe(n, me, now) {
            if to == me && available_now > 0 {
                ways.insert(0, Unlock::Draw { amount: available_now });
            }
        }
        // Also what a recovered wallet may take: its rights are here now.
        let held = self.wallet.recoveries().unwrap_or_default().into_iter()
            .filter(|r| r.state == bhram_wallet::RecoveryState::InForce).map(|r| r.address);
        let holders: Vec<String> = std::iter::once(me.to_string()).chain(held).collect();
        ways.into_iter().find(|w| bhram_wallet::model::Protocol::release(rules, &holders, n, w, None, now).is_ok())
    }

    /// Names the person gave to programs. Only for this computer's screen;
    /// losing the file loses no money.
    fn names(&self) -> std::collections::BTreeMap<String, String> {
        std::fs::read(self.dir.join(NAMES)).ok().filter(|b| b.len() < 100_000)
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn remember_name(&self, address: &str, name: &str) -> Answer<()> {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
        if name.is_empty() {
            return Err("Give it a name, so you recognise it later.".into());
        }
        let mut all = self.names();
        if all.len() >= 500 && !all.contains_key(address) {
            all.pop_first();
        }
        all.insert(address.into(), name);
        let b = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        crate::settings::write_atomic(&self.dir.join(NAMES), &b).map_err(|e| format!("The name could not be saved: {e}"))
    }

    fn budgets(&self, me: &str) -> Vec<BudgetView> {
        let now = SystemClock.now_ms();
        let names = self.names();
        self.wallet.notes().unwrap_or_default().iter().filter_map(|n| {
            match self.wallet.protocol().describe(n, me, now).ok()?? {
                Terms::Allowance { from, to, limit, period_ms, expires_at_ms, payees, available_now, next_period_ms, .. } if from == me => {
                    let ended = expires_at_ms.is_some_and(|t| t <= now);
                    Some(BudgetView {
                        id: n.id.to_string(),
                        name: names.get(&to).cloned().unwrap_or_default(),
                        to,
                        limit: Micro(limit),
                        left: Micro(if ended { 0 } else { available_now }),
                        total: Micro(n.value),
                        period_ms,
                        renews_ms: next_period_ms,
                        ends_ms: expires_at_ms,
                        ended,
                        payees: payees.len(),
                    })
                }
                _ => None,
            }
        }).collect()
    }

    fn locks(&self, me: &str) -> Vec<LockView> {
        let now = SystemClock.now_ms();
        let notes = self.wallet.notes().unwrap_or_default();
        notes
            .iter()
            .filter_map(|n| {
                let terms = self.wallet.protocol().describe(n, me, now).ok()??;
                if matches!(&terms, Terms::Allowance { from, .. } if from == me) {
                    return None; // Shown under Limits.
                }
                let mut v = LockView {
                    id: n.id.to_string(),
                    template: "timelock",
                    amount: Micro(n.value),
                    claimable: self.way_out(n, me).is_some(),
                    at_ms: None,
                    refund: false,
                    needed: 0,
                    members: 0,
                    now: Micro(0),
                };
                match terms {
                    Terms::Timelock { unlock_at_ms, .. } => v.at_ms = Some(unlock_at_ms),
                    Terms::Hashlock { refund_to, refund_at_ms, .. } => {
                        v.template = "hashlock";
                        v.at_ms = Some(refund_at_ms);
                        v.refund = refund_to == me;
                    }
                    Terms::MultiKey { needed, members } => {
                        v.template = "multi_key";
                        v.needed = usize::from(needed);
                        v.members = members.len();
                    }
                    Terms::Allowance { to, available_now, next_period_ms, .. } => {
                        v.template = "allowance";
                        v.at_ms = Some(next_period_ms);
                        v.now = Micro(if to == me { available_now } else { 0 });
                    }
                }
                Some(v)
            })
            .collect()
    }

    /// Own payments in any state plus everything proven on the chain, each
    /// once.
    pub fn payments(&self) -> Answer<Vec<Payment>> {
        let own = self.wallet.payments().map_err(say)?;
        let mut out: Vec<Payment> = own.iter().map(own_payment).collect();
        let all = self.wallet.history(0, usize::MAX).map_err(say)?;
        let made = |t: &TxFact| own.iter().any(|p| p.id == t.id);
        // What a module paid out may be in the line of its transaction
        // already. Of a call made here only the coins that went in are.
        let told: BTreeSet<u64> = all.iter()
            .filter(|t| t.kind == "private_out" || (t.kind == "program_called" && !made(t))).map(|t| t.height).collect();
        for t in all {
            if made(&t) || (t.is_payout() && told.contains(&t.height)) {
                continue;
            }
            let incoming = t.received > t.sent;
            let kind = match t.kind.as_str() {
                bhram_wallet::model::REWARD => Kind::Reward,
                _ if t.is_payout() => Kind::Payout,
                "faucet" => Kind::Faucet,
                "stake" => Kind::Staked,
                "unstake" => Kind::Unstaked,
                "bond" => Kind::Bonded,
                "unbond" => Kind::Unbonded,
                "withdraw" => Kind::Withdrawn,
                "transfer" if incoming => Kind::Received,
                "transfer" => Kind::Sent,
                "private_in" => Kind::Hidden,
                "private_out" => Kind::Revealed,
                "private_send" => Kind::SentHidden,
                "private_received" => Kind::GotHidden,
                "program_published" => Kind::Published,
                "program_called" if incoming => Kind::Payout,
                "program_called" | "program_changed" => Kind::Contract,
                "asset_sent" => Kind::Asset,
                _ => Kind::Other,
            };
            let amount = match kind {
                Kind::Hidden | Kind::GotHidden => t.private_received.saturating_sub(t.private_sent),
                Kind::Revealed | Kind::SentHidden => t.private_sent.saturating_sub(t.private_received).saturating_sub(t.fee),
                _ if incoming => t.received - t.sent,
                _ => (t.sent - t.received).saturating_sub(t.fee),
            };
            out.push(Payment {
                id: t.id.to_string(),
                kind,
                amount: Micro(amount),
                fee: Micro(if incoming { 0 } else { t.fee }),
                other: if matches!(kind, Kind::Sent | Kind::Received) { t.with.first().cloned().unwrap_or_default() } else { String::new() },
                state: PaymentState::Final,
                time_ms: Some(t.time_ms),
                height: Some(t.height),
                reason: None,
                joint_until_ms: None,
            });
        }
        Ok(out)
    }

    /// Fill in the wallet's part of the view.
    pub fn show(&self, v: &mut View) {
        let Ok(info) = self.wallet.info() else {
            v.wallet = WalletView {
                state: match block_on(self.wallet.presence()) {
                    Ok(Presence::None) => WalletState::None,
                    // Unreadable is not "no wallet": offering to create one
                    // would look as if the old one were gone.
                    _ => WalletState::Locked,
                },
                address: None,
                others: self.others().into_iter().map(|(name, address, at_ms)| OtherWallet { name, address, at_ms }).collect(),
            };
            return;
        };
        v.wallet = WalletView { state: WalletState::Open, address: Some(info.address.clone()), others: Vec::new() };
        let checked = info.synced_ms > 0;
        let b = self.wallet.balance().unwrap_or_default();
        v.balance = checked.then_some(BalanceView { spendable: Micro(b.available), held: Micro(b.pending) });
        v.hidden = info.private_address.clone().filter(|_| checked).map(|address| PrivateView {
            balance: Micro(b.private),
            address,
            problem: self.private_problem.clone(),
            stopped: false,
        });
        v.offline = self.offline.clone();
        // By this computer's clock, however wrong: now, and what is left by
        // the network's.
        let (now, chain) = (SystemClock.now_ms(), self.wallet.chain_now().unwrap_or(0));
        let here = |r| { let mut t = takeover(r); t.ends_ms = t.ends_ms.map(|e| now.saturating_add(e.saturating_sub(chain))); t };
        v.recovery = checked.then(|| RecoveryView {
            wait_ms: bhram_core::params::RECOVERY_WAIT_MS,
            against: info.taken_over.map(here),
            takes: self.wallet.recoveries().unwrap_or_default().into_iter().map(here).collect(),
            unsure: self.recovery_problem.clone(),
        });
        v.locks = self.locks(&info.address);
        v.budgets = self.budgets(&info.address);
        self.programs_show(v);
        self.pocket_show(v);
        v.island = Some(self.island_show());
        let now = SystemClock.now_ms();
        let positions = self.wallet.positions().unwrap_or_default();
        let of = |k: PositionKind| positions.iter().filter(move |p| p.kind == k);
        v.earn = checked.then(|| EarnView {
            staked: Micro(b.staked),
            stakes: of(PositionKind::Stake).map(|p| StakeView { id: p.id.to_string(), amount: Micro(p.amount) }).collect(),
            leaving: of(PositionKind::Unbonding)
                .map(|p| LeavingView {
                    id: p.id.to_string(),
                    amount: Micro(p.amount),
                    ready_ms: p.ready_ms,
                    ready: p.ready_ms.is_some_and(|t| t <= now),
                })
                .collect(),
            earned: Some(Micro(self.wallet.history(0, usize::MAX).unwrap_or_default().iter()
                .filter(|t| t.kind == bhram_wallet::model::REWARD).fold(0u64, |n, t| n.saturating_add(t.received)))),
            epoch_ends_ms: None,
        });
        v.validator = checked.then_some(ValidatorView {
            state: if b.bonded > 0 { ValidatorState::Joining } else { ValidatorState::No },
            bond: Micro(b.bonded),
            min_bond: Micro(0),
            wait_ms: None,
            ready_ms: None,
            here: false,
            need: None,
            lock_vote: None,
            lock_at_ms: None,
        });
    }
}

/// The dark squares of a code as one SVG path.
pub fn dark_path(squares: &[Vec<bool>]) -> String {
    let mut path = String::new();
    for (y, row) in squares.iter().enumerate() {
        for (x, _) in row.iter().enumerate().filter(|(_, dark)| **dark) {
            path.push_str(&format!("M{x} {y}h1v1h-1z"));
        }
    }
    path
}

fn takeover(r: bhram_wallet::RecoveryView) -> Takeover {
    use bhram_wallet::RecoveryState as S;
    Takeover {
        address: r.address,
        to: r.new_owner,
        state: match r.state {
            S::None => TakeState::Nothing,
            S::Waiting => TakeState::Waiting,
            S::InForce => TakeState::Done,
        },
        ends_ms: r.at_ms,
        left: Micro(r.left),
    }
}

fn own_payment(p: &bhram_wallet::Payment) -> Payment {
    let (kind, amount, other) = match &p.action {
        Action::Send { to, amount, .. } => (Kind::Sent, *amount, to.clone()),
        Action::Stake { amount } => (Kind::Staked, *amount, String::new()),
        Action::Unstake { .. } => (Kind::Unstaked, p.input_total.saturating_sub(p.change + p.fee), String::new()),
        Action::Bond { amount } => (Kind::Bonded, *amount, String::new()),
        Action::Unbond { amount, .. } => (Kind::Unbonded, *amount, String::new()),
        Action::Withdraw { .. } => (Kind::Withdrawn, 0, String::new()),
        Action::Faucet { amount } => (Kind::Faucet, *amount, String::new()),
        Action::LockUp { amount, .. } => (Kind::Locked, *amount, String::new()),
        Action::PrivateIn { amount } => (Kind::Hidden, *amount, String::new()),
        Action::PrivateSend { amount, .. } => (Kind::SentHidden, *amount, String::new()),
        Action::PrivateOut { amount, .. } => (Kind::Revealed, *amount, String::new()),
        Action::OfflineDeposit { amount } => (Kind::Deposit, *amount, String::new()),
        Action::OfflineMake { amount } => (Kind::Note, *amount, String::new()),
        Action::OfflineWithdraw { .. } | Action::OfflineRegister { .. } | Action::OfflineClaim { .. } | Action::PrivateCombine {} => (Kind::Other, 0, String::new()),
        Action::Recover { from } => (Kind::Recovery, 0, from.clone()),
        Action::CancelRecovery {} => (Kind::RecoveryStopped, 0, String::new()),
        Action::Collect { from } => (Kind::Collected, p.input_total.saturating_sub(p.fee), from.clone()),
        Action::ProgramPublish { .. } => (Kind::Published, 0, String::new()),
        Action::ProgramStart { .. } | Action::ProgramCall { .. } | Action::ProgramUpgrade { .. } =>
            (Kind::Contract, p.input_total.saturating_sub(p.change.saturating_add(p.fee)), String::new()),
        Action::AssetSend { to, .. } => (Kind::Asset, 0, to.clone()),
        Action::IslandLock { amount, .. } => (Kind::Note, *amount, String::new()),
        Action::IslandOpen { .. } | Action::IslandJoin { .. } => (Kind::Island, p.input_total.saturating_sub(p.change.saturating_add(p.fee)), String::new()),
        Action::IslandLeave { .. } | Action::IslandCollect { .. } | Action::IslandClaim { .. } | Action::IslandReport { .. } => (Kind::Island, 0, String::new()),
        Action::Duty { .. } | Action::Release { .. } | Action::Combine {} | Action::Cancel { .. } => (Kind::Other, 0, String::new()),
    };
    let (state, time_ms, height, reason) = match &p.status {
        Status::Final { height, time_ms } => (PaymentState::Final, *time_ms, Some(*height), None),
        Status::Refused { by: Some(_) } => (
            PaymentState::Refused, p.created_ms, None,
            Some("Another payment used the same coins first, for example from another computer with this wallet.".to_string()),
        ),
        Status::Refused { by: None } => (
            PaymentState::Refused, p.created_ms, None,
            Some("The network did not take it in time. It can no longer happen, so it is safe to send again.".to_string()),
        ),
        // Offline notes have states of their own, shown under Offline.
        Status::Pending | Status::Draft | Status::Bonded | Status::Settling { .. } => (
            PaymentState::Pending, p.created_ms, None,
            p.node_said.as_ref().map(|s| format!("Not approved yet. The last answer was: {s}")),
        ),
    };
    Payment {
        id: p.id.to_string(), kind, amount: Micro(amount), fee: Micro(p.fee), other, state,
        time_ms: Some(time_ms), height, reason, joint_until_ms: p.joint.as_ref().filter(|j| j.waits && matches!(state, PaymentState::Pending)).map(|j| j.until_ms),
    }
}

/// Text from the window that must not linger.
pub struct Typed(pub String);
impl Drop for Typed {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
impl<'de> Deserialize<'de> for Typed {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(Typed)
    }
}

#[cfg(test)]
#[path = "desk_tests.rs"]
mod tests;
