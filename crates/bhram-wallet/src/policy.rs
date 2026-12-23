//! Safe by default: what the app says, delays or refuses before a payment.
//! See docs/SAFE-DEFAULT.md. Pure: no network, no disk, no clock.
//!
//! These rules bind who uses the app: the owner, somebody who talks the
//! owner into paying, a thief with the unlocked phone. They do not bind
//! who has the key itself. Against that the network holds the vault, by
//! the contract `pocket.bhs`.
use crate::amount;
use crate::model::{Action, Id, State, Status, Template};
use serde::{Deserialize, Serialize};

pub const DAY_MS: u64 = 24 * 3_600_000;
/// After this long without a signature the app gives the vault a sign of
/// life when its owner unlocks it. The heir may ask after 365 days.
pub const LIFE_SIGN_MS: u64 = 180 * DAY_MS;
/// Habit is read from this long, and from at least so many payments.
const HABIT_MS: u64 = 90 * DAY_MS;
const HABIT_COUNT: usize = 5;
/// Longest wait for a stranger that can be set.
pub const MAX_STRANGER_WAIT_MS: u64 = 7 * DAY_MS;

/// What the owner can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Values {
    /// The pocket: what can leave in any 24 hours without a wait.
    #[serde(with = "crate::amount::micro")] pub limit: u64,
    /// More than this to people never paid before is large.
    #[serde(with = "crate::amount::micro")] pub large: u64,
    pub stranger_wait_ms: u64,
}
impl Default for Values {
    fn default() -> Self { Self { limit: 50_000_000, large: 10_000_000, stranger_wait_ms: 30 * 60_000 } }
}

/// Safer at once, looser after 24 hours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    values: Values,
    /// When they were last set, by the chain's clock.
    #[serde(default)] set_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] next: Option<(Values, u64)>,
}
impl Rules {
    /// For a wallet that never had anything.
    pub fn first(values: Values, now_ms: u64) -> Self {
        Self { values: Values { stranger_wait_ms: values.stranger_wait_ms.min(MAX_STRANGER_WAIT_MS), ..values }, set_ms: now_ms, next: None }
    }
    /// Two copies of one wallet: what was set last counts.
    pub fn merge(&mut self, other: Self) { if other.set_ms > self.set_ms { *self = other; } }
    pub fn at(&self, now_ms: u64) -> Values {
        match self.next { Some((v, from)) if from <= now_ms => v, _ => self.values }
    }
    /// The same rules with the limit the network holds.
    pub fn with_limit(&self, limit: u64) -> Self {
        let mut r = *self;
        r.values.limit = limit;
        if let Some(n) = &mut r.next { n.0.limit = limit; }
        r
    }
    /// What is still waiting, and from when it counts.
    pub fn waiting(&self, now_ms: u64) -> Option<(Values, u64)> { self.next.filter(|n| n.1 > now_ms) }
    /// Takes the place of a change that is still waiting. Setting the
    /// present values again is how to stop one.
    pub fn change(&mut self, to: Values, now_ms: u64) {
        let to = Values { stranger_wait_ms: to.stranger_wait_ms.min(MAX_STRANGER_WAIT_MS), ..to };
        let v = self.at(now_ms);
        self.values = Values { limit: v.limit.min(to.limit), large: v.large.min(to.large),
            stranger_wait_ms: v.stranger_wait_ms.max(to.stranger_wait_ms) };
        self.set_ms = now_ms;
        self.next = (self.values != to).then(|| (to, now_ms.saturating_add(DAY_MS)));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    /// The person has to say yes to this very text.
    Confirm,
    /// Nothing is signed before `until_ms`. Until then one press stops it.
    Wait,
    Block,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub code: &'static str,
    pub level: Level,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")] pub until_ms: Option<u64>,
}
impl Notice {
    fn new(code: &'static str, level: Level, text: String) -> Self { Self { code, level, text, until_ms: None } }
    fn wait(code: &'static str, until_ms: u64, text: String) -> Self { Self { code, level: Level::Wait, text, until_ms: Some(until_ms) } }
}

/// Money that went to somebody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paid {
    /// The payment, if this wallet has it in its own list.
    pub id: Option<Id>,
    /// An address, or the number of a contract.
    pub to: String,
    pub amount: u64,
    pub at_ms: u64,
    /// Final. What is not counts for today, but makes nobody known.
    pub done: bool,
    /// It waited so long before it was signed. What waited does not use up
    /// the limit it waited for.
    pub waited_ms: u64,
}

/// What the clipboard held, while this app was in front the whole time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip { pub first: String, pub now: String }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Time of the newest certified block. Not this device's clock, which
    /// anybody who holds the unlocked phone can set.
    pub now_ms: u64,
    /// The owner's own: addresses, public and private, the vault's
    /// contract and its code. Worked out from keys, never typed in: who is
    /// here never waits. The address book is left out on purpose, or a
    /// swindler would have his address added first.
    pub home: Vec<String>,
    /// Every vault this wallet has a key of, its owner's or the recovery
    /// key, also through a wallet it took over. Only contracts that run the
    /// vault's own code. Those it owns are in `home` too; the others are
    /// not, for anybody can name a stranger's address as recovery key.
    pub vaults: Vec<Id>,
    /// Vaults it owns that are not a day old.
    pub fresh: Vec<Id>,
    /// Money locked for a shop: calls there bring it home or finish a
    /// payment that was counted when it was locked.
    pub locks: Vec<Id>,
    pub paid: Vec<Paid>,
    /// Already usable without internet, with everything that backs it.
    pub offline: u64,
    pub clip: Option<Clip>,
    /// This very action has been waiting since then.
    pub waiting_since_ms: Option<u64>,
}

fn same(a: &str, b: &str) -> bool { a.eq_ignore_ascii_case(b) }
fn known_as_home(home: &[String], a: &str) -> bool { home.iter().any(|h| same(h, a)) }

/// Whom a vault's `spend` or `ask` pays: the values after the amount. A
/// safe is known by its number, as for a payment straight into it.
fn paid_to(v: &[String]) -> String {
    match v.get(1).and_then(|d| crate::savings::door_of(d)) {
        Some(safe) => safe.to_string(),
        None => v.first().map(|a| a.trim_start_matches('@').to_string()).unwrap_or_default(),
    }
}
/// Who gets how much, as far as the money leaves the owner's hands.
/// `total`: what the preview says leaves the wallet.
fn outlay(action: &Action, total: u64, vaults: &[Id]) -> (Vec<String>, u64) {
    match action {
        Action::Send { to, amount, .. } | Action::PrivateSend { to, amount, .. }
        | Action::PrivateOut { to: Some(to), amount } => (vec![to.clone()], *amount),
        Action::LockUp { template, amount, .. } => (match template {
            Template::Timelock { to, .. } | Template::Hashlock { to, .. } | Template::Allowance { to, .. } => vec![to.clone()],
            Template::MultiKey { members, .. } => members.clone(),
        }, *amount),
        Action::Release { to: Some(to), how, .. } => (vec![to.clone()],
            if let crate::model::Unlock::Draw { amount } = how { *amount } else { total }),
        // The vault's own rules hold for the rest of its calls.
        Action::ProgramCall { contract, call, values, .. } if vaults.contains(contract) && call != "deposit" => match (call.as_str(), values.as_slice()) {
            ("spend", [n, to @ ..]) => (vec![paid_to(to)],
                n.trim().strip_suffix("BHRAM").and_then(|n| amount::parse(n.trim()).ok()).unwrap_or(u64::MAX)),
            _ => (Vec::new(), 0),
        },
        Action::ProgramCall { contract, .. } => (vec![contract.to_string()], total),
        // Locked for a shop: the shop is who is paid.
        Action::ProgramStart { package, .. } => (vec![crate::armed::shop(action).unwrap_or_else(|| package.to_string())], total),
        // What an asset is worth nobody here knows.
        Action::AssetSend { to, .. } => (vec![to.clone()], 0),
        _ => (Vec::new(), 0),
    }
}

/// Everything this wallet paid, from its own list and, after a restore,
/// from the chain's history.
pub fn paid(st: &State, vaults: &[Id]) -> Vec<Paid> {
    let mut out = Vec::new();
    for p in &st.payments {
        let (at_ms, done) = match p.status {
            Status::Final { time_ms, .. } | Status::Settling { until_ms: time_ms } => (time_ms, true),
            // It can still happen, and this device's clock is no witness.
            Status::Pending => (st.chain_ms, false),
            _ => continue,
        };
        let (to, amount) = outlay(&p.action, p.input_total.saturating_sub(p.change).saturating_sub(p.fee), vaults);
        out.extend(to.into_iter().map(|to| Paid { id: Some(p.id), to, amount, at_ms, done, waited_ms: 0 }));
    }
    for t in &st.history {
        let amount = t.sent.saturating_sub(t.received).saturating_sub(t.fee);
        if amount == 0 || st.payments.iter().any(|p| p.id == t.id) { continue; }
        out.extend(t.with.iter().cloned().chain(t.contracts.iter().map(Id::to_string))
            .map(|to| Paid { id: None, to, amount, at_ms: t.time_ms, done: true, waited_ms: 0 }));
    }
    out
}

/// Paid before, and longer ago than a day: the small test payment that a
/// swindler asks for first does not open the door.
fn is_known(f: &Facts, to: &str) -> bool {
    f.paid.iter().any(|p| p.done && same(&p.to, to) && p.at_ms.saturating_add(DAY_MS) <= f.now_ms)
}
fn today(f: &Facts) -> impl Iterator<Item = &Paid> {
    f.paid.iter().filter(|p| !known_as_home(&f.home, &p.to) && p.at_ms.saturating_add(DAY_MS) > f.now_ms)
}
/// A payment to a group counts once for each member: too much rather than
/// too little.
/// Used up of the pocket in the last 24 hours.
pub fn spent_today(f: &Facts) -> u64 { sum(today(f).filter(|p| p.waited_ms < DAY_MS)) }
fn sum<'a>(l: impl Iterator<Item = &'a Paid>) -> u64 { l.fold(0, |a, p| a.saturating_add(p.amount)) }

/// Two addresses that look alike where people look: the same three letters
/// at the start, after the part that is always alike, and at the end. By
/// chance that is one in 2^30.
fn alike(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
    let ends = |s: &str| -> Option<(String, String)> {
        let body = s.strip_prefix("bhr1")?;
        let n = body.chars().count();
        (n > 20).then(|| (body.chars().skip(2).take(3).collect(), body.chars().skip(n.saturating_sub(3)).collect()))
    };
    a != b && ends(&a).is_some_and(|x| ends(&b) == Some(x))
}

/// Money into a vault of one's own that is new: some swindlers have their
/// victim make the vault, with the swindler's address for recovery, and
/// then press `rescue`, which never waits.
fn new_vault<'a>(action: &'a Action, f: &Facts) -> Option<Option<&'a str>> {
    match action {
        Action::ProgramStart { package, values, .. } if known_as_home(&f.home, &package.to_string()) =>
            Some(values.get(1).map(|r| r.trim_start_matches('@'))),
        Action::ProgramCall { contract, call, .. } if call == "deposit" && f.fresh.contains(contract) => Some(None),
        _ => None,
    }
}
/// Coins into a contract that has an address people pay to.
fn pays_in(a: &Action) -> bool { matches!(a, Action::ProgramCall { call, .. } if call == "deposit") }
/// The one receiver, for a list of what waits.
pub fn receiver(action: &Action) -> Option<String> {
    match action {
        Action::ProgramStart { values, .. } => values.get(1).map(|r| r.trim_start_matches('@').to_string()),
        Action::ProgramCall { call, values, .. } if (call == "spend" || call == "ask") && values.len() > 1 => match values.get(2).and_then(|d| crate::savings::door_of(d)) {
            Some(safe) => bhram_core::contract_text(&safe.0).ok(),
            None => values.get(1).map(|r| r.trim_start_matches('@').to_string()),
        },
        Action::ProgramCall { contract, .. } if pays_in(action) => bhram_core::contract_text(&contract.0).ok(),
        a => match outlay(a, 0, &[]).0.as_slice() { [one] => Some(one.clone()), _ => None },
    }
}

/// Calls that race a thief. Nothing here ever delays or comments them.
fn protects(action: &Action, vaults: &[Id]) -> bool {
    match action {
        Action::Cancel { .. } | Action::CancelRecovery {} | Action::Recover { .. } => true,
        Action::ProgramCall { contract, call, .. } => vaults.contains(contract)
            && ["refuse", "refuse_fetch", "rescue", "take_request_back", "alive", "fetch", "agree"].contains(&call.as_str()),
        _ => false,
    }
}

/// What to show before this action, the most serious first. `Wait` and
/// `Block` must be refused by `confirm`, or the rule is only a text.
pub fn check(action: &Action, total: u64, f: &Facts, rules: &Rules) -> Vec<Notice> {
    if protects(action, &f.vaults) || matches!(action, Action::ProgramCall { contract, .. } if f.locks.contains(contract)) { return Vec::new(); }
    let (v, bh) = (rules.at(f.now_ms), amount::format);
    let mut out = Vec::new();
    if matches!(action, Action::OfflineDeposit { .. } | Action::IslandLock { .. }) && f.offline.saturating_add(total) > v.limit {
        out.push(Notice::new("offline_over_pocket", Level::Block, format!(
            "Money for paying without internet belongs to your pocket. With this it would be {} BHRAM, and your pocket is {}.",
            bh(f.offline.saturating_add(total)), bh(v.limit))));
    }
    if let Some(recovery) = new_vault(action, f) {
        let until = f.waiting_since_ms.unwrap_or(f.now_ms).saturating_add(v.stranger_wait_ms);
        if total > v.large && until > f.now_ms && !recovery.is_some_and(|r| is_known(f, r)) {
            out.push(Notice::wait("new_vault", until, format!(
                "Everything in a vault can go to its recovery address at once. Be sure that wallet is yours and nobody told you to use it. \
                 A first sum this large waits {} minutes, and you can stop it until then.", v.stranger_wait_ms.div_ceil(60_000))));
        }
    }
    let (to, amount) = outlay(action, total, &f.vaults);
    let to: Vec<String> = to.into_iter().filter(|a| !known_as_home(&f.home, a)).collect();
    let since = f.waiting_since_ms.unwrap_or(f.now_ms);
    if !to.is_empty() && amount > 0 {
        let day = spent_today(f).saturating_add(amount);
        if day > v.limit {
            let until = since.saturating_add(DAY_MS);
            if until > f.now_ms {
                out.push(Notice::wait("over_pocket", until, format!(
                    "This is more than your pocket of {} BHRAM for 24 hours. It waits 24 hours, and you can stop it until then.", bh(v.limit))));
            }
        }
    }
    let ask = matches!(action, Action::ProgramCall { contract, call, .. } if f.vaults.contains(contract) && call == "ask");
    let to = if ask { asked_for(action).filter(|a| !known_as_home(&f.home, a)).into_iter().collect() } else { to };
    let strangers: Vec<&String> = to.iter().filter(|a| !is_known(f, a)).collect();
    if !strangers.is_empty() {
        let who = if matches!(action, Action::ProgramStart { .. } | Action::ProgramCall { .. }) && !ask && !pays_in(action) { "contract" } else { "address" };
        // All strangers of a day together, or ten small payments would do
        // what one large one may not.
        let day = sum(today(f).filter(|p| p.waited_ms == 0 && !is_known(f, &p.to))).saturating_add(amount);
        let until = since.saturating_add(v.stranger_wait_ms);
        if amount > 0 && day > v.large && until > f.now_ms {
            out.push(Notice::wait("stranger", until, format!(
                "You have never paid this {who} before. A first payment this large waits {} minutes, and you can stop it until then. \
                 If somebody is on the phone telling you to hurry, hang up.", v.stranger_wait_ms.div_ceil(60_000))));
        } else {
            out.push(Notice::new("new_payee", Level::Info, format!("You have never paid this {who} before.")));
        }
        if strangers.iter().any(|a| f.paid.iter().any(|p| same(&p.to, a))) {
            out.push(Notice::new("after_test", Level::Confirm,
                "Your first payment there is less than a day old. Swindlers ask for a small one first, to win trust.".into()));
        }
        if let Some(k) = f.paid.iter().find(|p| strangers.iter().any(|a| alike(a, &p.to))) {
            out.push(Notice::new("looks_alike", Level::Confirm, format!(
                "This address looks like {}, which you have paid, but it is another one. Someone may have made it to deceive you.", k.to)));
        }
    }
    if let Some(c) = &f.clip {
        let seen = c.first.trim().trim_start_matches("bhram:");
        if seen.starts_with("bhr") && !same(seen, c.now.trim()) && to.iter().any(|a| c.now.contains(a.as_str())) {
            out.push(Notice::new("clipboard_changed", Level::Confirm, format!(
                "The copied address changed by itself. First it was {seen}. A program on this device may be swapping addresses.")));
        }
    }
    let habit: Vec<u64> = f.paid.iter().filter(|p| p.done && !known_as_home(&f.home, &p.to) && p.at_ms.saturating_add(HABIT_MS) > f.now_ms)
        .map(|p| p.amount).collect();
    if let Some(most) = habit.iter().max().filter(|_| habit.len() >= HABIT_COUNT) {
        if amount > most.saturating_mul(3) {
            out.push(Notice::new("above_habit", Level::Confirm, format!(
                "This is far more than you usually pay. Your largest payment in the last 90 days was {} BHRAM.", bh(*most))));
        }
    }
    out.sort_by_key(|n| core::cmp::Reverse(n.level));
    out
}
fn asked_for(action: &Action) -> Option<String> {
    let Action::ProgramCall { values, .. } = action else { return None };
    values.get(1..).filter(|v| !v.is_empty()).map(paid_to)
}

/// For the line "Somebody with this phone and its key can take at most ...
/// now". `free`: ordinary and private money. `left`: of the vault's pocket.
pub fn within_reach(free: u64, offline: u64, left: u64) -> u64 { free.saturating_add(offline).saturating_add(left) }

/// Ordinary money a wallet with a pocket contract keeps for fees.
pub const KEEP: u64 = 2_000_000;
/// What goes into the pocket contract by itself: all but `KEEP`, once that
/// is worth a fee.
pub fn to_pocket(free: u64) -> Option<u64> {
    free.checked_sub(KEEP).filter(|over| *over >= KEEP / 2)
}

/// Ordinary money that should go into the vault: what is over the pocket,
/// once that is at least a tenth of it, so that no fee is paid for crumbs.
/// Incoming money lands outside the vault, so this is asked at every
/// refresh.
pub fn to_vault(free: u64, offline: u64, limit: u64) -> Option<u64> {
    let over = free.saturating_add(offline).saturating_sub(limit).min(free);
    (over > 0 && over >= limit.div_ceil(10)).then_some(over)
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_000 * DAY_MS;
    const B: u64 = 1_000_000;
    /// An address-like text with these letters where people look.
    fn addr(start: &str, end: &str) -> String { format!("bhr1qz{start}{}{end}", "m".repeat(40)) }
    fn send(to: &str, n: u64) -> Action { Action::Send { to: to.into(), amount: n * B, note: None } }
    fn old(to: &str, n: u64, days: u64) -> Paid { Paid { id: None, waited_ms: 0, to: to.into(), amount: n * B, at_ms: NOW - days * DAY_MS, done: true } }
    fn facts(paid: Vec<Paid>) -> Facts { Facts { now_ms: NOW, home: vec!["bhr1me".into(), Id([7; 32]).to_string()], vaults: vec![Id([7; 32]), Id([6; 32])], paid, ..Facts::default() } }
    fn codes(a: &Action, f: &Facts) -> Vec<&'static str> { check(a, a.amount(), f, &Rules::default()).iter().map(|n| n.code).collect() }
    fn vault(call: &str, values: &[&str]) -> Action {
        Action::ProgramCall { contract: Id([7; 32]), call: call.into(), values: values.iter().map(|v| v.to_string()).collect(), budget: None, slip_bps: 0, with: vec![] }
    }

    #[test]
    fn a_large_first_payment_waits_half_an_hour_and_then_goes() {
        let (a, mut f) = (send("bhr1new", 11), facts(vec![]));
        let n = check(&a, 11 * B, &f, &Rules::default());
        assert_eq!((n[0].code, n[0].level, n[0].until_ms), ("stranger", Level::Wait, Some(NOW + 30 * 60_000)));
        f.waiting_since_ms = Some(NOW);
        f.now_ms += 30 * 60_000 - 1;
        assert_eq!(codes(&a, &f), ["stranger"]);
        f.now_ms += 1;
        assert_eq!(codes(&a, &f), ["new_payee"]);
        assert_eq!(codes(&send("bhr1new", 10), &facts(vec![])), ["new_payee"]);
        assert!(codes(&send("bhr1me", 40), &facts(vec![])).is_empty());
    }

    #[test]
    fn who_was_paid_before_does_not_wait_but_a_test_payment_opens_nothing() {
        assert!(codes(&send("bhr1shop", 40), &facts(vec![old("BHR1SHOP", 1, 2)])).is_empty());
        let mut test = old("bhr1new", 1, 0);
        assert_eq!(codes(&send("bhr1new", 11), &facts(vec![test.clone()])), ["stranger", "after_test"]);
        // Not final: it makes nobody known, however old.
        (test.done, test.at_ms) = (false, NOW - 9 * DAY_MS);
        assert!(codes(&send("bhr1new", 11), &facts(vec![test])).contains(&"stranger"));
    }

    #[test]
    fn small_pieces_and_many_addresses_are_added_up() {
        let f = facts(vec![old("bhr1a", 5, 0), old("bhr1b", 5, 0)]);
        assert_eq!(codes(&send("bhr1c", 1), &f), ["stranger"]);
        assert_eq!(codes(&send("bhr1c", 1), &facts(vec![old("bhr1a", 5, 1), old("bhr1b", 5, 1)])), ["new_payee"]);
    }

    #[test]
    fn more_than_the_pocket_waits_a_day_also_for_friends() {
        let f = facts(vec![old("bhr1shop", 1, 3), old("bhr1shop", 20, 0)]);
        assert!(codes(&send("bhr1shop", 30), &f).is_empty());
        let n = check(&send("bhr1shop", 31), 31 * B, &f, &Rules::default());
        assert_eq!((n[0].code, n[0].until_ms), ("over_pocket", Some(NOW + DAY_MS)));
        // Into the own vault as much as there is.
        assert!(codes(&vault("deposit", &["900.0 BHRAM"]), &f).is_empty());
        assert_eq!(codes(&vault("spend", &["31.0 BHRAM", "@bhr1shop"]), &f), ["over_pocket"]);
        assert!(codes(&vault("spend", &["30.0 BHRAM", "@bhr1shop"]), &f).is_empty());
        // Another vault is known by its number, not by who gets the coins.
        let safe = crate::savings::door(Some(Id([6; 32])));
        let known = facts(vec![old(&Id([6; 32]).to_string(), 1, 3)]);
        assert!(codes(&vault("spend", &["20.0 BHRAM", "@bhr1x", &safe]), &known).is_empty());
        assert_eq!(codes(&vault("spend", &["20.0 BHRAM", "@bhr1x", &crate::savings::door(None)]), &known), ["stranger"]);
        assert_eq!(codes(&vault("ask", &["900.0 BHRAM", "@bhr1x", &safe]), &facts(vec![old("bhr1x", 50, 3)])), ["new_payee"]);
        // What cannot be read counts as everything.
        assert_eq!(codes(&vault("spend", &["x", "@bhr1shop"]), &f), ["over_pocket"]);
    }

    #[test]
    fn nothing_stands_in_the_way_of_a_stop() {
        let mut f = facts(vec![old("bhr1a", 50, 0)]);
        f.clip = Some(Clip { first: "bhr1x".into(), now: "bhr1y".into() });
        for c in ["refuse", "refuse_fetch", "rescue", "take_request_back", "alive", "fetch"] { assert!(codes(&vault(c, &[]), &f).is_empty(), "{c}"); }
        assert!(codes(&vault("agree", &["@bhr1y"]), &f).is_empty());
        assert!(codes(&Action::CancelRecovery {}, &f).is_empty() && codes(&Action::Cancel { payment: Id([1; 32]) }, &f).is_empty());
        // A vault of which this wallet only holds the recovery key: saying no
        // is free, putting money in is a payment to a stranger.
        let theirs = |call: &str| Action::ProgramCall { contract: Id([6; 32]), call: call.into(), values: vec!["20.0 BHRAM".into()], budget: None, slip_bps: 0, with: vec![] };
        assert!(codes(&theirs("refuse"), &f).is_empty() && codes(&theirs("fetch"), &f).is_empty());
        let n = check(&theirs("deposit"), 20 * B, &facts(vec![]), &Rules::default());
        assert_eq!((n[0].code, n[0].level), ("stranger", Level::Wait));
        // Another contract with the same words is not the vault.
        let other = Action::ProgramCall { contract: Id([8; 32]), call: "rescue".into(), values: vec![], budget: None, slip_bps: 0, with: vec![] };
        assert!(!check(&other, 20 * B, &f, &Rules::default()).is_empty());
        // The vault waits a day by itself; the person only learns who it is for.
        assert_eq!(codes(&vault("ask", &["900.0 BHRAM", "@bhr1y"]), &facts(vec![old("bhr1a", 50, 0)])), ["new_payee"]);
    }

    #[test]
    fn a_new_vault_waits_like_a_stranger() {
        let start = |r: &str| Action::ProgramStart { package: Id([5; 32]), assets: vec![], values: vec!["@bhr1me".into(), format!("@{r}"), "20.0 BHRAM".into()], budget: None, with: vec![] };
        let mut f = facts(vec![old("bhr1cold", 1, 3)]);
        f.home.push(Id([5; 32]).to_string());
        let says = |a: &Action, n: u64, f: &Facts| check(a, n * B, f, &Rules::default()).iter().map(|n| n.code).collect::<Vec<_>>();
        assert_eq!((says(&start("bhr1new"), 20, &f), says(&start("bhr1new"), 9, &f)), (vec!["new_vault"], vec![]));
        assert!(says(&start("bhr1cold"), 20, &f).is_empty());
        assert!(says(&vault("deposit", &[]), 900, &f).is_empty());
        f.fresh = vec![Id([7; 32])];
        assert_eq!(says(&vault("deposit", &[]), 900, &f), ["new_vault"]);
        assert!(says(&vault("rescue", &[]), 900, &f).is_empty());
    }

    #[test]
    fn what_waited_does_not_use_up_the_limit() {
        let mut p = old("bhr1shop", 900, 0);
        p.waited_ms = DAY_MS;
        let f = facts(vec![old("bhr1shop", 1, 3), p.clone()]);
        assert_eq!(spent_today(&f), 0);
        assert!(!codes(&send("bhr1shop", 50), &f).contains(&"over_pocket"));
        p.waited_ms = 30 * 60_000;
        assert_eq!(codes(&send("bhr1shop", 1), &facts(vec![old("bhr1shop", 1, 3), p])), ["over_pocket"]);
    }

    #[test]
    fn hints_name_what_is_wrong() {
        let (friend, fake) = (addr("abc", "xyz"), addr("abc", "xyz").replacen("mmm", "ppp", 1));
        let f = facts(vec![old(&friend, 1, 9)]);
        assert!(codes(&send(&fake, 1), &f).contains(&"looks_alike"));
        assert!(!codes(&send(&addr("abd", "xyz"), 1), &f).contains(&"looks_alike"));
        assert!(codes(&send(&friend, 1), &f).is_empty());

        let mut f = facts(vec![old(&friend, 1, 9), old(&fake, 1, 9)]);
        f.clip = Some(Clip { first: friend.clone(), now: fake.clone() });
        assert_eq!(codes(&send(&fake, 1), &f), ["clipboard_changed"]);
        // Typed or scanned, whatever the clipboard does.
        assert!(codes(&send(&friend, 1), &f).is_empty());

        let few: Vec<Paid> = (2..6).map(|d| old("bhr1shop", 5, d)).collect();
        assert!(codes(&send("bhr1shop", 16), &facts(few.clone())).is_empty(), "four payments are no habit");
        let more = [few, vec![old("bhr1shop", 5, 7)]].concat();
        assert_eq!(codes(&send("bhr1shop", 16), &facts(more.clone())), ["above_habit"]);
        assert!(codes(&send("bhr1shop", 15), &facts(more)).is_empty());
    }

    #[test]
    fn offline_money_is_pocket() {
        let mut f = facts(vec![]);
        f.offline = 30 * B;
        assert!(codes(&Action::OfflineDeposit { amount: 20 * B }, &f).is_empty());
        assert_eq!(codes(&Action::OfflineDeposit { amount: 21 * B }, &f), ["offline_over_pocket"]);
    }

    #[test]
    fn safer_at_once_looser_after_a_day() {
        let mut r = Rules::default();
        let v = r.at(NOW);
        r.change(Values { limit: 900 * B, large: 2 * B, stranger_wait_ms: 1 }, NOW);
        assert_eq!(r.at(NOW), Values { large: 2 * B, ..v });
        assert_eq!(r.at(NOW + DAY_MS - 1).limit, v.limit);
        assert_eq!(r.at(NOW + DAY_MS), Values { limit: 900 * B, large: 2 * B, stranger_wait_ms: 1 });
        // Stopped by setting what counts now.
        let mut s = r;
        s.change(r.at(NOW + 5), NOW + 5);
        assert_eq!((s.waiting(NOW + 6), s.at(NOW + 9 * DAY_MS).limit), (None, v.limit));
        // A second step counts from the first one that is due.
        r.change(Values { limit: 100 * B, ..r.at(NOW + DAY_MS) }, NOW + DAY_MS);
        assert_eq!((r.at(NOW + DAY_MS).limit, r.waiting(NOW + DAY_MS)), (100 * B, None));
        r.change(Values { stranger_wait_ms: u64::MAX, ..v }, NOW);
        assert_eq!(r.at(NOW).stranger_wait_ms, MAX_STRANGER_WAIT_MS);
    }

    #[test]
    fn what_a_thief_reaches_and_what_belongs_in_the_vault() {
        assert_eq!(within_reach(10 * B, 5 * B, 30 * B), 45 * B);
        assert_eq!((to_pocket(2 * B), to_pocket(3 * B - 1), to_pocket(3 * B), to_pocket(0)), (None, None, Some(B), None));
        assert_eq!((to_vault(54 * B, 0, 50 * B), to_vault(55 * B, 0, 50 * B), to_vault(40 * B, 30 * B, 50 * B)), (None, Some(5 * B), Some(20 * B)));
        assert_eq!(to_vault(3 * B, 90 * B, 50 * B), None, "too little ordinary money to be worth a fee");
    }

    /// The same waits as in the contract the network runs.
    #[test]
    fn the_contract_says_the_same() {
        let (_, s) = bhram_lang::TEMPLATES.iter().find(|t| t.0 == "pocket").unwrap();
        assert!(s.contains("const DAY: Int = 24 hours;") && s.contains("const SILENCE: Int = 365 days;"));
        const { assert!(LIFE_SIGN_MS < 365 * DAY_MS) };
        let c = bhram_lang::compile(s).unwrap();
        for a in ["spend", "ask", "refuse", "refuse_fetch", "rescue", "take_request_back", "alive", "fetch", "agree", "deposit"] {
            assert!(c.package.action(a).is_some(), "{a}");
        }
    }
}
