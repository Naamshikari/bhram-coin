use crate::device::{DeviceStore, Link, NodeLink, Store};
use crate::types::*;
use crate::{broken, genesis_of, PhoneError, Result};
use bhram_wallet::bhram::Bhram;
use bhram_wallet::host::files::SystemClock;
use bhram_wallet::model::Protocol;
use bhram_wallet::node::HttpChain;
use bhram_wallet::request::PaymentRequest;
use bhram_wallet::{amount, Secret, Wallet, WalletError};
use pollster::block_on;
use std::sync::{Arc, Mutex, MutexGuard};
use zeroize::Zeroizing;

pub const MIN_DIGITS: usize = 10;

/// Digits only: at least 10, and not a row like 1234567890 or few different
/// digits. With letters: the wallet's own minimum applies.
#[uniffi::export]
pub fn check_passcode(passcode: &str) -> Result<()> {
    let weak = |t: &str| Err(PhoneError::WeakPasscode { text: t.into() });
    if passcode.is_empty() || !passcode.chars().all(char::is_numeric) { return Ok(()); }
    if passcode.chars().count() < MIN_DIGITS {
        return weak("A code of digits only needs at least 10 digits. A few unrelated words are better.");
    }
    let d: Vec<i64> = passcode.chars().map(|c| i64::from(u32::from(c))).collect();
    let steps: Vec<i64> = d.iter().zip(d.iter().skip(1)).map(|(a, b)| (b - a).rem_euclid(10)).collect();
    if steps.iter().all(|s| Some(s) == steps.first()) { return weak("This code is a simple row of digits. Choose another."); }
    let mut kinds = d; kinds.sort_unstable(); kinds.dedup();
    if kinds.len() < 4 { return weak("This code uses too few different digits. Choose another."); }
    Ok(())
}

/// "12.5" from micro units, and back.
#[uniffi::export]
pub fn format_amount(micro: u64) -> String { amount::format(micro) }
#[uniffi::export]
pub fn parse_amount(text: &str) -> Result<u64> { Ok(amount::parse(text)?) }
/// The 2048 words, for checking while typing.
#[uniffi::export]
pub fn word_list() -> Vec<String> { bhram_wallet::word_list().iter().map(|w| (*w).into()).collect() }
pub(crate) type Inner = Wallet<Store, HttpChain<Link>, Bhram, SystemClock>;

#[derive(uniffi::Object)]
pub struct PhoneWallet {
    inner: Mutex<Inner>,
    network: String,
    pub(crate) genesis: bhram_core::GenesisHash,
    pub(crate) link: Link,
    /// What the app gave us; the wallet forgets it when it is locked.
    pub(crate) chip: Mutex<Option<Arc<dyn crate::SecurityChip>>>,
}

impl PhoneWallet {
    pub(crate) fn w(&self) -> Result<MutexGuard<'_, Inner>> {
        // After a crash in the middle of a call the memory is not trusted.
        self.inner.lock().map_err(broken)
    }
}
pub(crate) fn all<A, B: From<A>>(v: Vec<A>) -> Vec<B> { v.into_iter().map(B::from).collect() }

#[uniffi::export]
impl PhoneWallet {
    /// `genesis` comes from the app itself, never from a node.
    #[uniffi::constructor]
    pub fn new(store: Arc<dyn DeviceStore>, node: Arc<dyn NodeLink>, genesis: &str) -> Result<Self> {
        let g = genesis_of(genesis)?;
        let rules = Bhram::new(g);
        let network = rules.network().to_string();
        let link = Link(node);
        Ok(Self { inner: Mutex::new(Wallet::new(Store(store), HttpChain::new(link.clone(), g), rules, SystemClock)), network, genesis: g, link, chip: Mutex::new(None) })
    }
    pub fn network(&self) -> String { self.network.clone() }

    // ---- opening and closing ----
    pub fn presence(&self) -> Result<PhonePresence> { Ok(block_on(self.w()?.presence())?.into()) }
    pub fn create(&self, passcode: String) -> Result<WalletInfo> {
        let p = Zeroizing::new(passcode);
        check_passcode(&p)?;
        Ok(block_on(self.w()?.create(&p))?.into())
    }
    pub fn restore(&self, passcode: String, words: String) -> Result<WalletInfo> {
        let (p, w) = (Zeroizing::new(passcode), Zeroizing::new(words));
        check_passcode(&p)?;
        Ok(block_on(self.w()?.restore(&p, Secret::from_words(&w)?))?.into())
    }
    /// `shares`: parts of a split backup, any order.
    pub fn restore_shares(&self, passcode: String, shares: Vec<String>) -> Result<WalletInfo> {
        let (p, s) = (Zeroizing::new(passcode), Zeroizing::new(shares));
        check_passcode(&p)?;
        Ok(block_on(self.w()?.restore(&p, Secret::from_shares(s.as_slice())?))?.into())
    }
    pub fn unlock(&self, passcode: String) -> Result<WalletInfo> { let p = Zeroizing::new(passcode); Ok(block_on(self.w()?.open(&p))?.into()) }
    pub fn lock(&self) -> Result<()> { self.w()?.lock(); Ok(()) }
    pub fn info(&self) -> Result<WalletInfo> { Ok(self.w()?.info()?.into()) }
    pub fn change_passcode(&self, old: String, new: String) -> Result<()> {
        let (o, n) = (Zeroizing::new(old), Zeroizing::new(new));
        check_passcode(&n)?;
        Ok(block_on(self.w()?.change_password(&o, &n))?)
    }

    // ---- words and backup ----
    /// The 24 words. The copy handed to the app cannot be wiped from here.
    pub fn reveal(&self, passcode: String) -> Result<String> { let p = Zeroizing::new(passcode); Ok(block_on(self.w()?.reveal(&p))?.to_string()) }
    pub fn reveal_shares(&self, passcode: String, needed: u8, total: u8) -> Result<Vec<String>> {
        let p = Zeroizing::new(passcode);
        Ok(block_on(self.w()?.reveal_shares(&p, needed, total))?.iter().map(|s| s.to_string()).collect())
    }
    /// At least three words by place, counted from 1.
    pub fn confirm_backup(&self, answers: Vec<WordAnswer>) -> Result<()> {
        let a: Vec<(usize, &str)> = answers.iter().map(|a| (a.place as usize, a.word.as_str())).collect();
        Ok(block_on(self.w()?.confirm_backup(&a))?)
    }
    pub fn export_backup(&self, passcode: String, backup_password: String) -> Result<Vec<u8>> {
        let (p, b) = (Zeroizing::new(passcode), Zeroizing::new(backup_password));
        Ok(block_on(self.w()?.export_backup(&p, &b))?)
    }
    /// Returns the address of the wallet in the file.
    pub fn import_backup(&self, file: Vec<u8>, backup_password: String, new_passcode: String) -> Result<String> {
        let (b, n) = (Zeroizing::new(backup_password), Zeroizing::new(new_passcode));
        check_passcode(&n)?;
        Ok(block_on(self.w()?.import_backup(&file, &b, &n))?.address)
    }

    /// Any open wallet, also one that is not paying right now: the answer to
    /// a question another phone asked into the room. None: say nothing.
    pub fn nearby_reply(&self, question: Vec<u8>) -> Result<Option<Vec<u8>>> { Ok(self.w()?.offline_nearby_reply(&question)?) }

    // ---- looking ----
    pub fn balance(&self) -> Result<WalletBalance> { Ok(self.w()?.balance()?.into()) }
    pub fn payments(&self) -> Result<Vec<WalletPayment>> { Ok(all(self.w()?.payments()?)) }
    pub fn history(&self, skip: u32, limit: u32) -> Result<Vec<HistoryEntry>> { Ok(all(self.w()?.history(skip as usize, limit as usize)?)) }
    pub fn positions(&self) -> Result<Vec<StakePosition>> { Ok(all(self.w()?.positions()?)) }
    pub fn budgets(&self) -> Result<Vec<BudgetView>> { Ok(self.w()?.locks()?.into_iter().filter_map(BudgetView::of).collect()) }
    /// Also look at the budgets another address gave.
    pub fn watch(&self, address: &str) -> Result<()> { Ok(block_on(self.w()?.watch(address))?) }

    // ---- network ----
    pub fn sync(&self) -> Result<SyncResult> {
        let r = block_on(self.w()?.sync())?;
        Ok(SyncResult { height: r.height, private_error: r.private_error, offline_error: r.offline_error, contract_error: r.program_error, recovery_error: r.recovery_error })
    }
    /// Forget what was read from the chain and read it again.
    pub fn resync(&self) -> Result<u64> { Ok(block_on(self.w()?.resync())?.height) }
    pub fn resend(&self, all: bool) -> Result<u32> { Ok(u32::try_from(block_on(self.w()?.resend(all))?).unwrap_or(u32::MAX)) }

    // ---- paying ----
    pub fn prepare(&self, action: WalletAction) -> Result<PaymentPreview> {
        let mut w = self.w()?;
        let action = match action {
            WalletAction::LockUntil { to: None, amount, until_ms } => WalletAction::LockUntil { to: Some(w.info()?.address), amount, until_ms },
            a => a,
        };
        Ok(block_on(w.prepare(action.try_into()?))?.into())
    }
    pub fn confirm(&self, draft: &str) -> Result<WalletPayment> { Ok(block_on(self.w()?.confirm(draft))?.into()) }
    pub fn max_sendable(&self) -> Result<u64> { Ok(self.w()?.max_sendable()?) }
    /// The most one private payment can carry.
    pub fn max_private(&self) -> Result<u64> { Ok(self.w()?.max_private()?) }

    // ---- recovery with the backup key ----
    /// Works out taking over the wallet of these words. Confirm it like any
    /// other preview. That wallet needs a little public money for the fee.
    pub fn prepare_recovery(&self, words: String) -> Result<PaymentPreview> {
        let w = Zeroizing::new(words);
        let s = Secret::from_words(&w)?;
        Ok(block_on(self.w()?.prepare_recovery(s))?.into())
    }
    /// Look for rights another wallet passed to this one.
    pub fn adopt(&self, address: &str) -> Result<()> { Ok(block_on(self.w()?.adopt(address))?) }

    // ---- requests ----
    pub fn valid_address(&self, text: &str) -> Result<bool> { Ok(self.w()?.protocol().valid_address(text)) }
    pub fn write_request(&self, r: MoneyRequest) -> Result<String> {
        if r.private { return Err(WalletError::BadRequest("a private request is the address alone").into()); }
        if !self.valid_address(&r.to)? { return Err(WalletError::BadAddress("check it for typing mistakes".into()).into()); }
        Ok(PaymentRequest { address: r.to, network: self.network.clone(), amount: r.amount, note: r.note }.to_text()?)
    }
    /// A payment link, an address or a private address.
    pub fn read_request(&self, text: &str) -> Result<MoneyRequest> {
        let t = text.trim();
        let bare = |private| MoneyRequest { to: t.into(), private, amount: None, note: None };
        if bhram_wallet::pool::valid_address(t) { return Ok(bare(true)); }
        if self.valid_address(t)? { return Ok(bare(false)); }
        let looks_like_link = t.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("bhram:"));
        if !looks_like_link { return Err(WalletError::BadAddress("check it for a missing or wrong letter".into()).into()); }
        let w = self.w()?;
        let r = PaymentRequest::from_text(t, &self.network, |a| w.protocol().valid_address(a))?;
        Ok(MoneyRequest { to: r.address, private: false, amount: r.amount, note: r.note })
    }
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct WordAnswer { pub place: u32, pub word: String }
