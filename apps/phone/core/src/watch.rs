//! What a phone can notice while the wallet is locked or the app is closed.
//! There is no server that pushes anything: the phone asks its own node now
//! and then, when the system lets it, and remembers dates by itself.
use crate::{NodeLink, PhoneError, PhoneWallet, Result};
use crate::route::Link;
use bhram_wallet::island::SaleState;
use bhram_wallet::node::HttpChain;
use bhram_wallet::offline::Role;
use bhram_wallet::wallet::{News, Watch};
use bhram_wallet::{amount, Status};
use pollster::block_on;
use std::sync::Arc;

/// For the notification centre. `id` is the same for the same event.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PhoneNotice { pub id: String, pub title: String, pub text: String }
/// To be shown at a time of its own, without asking anybody.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Reminder { pub at_ms: u64, pub notice: PhoneNotice }
#[derive(Clone, Debug, uniffi::Record)]
pub struct WatchResult { /** Keep it for the next look. */ pub list: String, pub notices: Vec<PhoneNotice> }

fn told(n: &News, date: impl Fn(u64) -> String) -> PhoneNotice {
    let short = |a: &str| crate::short_address(a);
    match n {
        News::Paid { micro } => PhoneNotice { id: "paid".into(), title: "You were paid".into(), text: format!("{} BHRAM arrived.", amount::format(*micro)) },
        News::TakenOver { new_owner, at_ms } => PhoneNotice { id: "taken".into(), title: "Someone is taking your wallet over".into(),
            text: format!("On {} everything in it passes to {}. Not you? Open BHRAM and stop it.", date(*at_ms), short(new_owner)) },
        News::VaultLeaving { vault, micro, to, ready_ms, by_recovery } => PhoneNotice { id: format!("vault-{vault}"), title: "Coins are leaving your vault".into(),
            text: format!("{} BHRAM leave for {} on {}{}. Not you? Open BHRAM and say no.", amount::format(*micro), short(to), date(*ready_ms), if *by_recovery { ", asked for by the recovery key" } else { "" }) },
    }
}
/// The app writes a date in the person's own way.
#[uniffi::export(with_foreign)]
pub trait DateWriter: Send + Sync { fn date(&self, ms: u64) -> String; }

/// One look, without the wallet's keys. `list`: from `watch_list` or the last
/// look. Asks the node directly: do not call it while Tor is chosen.
#[uniffi::export]
pub fn watch_look(node: Arc<dyn NodeLink>, genesis: &str, list: &str, dates: Arc<dyn DateWriter>) -> Result<WatchResult> {
    let mut w: Watch = serde_json::from_str(list).map_err(|_| PhoneError::Transfer { text: "The list to watch cannot be read.".into() })?;
    let news = block_on(w.look(&HttpChain::new(Link::new(node), crate::genesis_of(genesis)?)))?;
    Ok(WatchResult { notices: news.iter().map(|n| told(n, |ms| dates.date(ms))).collect(), list: write(&w)? })
}
fn write(w: &Watch) -> Result<String> { serde_json::to_string(w).map_err(crate::broken) }

/// Twice: in the middle of the time that is left, and an hour before.
fn twice(id: &str, now: u64, end: u64, text: String) -> Vec<Reminder> {
    if end <= now { return Vec::new(); }
    let left = end.saturating_sub(now);
    let mut at = vec![now.saturating_add(left / 2)];
    if left > 3 * 3_600_000 { at.push(end.saturating_sub(3_600_000)); }
    at.into_iter().enumerate().map(|(i, at_ms)| Reminder { at_ms, notice: PhoneNotice { id: format!("due-{id}-{i}"), title: "Go online to keep your money".into(), text: text.clone() } }).collect()
}

#[uniffi::export]
impl PhoneWallet {
    /// What `watch_look` needs. No keys and no words, but the address: keep
    /// it on this phone, out of backups.
    pub fn watch_list(&self) -> Result<String> { write(&self.w()?.watch_list()?) }
    /// Dates that matter also without any network: received offline and
    /// island money is lost if nobody shows it to the network in time.
    pub fn reminders(&self, now_ms: u64, dates: Arc<dyn DateWriter>) -> Result<Vec<Reminder>> {
        let mut w = self.w()?;
        let mut out = Vec::new();
        for n in block_on(w.offline_info())?.notes.into_iter().filter(|n| n.role == Role::Received && n.status == Status::Bonded) {
            out.extend(twice(&n.id.to_string(), now_ms, n.claim_before_ms, format!("{} BHRAM received offline are worth nothing after {}. Open BHRAM with internet.", amount::format(n.value), dates.date(n.claim_before_ms))));
        }
        for s in block_on(w.island_sales())?.into_iter().filter(|s| matches!(s.state, SaleState::IslandFinal | SaleState::Bonded | SaleState::UnknownIsland)) {
            let Some(end) = s.claim_before_ms else { continue };
            out.extend(twice(&s.id.to_string(), now_ms, end, format!("{} BHRAM from an island go back after {}. Open BHRAM with internet.", amount::format(s.amount), dates.date(end))));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DeviceError;
    #[test]
    fn reminders_come_before_the_end() {
        const H: u64 = 3_600_000;
        let at = |now, end| twice("n", now, end, String::new()).iter().map(|r| r.at_ms).collect::<Vec<_>>();
        assert_eq!((at(0, 10 * H), at(0, 2 * H), at(5, 5)), (vec![5 * H, 9 * H], vec![H], vec![]));
        let n = told(&News::VaultLeaving { vault: bhram_wallet::Id([1; 32]), micro: 2_500_000, to: "bhr1z".into(), ready_ms: 7, by_recovery: true }, |ms| format!("day {ms}"));
        assert_eq!(n.text, "2.5 BHRAM leave for bhr1z on day 7, asked for by the recovery key. Not you? Open BHRAM and say no.");
    }
    #[test]
    fn a_broken_list_is_an_error() {
        struct N; impl NodeLink for N { fn get(&self, _: String) -> core::result::Result<crate::NodeReply, DeviceError> { Err(DeviceError::Failed { reason: "x".into() }) } fn post(&self, _: String, _: String) -> core::result::Result<crate::NodeReply, DeviceError> { Err(DeviceError::Failed { reason: "x".into() }) } }
        impl DateWriter for N { fn date(&self, _: u64) -> String { String::new() } }
        assert!(watch_look(Arc::new(N), &"11".repeat(32), "{}", Arc::new(N)).is_err());
    }
}
