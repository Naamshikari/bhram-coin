//! Everything the screens show, put together once for both apps.
use crate::types::*;
use crate::wallet::all;
use crate::{PhoneWallet, Result};
use bhram_wallet::offline::Role;
use bhram_wallet::{amount, WalletError};
use pollster::block_on;
use std::collections::BTreeMap;

/// One line of the payment list.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PaymentLine {
    pub id: String,
    pub title: String,
    /// Empty if there is no amount to show. With a sign once it is final.
    pub amount: String,
    pub state: PaymentState,
    pub time_ms: u64,
    pub with: Option<String>,
    pub private: bool,
    /// The fee this wallet paid.
    pub fee: Option<u64>,
    pub height: Option<u64>,
    /// The node's last complaint about an unfinished payment.
    pub node_said: Option<String>,
    /// Nothing was sent: the other key has to sign before this time.
    pub other_signs_until_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NoteRole { Ready, Given, Received }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OfflineItem {
    pub id: String, pub value: u64, pub role: NoteRole, pub state: PaymentState, pub with: Option<String>,
    /// Until then it can be handed over.
    pub usable_until_ms: u64,
    /// Received: be online and settle it before this, or it is worth nothing.
    pub claim_before_ms: u64,
    pub settles_ms: Option<u64>,
    pub contested: bool,
}
impl From<bhram_wallet::offline::OfflineNote> for OfflineItem {
    fn from(n: bhram_wallet::offline::OfflineNote) -> Self {
        let settles_ms = match n.status { bhram_wallet::Status::Settling { until_ms } => Some(until_ms), _ => None };
        Self { id: n.id.to_string(), value: n.value, state: (&n.status).into(), with: n.with, usable_until_ms: n.usable_until_ms,
            claim_before_ms: n.claim_before_ms, settles_ms, contested: n.contested,
            role: match n.role { Role::Ready => NoteRole::Ready, Role::Given => NoteRole::Given, Role::Received => NoteRole::Received } }
    }
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct OfflineView {
    /// Notes are accepted until then; afterwards go online first.
    pub fresh_until_ms: u64,
    pub notes: Vec<OfflineItem>,
}
/// What the chain knows about this wallet's offline side.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OfflineAccountView {
    pub opened: bool,
    /// Deposit that backs nothing at the moment.
    pub free: u64,
    /// The seven days of a new wallet end here.
    pub can_make_from_ms: u64,
    pub device_registered: bool,
    pub chip: bool,
    pub flagged: bool,
    /// Largest note this phone may make, how often its value the bond is,
    /// and how long the note lives.
    pub note_limit: u64,
    pub bond_times: u64,
    pub note_life_ms: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Overview {
    pub info: WalletInfo,
    pub balance: WalletBalance,
    pub lines: Vec<PaymentLine>,
    pub positions: Vec<StakePosition>,
    pub budgets: Vec<BudgetView>,
    /// Coins with a condition, limits left out.
    pub locks: Vec<LockItem>,
    /// The ones that need a look first.
    pub vaults: Vec<crate::VaultItem>,
    pub assets: Vec<crate::AssetItem>,
    /// Contracts this wallet started or used, by number.
    pub contracts: Vec<String>,
    /// Code this wallet published.
    pub codes: Vec<crate::NamedNumber>,
    /// Wallets this one takes over or has taken over.
    pub recoveries: Vec<Takeover>,
}

/// "bhr1qqqqqq…xyzabc"
#[uniffi::export]
pub fn short_address(address: &str) -> String {
    let n = address.chars().count();
    if n < 20 { return address.into(); }
    let head: String = address.chars().take(10).collect();
    let tail: String = address.chars().skip(n - 6).collect();
    format!("{head}…{tail}")
}

fn title(kind: &str, gained: bool) -> &'static str {
    match kind {
        "send" | "transfer" => if gained { "Received" } else { "Sent" },
        "private_send" => "Sent privately",
        "private_received" => "Received privately",
        "private_in" => "Made private",
        "private_out" => "Made public",
        "private_combine" => "Private notes combined",
        "stake" => "Staked",
        "unstake" => "Unstaked",
        "withdraw" => "Taken back",
        "bond" => "Bond posted",
        "unbond" => "Bond returning",
        "budget" => "Limit set",
        "release" => "From a limit",
        "combine" => "Notes combined",
        "cancel" => "Cancelled",
        "cancel_recovery" | "cancelrecovery" => "Recovery stopped",
        "recover" | "recovery_started" => "Recovery started",
        "recovery_of_this_wallet" => "Someone started to take this wallet over",
        "collect" => "Brought here",
        "faucet" => "Coins from the network",
        "duty_answer" | "dutyanswer" => "Node check",
        "lock_up" => "Locked",
        "program_publish" => "Contract published",
        "program_start" => "Contract started",
        "program_call" => "Contract used",
        "program_upgrade" => "Contract changed",
        "asset_send" => "Asset sent",
        "island" => "Island",
        "offline_deposit" => "Offline deposit",
        "offline_withdraw" => "Deposit taken out",
        "offline_register" => "Phone allowed to pay offline",
        "offline_make" => "Offline note prepared",
        "offline_claim" => "Offline note settling",
        k if k.starts_with("module_") => "Offline cash",
        _ => "Entry",
    }
}

/// Lines in one step of the ledger.
const PAGE: u32 = 50;

/// Unfinished payments first, then what is in blocks, newest first.
pub(crate) fn lines(payments: Vec<WalletPayment>, history: Vec<HistoryEntry>) -> Vec<PaymentLine> {
    let own: BTreeMap<String, WalletPayment> = payments.iter().map(|p| (p.id.clone(), p.clone())).collect();
    let mut open: Vec<PaymentLine> = payments.into_iter().filter(|p| p.state != PaymentState::Final).map(|p| PaymentLine {
        title: title(&p.kind, false).into(), amount: if p.amount > 0 { amount::format(p.amount) } else { String::new() },
        state: p.state, time_ms: p.time_ms, with: p.to, private: p.kind.starts_with("private_"), fee: Some(p.fee), height: None, node_said: p.node_said, other_signs_until_ms: p.other_signs_until_ms, id: p.id,
    }).collect();
    open.sort_by_key(|l| std::cmp::Reverse(l.time_ms));
    open.extend(history.into_iter().map(|h| {
        let p = own.get(&h.id);
        let kind = p.map_or(h.kind.as_str(), |p| p.kind.as_str());
        let hidden = h.private_gained > 0 || h.private_lost > 0;
        let moved = kind == "private_in" || kind == "private_out";
        let (gained, lost) = if moved { (0, 0) } else if hidden { (h.private_gained, h.private_lost) } else { (h.gained, h.lost) };
        // The fee is shown on the payment itself, not added to the amount.
        let net = if gained > 0 { gained } else { lost.saturating_sub(h.fee) };
        let plain = matches!(kind, "send" | "transfer" | "release" | "private_send" | "private_received");
        let sum = match p {
            Some(p) if !plain && p.amount > 0 => p.amount,
            _ if moved => h.private_gained.max(h.gained),
            _ => net,
        };
        let sign = if !plain { "" } else if gained > 0 { "+" } else { "−" };
        PaymentLine { title: title(kind, gained > 0).into(), amount: if sum == 0 { String::new() } else { format!("{sign}{}", amount::format(sum)) },
            state: PaymentState::Final, time_ms: h.time_ms, with: p.and_then(|p| p.to.clone()).or_else(|| h.with.first().cloned()),
            private: hidden || moved, fee: p.map(|p| p.fee), height: Some(h.height), node_said: None, other_signs_until_ms: None, id: h.id }
    }));
    open
}

#[uniffi::export]
impl PhoneWallet {
    /// Answers from memory, without the network.
    pub fn overview(&self) -> Result<Overview> {
        let w = self.w()?;
        let (info, locks) = (w.info()?, w.locks()?);
        // This phone's clock when it last looked. The network decides by its own.
        let (seen_ms, me) = (info.synced_ms, info.address.clone());
        Ok(Overview {
            info: info.into(), balance: w.balance()?.into(),
            lines: lines(all(w.payments()?), all(w.history(0, 4 * PAGE as usize)?)),
            positions: all(w.positions()?),
            budgets: locks.iter().cloned().filter_map(BudgetView::of).collect(),
            locks: locks.into_iter().filter_map(|n| LockItem::of(n, seen_ms, &me)).collect(),
            vaults: all(w.vaults()?), assets: all(w.assets()?),
            contracts: w.contracts()?.iter().map(ToString::to_string).collect(), codes: crate::contracts::published(&w.payments()?),
            recoveries: all(w.recoveries()?),
        })
    }
    /// Lines from further back than `overview` goes. `skip`: how many lines
    /// that stand in a block are shown already. Fewer than fifty: the end.
    pub fn older_lines(&self, skip: u32) -> Result<Vec<PaymentLine>> {
        let w = self.w()?;
        // What is unfinished stands in the overview.
        let done: Vec<_> = w.payments()?.into_iter().filter(|p| matches!(p.status, bhram_wallet::Status::Final { .. })).collect();
        Ok(lines(all(done), all(w.history(skip as usize, PAGE as usize)?)))
    }
    /// This phone's offline notes. Works without the network.
    pub fn offline(&self) -> Result<OfflineView> {
        let i = block_on(self.w()?.offline_info())?;
        Ok(OfflineView { fresh_until_ms: i.fresh_until_ms, notes: all(i.notes) })
    }
    /// Asks the network.
    pub fn offline_account(&self) -> Result<OfflineAccountView> {
        let a = block_on(self.w()?.offline_account())?;
        let p = bhram_wallet::offline::PARAMS;
        let t = if a.chip { p.chip } else { p.plain };
        Ok(OfflineAccountView { opened: a.opened, free: a.free, can_make_from_ms: a.can_make_from_ms, device_registered: a.device_registered,
            chip: a.chip, flagged: a.flagged, note_limit: t.limit, bond_times: t.bond_ratio, note_life_ms: t.zero_ms })
    }
    /// Settles every received note the network does not know yet. Call after
    /// a successful sync.
    ///
    /// A phone registered with a chip key must sign with it, and the chip
    /// asks for its owner. So without `owner_present` such a phone only
    /// counts what is waiting; the screen then offers a button.
    pub fn settle_offline(&self, owner_present: bool) -> Result<Settled> {
        let mut w = self.w()?;
        let notes = block_on(w.offline_info())?.notes;
        let payments = w.payments()?;
        let pending = |a: &dyn Fn(&bhram_wallet::Action) -> bool| payments.iter().any(|p| p.status == bhram_wallet::Status::Pending && a(&p.action));
        let open: Vec<_> = notes.into_iter().filter(|n| n.role == Role::Received && n.status == bhram_wallet::Status::Bonded)
            .filter(|n| !pending(&|a| matches!(a, bhram_wallet::Action::OfflineClaim { note } if *note == n.id))).collect();
        let waiting = u32::try_from(open.len()).unwrap_or(u32::MAX);
        // While the registration is undecided nobody knows whether the claim
        // needs the chip's signature, and a claim is signed only once.
        if open.is_empty() || pending(&|a| matches!(a, bhram_wallet::Action::OfflineRegister { .. })) { return Ok(Settled { sent: 0, waiting: 0 }); }
        let with_chip = block_on(w.offline_account())?.chip;
        if with_chip && !owner_present { return Ok(Settled { sent: 0, waiting }); }
        block_on(w.set_chip(if with_chip { self.signer()? } else { None }))?;
        let mut done = Settled { sent: 0, waiting: 0 };
        let mut result = Ok(());
        for n in open {
            let d = match block_on(w.prepare(bhram_wallet::Action::OfflineClaim { note: n.id })) { Ok(d) => d, Err(e) => { result = Err(e); break } };
            match block_on(w.confirm(&d.draft)) { Ok(_) => done.sent = done.sent.saturating_add(1), Err(WalletError::NoteUsed) => {}, Err(e) => { result = Err(e); break } }
        }
        block_on(w.set_chip(self.signer()?))?;
        result?;
        Ok(done)
    }
}
/// `waiting`: notes that need the owner in front of the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Settled { pub sent: u32, pub waiting: u32 }

#[cfg(test)]
mod tests {
    use super::*;
    fn payment(id: &str, kind: &str, amount: u64, state: PaymentState) -> WalletPayment {
        WalletPayment { id: id.into(), kind: kind.into(), to: Some("bhr1x".into()), amount, fee: 1000, state, height: None, time_ms: 5, sends: 2, node_said: Some("busy".into()), other_signs_until_ms: None }
    }
    fn entry(id: &str, kind: &str, gained: u64, lost: u64) -> HistoryEntry {
        HistoryEntry { id: id.into(), kind: kind.into(), height: 3, time_ms: 4, gained, lost, private_gained: 0, private_lost: 0, fee: 1000, with: vec!["bhr1y".into()] }
    }
    #[test]
    fn lines_show_the_net_amount_and_never_call_pending_a_failure() {
        let l = lines(vec![payment("a", "send", 7_000_000, PaymentState::Pending)], vec![entry("b", "transfer", 0, 7_001_000), entry("c", "transfer", 5, 0)]);
        assert_eq!(l.iter().map(|l| l.amount.as_str()).collect::<Vec<_>>(), ["7", "−7", "+0.000005"]);
        assert_eq!((l[0].state, l[0].title.as_str(), l[2].title.as_str()), (PaymentState::Pending, "Sent", "Received"));
    }
    #[test]
    fn private_lines_show_private_amounts() {
        let hidden = HistoryEntry { private_lost: 3_001_000, ..entry("p", "private_send", 0, 0) };
        let into = HistoryEntry { private_gained: 9_000_000, ..entry("i", "private_in", 0, 9_001_000) };
        let l = lines(vec![], vec![hidden, into]);
        assert_eq!((l[0].amount.as_str(), l[0].private, l[0].title.as_str()), ("−3", true, "Sent privately"));
        assert_eq!((l[1].amount.as_str(), l[1].private, l[1].title.as_str()), ("9", true, "Made private"));
    }
    #[test]
    fn codes_and_check_numbers() {
        use crate::{check_passcode as c, private_check_number as n};
        for good in ["4071958263", "river lamp tuesday"] { assert!(c(good).is_ok(), "{good}"); }
        for bad in ["", "123456", "1234567890", "1111111111", "password2026"] { assert!(matches!(c(bad), Err(crate::PhoneError::WeakPasscode { .. })), "{bad}"); }
        assert_eq!((n("bhr1x"), n("")), (None, None));
    }
    #[test]
    fn node_addresses() {
        use crate::node_address as n;
        assert_eq!(n(" Node.Example/ ").unwrap(), "https://node.example");
        assert_eq!(n("http://192.168.1.4:8645").unwrap(), "http://192.168.1.4:8645");
        for bad in ["", "http://node.example", "https://a:b@node.example", "https://node.example/x", "ftp://node.example", "http://192.168.1.4.evil.example", "https://a.b:0", "https://a b.c", "intranet"] {
            assert!(n(bad).is_err(), "{bad}");
        }
        use crate::proxy_address as p;
        assert_eq!(p(" socks5://LocalHost:9050 ").unwrap(), "localhost:9050");
        assert_eq!(p("127.0.0.1:1080").unwrap(), "127.0.0.1:1080");
        for bad in ["", "127.0.0.1", "127.0.0.1:0", "http://127.0.0.1:8", "a b:1", "me:secret@host.example:1"] { assert!(p(bad).is_err(), "{bad}"); }
    }
}
