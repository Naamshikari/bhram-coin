use crate::device::{DeviceStore, NodeLink, Store};
use crate::route::Link;
use crate::types::*;
use crate::{broken, genesis_of, PhoneError, Result};
use bhram_wallet::bhram::Bhram;
use bhram_wallet::host::files::SystemClock;
use bhram_wallet::model::Protocol;
use bhram_wallet::node::HttpChain;
use bhram_wallet::password::{check, MIN_CHARS};
use bhram_wallet::request::PaymentRequest;
use bhram_wallet::{amount, Secret, Wallet, WalletError};
use pollster::block_on;
use std::sync::{Arc, Mutex, MutexGuard};
use zeroize::Zeroizing;

/// The wallet's own rule for passwords, and a plainer word for a short PIN.
#[uniffi::export]
pub fn check_passcode(passcode: &str) -> Result<()> {
    let weak = |t: String| Err(PhoneError::WeakPasscode { text: t });
    if passcode.chars().all(char::is_numeric) && passcode.chars().count() < MIN_CHARS {
        return weak("A code of digits only needs at least 10 digits. A few unrelated words are better.".into());
    }
    check(passcode).or_else(|e| weak(e.to_string()))
}

/// The number a private address begins with, in groups of four. It covers
/// every key in the address, so both people compare it. None: not one.
#[uniffi::export]
pub fn private_check_number(address: &str) -> Option<String> {
    let n = bhram_wallet::pool::check_number(address.trim()).ok()?;
    let c: Vec<char> = n.chars().filter(|c| !c.is_whitespace()).collect();
    Some(c.chunks(4).map(|g| g.iter().collect::<String>()).collect::<Vec<_>>().join(" "))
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
        let network = bhram_wallet::network::link_name(&g);
        let link = Link::new(node);
        Ok(Self { inner: Mutex::new(Wallet::new(Store(store), HttpChain::new(link.clone(), g), rules, SystemClock)), network, genesis: g, link, chip: Mutex::new(None) })
    }
    /// As payment links name it: another network's link is refused.
    pub fn network(&self) -> String { self.network.clone() }
    /// Eight groups of four, made from the network's first block. A name
    /// says nothing: anybody can start a network and call it BHRAM.
    pub fn network_number(&self) -> String { bhram_wallet::network::number(&self.genesis) }
    /// None: this release knows of no official network yet.
    pub fn network_is_official(&self) -> Option<bool> { bhram_wallet::network::official(&self.genesis) }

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
    /// Takes an unfinished payment back and waits until the network decided
    /// which of the two holds, so that its coins can be used again. Asks the
    /// node every second, two minutes at most.
    pub fn cancel_and_wait(&self, payment: &str) -> Result<()> {
        let id = crate::types::id(payment)?;
        let undo = { let mut w = self.w()?; let d = block_on(w.prepare(bhram_wallet::Action::Cancel { payment: id }))?; block_on(w.confirm(&d.draft))?.id };
        for _ in 0..120 {
            // Between two questions the screens may read the wallet.
            if let Err(e) = block_on(self.w()?.sync()) { if !matches!(e, WalletError::Offline) { return Err(e.into()); } }
            if self.w()?.payment(undo)?.status != bhram_wallet::Status::Pending { return Ok(()); }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        Err(PhoneError::Transfer { text: "The network has not decided yet. Try again in a minute.".into() })
    }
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
