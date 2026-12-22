//! What people have to act on in time: a bond that will be too small, and
//! signs that the emergency lock is coming. Told by the API, the log and
//! the command line.
use bhram_core::OwnerCommit;
use bhram_ledger::{Emergency, Ledger};
use bhram_rpc::{BondNeed, Due, LockNotice, Micro, NextMinimum};
use std::collections::BTreeMap;

const DAY_MS: u64 = 86_400_000;
const SOON_MS: u64 = 180 * DAY_MS;

/// By the validator's permanent name.
pub fn bonds(l: &Ledger) -> BTreeMap<OwnerCommit, BondNeed> {
    l.bond_outlook()
        .into_iter()
        .map(|o| {
            let next = o.next.map(|n| NextMinimum {
                minimum: Micro(n.minimum),
                short: Micro(o.next_short),
                earliest_ms: n.earliest_ms,
                about_ms: n.about_ms,
            });
            let due = due(o.bond, o.minimum, o.short, next.as_ref(), l.time_ms());
            let need = BondNeed {
                minimum: Micro(o.minimum),
                short: Micro(o.short),
                counts_until_ms: o.counts_until_ms,
                next,
                due,
            };
            (o.id, need)
        })
        .collect()
}
fn due(bond: u64, minimum: u64, short: u64, next: Option<&NextMinimum>, now: u64) -> Option<Due> {
    // Who took everything out wants nothing. A starter needs no bond yet
    // and will at the next rise.
    if bond == 0 && minimum > 0 {
        return None;
    }
    if short > 0 {
        return Some(Due::Now);
    }
    let next = next.filter(|n| n.short.0 > 0)?;
    // Not by the earliest date, which supposes a full set of validators: a
    // small network would be warned for ever. If many join, the estimate
    // moves the same day, and a week of grace follows the rise.
    next.about_ms.filter(|t| t.saturating_sub(now) <= SOON_MS).map(|_| Due::Soon)
}

/// `None` while nobody has voted for the lock and no canary was opened.
pub fn lock(l: &Ledger) -> Option<LockNotice> {
    // Asked after every block, and almost always nothing.
    if l.emergency() == &Emergency::default() {
        return None;
    }
    let bonds = l.validator_info().into_iter().filter(|v| !v.banned).map(|v| (v.id, v.bond));
    notice(l.emergency(), bonds)
}
fn notice(e: &Emergency, bonds: impl Iterator<Item = (OwnerCommit, u64)>) -> Option<LockNotice> {
    if e.votes.is_empty() && e.lock == Default::default() {
        return None;
    }
    let (mut weight, mut total) = (0u64, 0u64);
    for (id, bond) in bonds {
        total = total.saturating_add(bond);
        if e.votes.contains_key(&id) {
            weight = weight.saturating_add(bond);
        }
    }
    Some(LockNotice {
        locks_at_ms: e.lock.locks_at_ms,
        votes: u32::try_from(e.votes.len()).unwrap_or(u32::MAX),
        wanted_ms: e.votes.values().min().copied(),
        weight: Micro(weight),
        total: Micro(total),
        opened: e.lock.opened.keys().map(|c| format!("{:?} {}", c.scheme, c.index)).collect(),
    })
}

/// For the log and the command line.
pub fn bond_text(n: &BondNeed) -> Option<String> {
    let until = |t: Option<u64>, way: &str| t.map_or(String::new(), |t| format!(", {way} {}", day(t)));
    Some(match (n.due?, &n.next) {
        (Due::Now, _) => format!(
            "add {} BHRAM to the bond now: the minimum is {}{}. After that it has no seat and earns nothing",
            coins(n.short),
            coins(n.minimum),
            until(n.counts_until_ms, "and this bond counts only until")
        ),
        (Due::Soon, Some(x)) => format!(
            "add {} BHRAM to the bond in time: the minimum rises to {}{}{}",
            coins(x.short),
            coins(x.minimum),
            until(x.about_ms, "about"),
            until(Some(x.earliest_ms), "not before")
        ),
        (Due::Soon, None) => return None,
    })
}
pub fn lock_text(n: &LockNotice) -> String {
    let claim = "Claim all offline and island money now: afterwards it is lost";
    match (n.locks_at_ms, n.wanted_ms) {
        (Some(t), _) => format!("EMERGENCY LOCK from {}: only backup keys count then. {claim}", day(t)),
        (None, Some(t)) => format!(
            "{} validators with {} of {} BHRAM voted for the emergency lock from {}. {claim}",
            n.votes,
            coins(n.weight),
            coins(n.total),
            day(t)
        ),
        (None, None) => format!(
            "somebody forged a test signature ({}), so the emergency lock may come without notice. {claim}",
            n.opened.join(", ")
        ),
    }
}
fn coins(m: Micro) -> String {
    let (whole, part) = (m.0.div_euclid(1_000_000), m.0.rem_euclid(1_000_000));
    let s = format!("{whole}.{part:06}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
/// 2027-03-01 14:05 UTC. Howard Hinnant's `civil_from_days`.
fn day(ms: u64) -> String {
    let days = i64::try_from(ms.div_euclid(DAY_MS)).unwrap_or(0).saturating_add(719_468);
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let min = ms.rem_euclid(DAY_MS) / 60_000;
    format!("{y}-{m:02}-{:02} {:02}:{:02} UTC", doy - (153 * mp + 2) / 5 + 1, min / 60, min % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    const M: u64 = 1_000_000;

    #[test]
    fn dates() {
        assert_eq!(day(0), "1970-01-01 00:00 UTC");
        assert_eq!(day(951_782_400_000), "2000-02-29 00:00 UTC");
        assert_eq!(day(1_798_761_599_000), "2026-12-31 23:59 UTC");
        assert_eq!(coins(Micro(12_500_000)), "12.5");
        assert_eq!(coins(Micro(100 * M)), "100");
    }

    #[test]
    fn a_bond_is_warned_about_long_before_and_only_when_it_is_too_small() {
        let next = |short, earliest, about| NextMinimum { minimum: Micro(1000 * M), short: Micro(short), earliest_ms: earliest * DAY_MS, about_ms: Some(about * DAY_MS) };
        let due = |bond, min, short, n: NextMinimum| super::due(bond, min, short, Some(&n), 0);
        assert_eq!(due(100 * M, 100 * M, 0, next(900 * M, 80, 300)), None);
        assert_eq!(due(100 * M, 100 * M, 0, next(900 * M, 100, 170)), Some(Due::Soon));
        assert_eq!(due(100 * M, 100 * M, 0, next(900 * M, 100, 300)), None);
        assert_eq!(due(1000 * M, 100 * M, 0, next(0, 1, 2)), None);
        assert_eq!(due(50 * M, 100 * M, 50 * M, next(950 * M, 500, 900)), Some(Due::Now));
        assert_eq!(due(0, 100 * M, 100 * M, next(1000 * M, 1, 1)), None, "left");
        assert_eq!(due(0, 0, 0, next(1000 * M, 1, 1)), Some(Due::Soon), "a starter");
        let n = BondNeed { minimum: Micro(100 * M), short: Micro(0), counts_until_ms: None, next: Some(next(900 * M, 0, 1)), due: Some(Due::Soon) };
        assert_eq!(bond_text(&n).unwrap(), "add 900 BHRAM to the bond in time: the minimum rises to 1000, about 1970-01-02 00:00 UTC, not before 1970-01-01 00:00 UTC");
        assert_eq!(bond_text(&BondNeed { due: None, ..n }), None);
    }

    #[test]
    fn one_vote_is_enough_to_be_told() {
        let who = |n: u8| OwnerCommit([n; 32]);
        let bonds = || [(who(1), 100 * M), (who(2), 300 * M)].into_iter();
        let mut e = Emergency::default();
        assert_eq!(notice(&e, bonds()), None);
        e.votes.insert(who(1), 5 * DAY_MS);
        let n = notice(&e, bonds()).unwrap();
        assert_eq!((n.votes, n.weight.0, n.total.0, n.wanted_ms, n.locks_at_ms), (1, 100 * M, 400 * M, Some(5 * DAY_MS), None));
        assert!(lock_text(&n).contains("100 of 400 BHRAM voted") && lock_text(&n).contains("1970-01-06"));
        e.votes.clear();
        e.lock.locks_at_ms = Some(DAY_MS);
        assert!(lock_text(&notice(&e, bonds()).unwrap()).starts_with("EMERGENCY LOCK from 1970-01-02"));
        e.lock.locks_at_ms = None;
        e.lock.opened.insert(bhram_core::canary::Canary { scheme: bhram_core::canary::CanaryScheme::MlDsa44, index: 2 }, who(9));
        let n = notice(&e, bonds()).unwrap();
        assert_eq!(n.opened, ["MlDsa44 2"]);
        assert!(lock_text(&n).contains("without notice"));
    }
}
