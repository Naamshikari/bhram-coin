//! What people have to act on in time: a bond that will be too small, and
//! signs that the emergency lock is coming. Told by the API, the log and
//! the command line.
use bhram_core::OwnerCommit;
use bhram_ledger::{Emergency, Ledger};
use bhram_rpc::{BondNeed, Due, LockAsk, LockNotice, Micro, NextMinimum};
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
    let e = l.emergency();
    let (asks, total) = l.lock_asks();
    // A vote taken back is no sign.
    if asks.is_empty() && e.lock == Default::default() {
        return None;
    }
    Some(LockNotice {
        locks_at_ms: e.lock.locks_at_ms,
        asks: asks
            .into_iter()
            .map(|a| LockAsk { at_ms: a.at_ms, votes: a.votes, weight: Micro(a.weight) })
            .collect(),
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
    if let Some(t) = n.locks_at_ms {
        return format!("EMERGENCY LOCK from {}: only backup keys count then. {claim}", day(t));
    }
    if n.asks.is_empty() {
        return format!(
            "somebody forged a test signature ({}), so the emergency lock may come without notice. {claim}",
            n.opened.join(", ")
        );
    }
    let asks: Vec<String> = n.asks.iter().map(|a| ask_text(a, n.total)).collect();
    format!("{}. {claim}", asks.join("; "))
}
pub fn ask_text(a: &LockAsk, total: Micro) -> String {
    format!(
        "{} with {} of {} BHRAM voted for the emergency lock from {}",
        if a.votes == 1 { "one validator".to_string() } else { format!("{} validators", a.votes) },
        coins(a.weight),
        coins(total),
        day(a.at_ms)
    )
}
pub fn coins(m: Micro) -> String {
    let (whole, part) = (m.0.div_euclid(1_000_000), m.0.rem_euclid(1_000_000));
    let s = format!("{whole}.{part:06}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
/// 2027-03-01 14:05 UTC. Howard Hinnant's `civil_from_days`.
pub fn day(ms: u64) -> String {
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
    fn the_lock_in_words() {
        let ask = |at, votes, weight| LockAsk { at_ms: at * DAY_MS, votes, weight: Micro(weight * M) };
        let mut n = LockNotice { locks_at_ms: None, asks: vec![ask(5, 2, 200), ask(6, 1, 100)], total: Micro(700 * M), opened: vec![] };
        let t = lock_text(&n);
        assert!(t.contains("2 validators with 200 of 700 BHRAM voted for the emergency lock from 1970-01-06"), "{t}");
        assert!(t.contains("one validator with 100 of") && t.contains("Claim all"), "{t}");
        n.locks_at_ms = Some(DAY_MS);
        assert!(lock_text(&n).starts_with("EMERGENCY LOCK from 1970-01-02"));
        n = LockNotice { locks_at_ms: None, asks: vec![], opened: vec!["MlDsa44 2".into()], ..n };
        assert!(lock_text(&n).contains("without notice"));
    }
}
