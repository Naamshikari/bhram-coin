//! Issue and splitting, in integers only.

use crate::error::{Error, Result};
use crate::params::*;

/// What one epoch may issue. `carry` is the exact remainder of the
/// division, passed on to the next epoch, so nothing is lost to
/// rounding and nothing is ever rounded up.
pub fn epoch_pool(issued: u64, epoch_ms: u64, carry: u128) -> Result<(u64, u128)> {
    const DIVISOR: u128 = BPS as u128 * YEAR_MS as u128;
    let remaining = SUPPLY_CAP_MICRO
        .checked_sub(issued)
        .ok_or(Error::Supply("issued more than the cap"))?;
    let raw = (remaining as u128)
        .checked_mul(EMISSION_ANNUAL_BPS as u128)
        .and_then(|x| x.checked_mul(epoch_ms as u128))
        .and_then(|x| x.checked_add(carry))
        .ok_or(Error::Overflow)?;
    let pool = raw / DIVISOR;
    if pool >= remaining as u128 {
        return Ok((remaining, 0));
    }
    Ok((pool as u64, raw % DIVISOR))
}

/// `bps` of an amount, rounded down.
pub fn share(amount: u64, bps: u64) -> u64 {
    // bps <= 10_000 at every call, so the result fits.
    (amount as u128 * bps.min(10_000) as u128 / 10_000) as u64
}

/// The part of an epoch pool that may be paid with `bonded` validators:
/// one seventh for each, all of it from seven on. The rest is never
/// issued for that epoch.
///
/// The ledger counts bonds, not people. One person with seven keys and
/// seven minimum bonds counts as seven; no rule on a chain can tell.
pub fn open_part(pool: u64, bonded: usize) -> u64 {
    let full = crate::params::FULL_PAYOUT_MIN_VALIDATORS as u128;
    let n = (bonded as u128).min(full);
    // At most `pool`, so the result fits.
    (u128::from(pool) * n / full) as u64
}

/// Split `pool` in proportion to `weights`. Shares add up to exactly
/// `pool` (or to 0 when nobody has weight). Leftover micro-units go one
/// each to the largest remainders, ties to the earlier entry.
pub fn split(pool: u64, weights: &[u64]) -> Vec<u64> {
    let total: u128 = weights.iter().map(|w| *w as u128).sum();
    if total == 0 || pool == 0 {
        return vec![0; weights.len()];
    }
    let mut rows: Vec<(usize, u64, u128)> = weights
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let n = pool as u128 * *w as u128;
            (i, (n / total) as u64, n % total)
        })
        .collect();
    let given: u64 = rows.iter().map(|r| r.1).sum();
    let mut left = pool - given;
    rows.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    for r in rows.iter_mut() {
        if left == 0 {
            break;
        }
        r.1 += 1;
        left -= 1;
    }
    rows.sort_by_key(|r| r.0);
    rows.into_iter().map(|r| r.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
    }

    #[test]
    fn split_is_exact_and_fair() {
        let mut r = Rng(1);
        for _ in 0..20_000 {
            let n = (r.next() % 12) as usize;
            let w: Vec<u64> = (0..n).map(|_| r.next() % 1_000).collect();
            let pool = r.next() % 1_000_000;
            let s = split(pool, &w);
            let total: u64 = w.iter().sum();
            assert_eq!(s.iter().sum::<u64>(), if total == 0 { 0 } else { pool });
            for (a, b) in s.iter().zip(&w) {
                let exact = if total == 0 {
                    0
                } else {
                    (pool as u128 * *b as u128 / total as u128) as u64
                };
                assert!(*a == exact || *a == exact + 1);
            }
        }
    }

    #[test]
    fn the_first_year_issues_just_under_3_69_percent() {
        let (mut issued, mut carry) = (0u64, 0u128);
        for _ in 0..365 * 24 {
            let (p, c) = epoch_pool(issued, 3_600_000, carry).unwrap();
            issued += p;
            carry = c;
        }
        let simple = share(SUPPLY_CAP_MICRO, EMISSION_ANNUAL_BPS);
        assert!(issued < simple && issued > simple / 100 * 98, "{issued}");
    }

    /// Hourly epochs for 2,000 years: never above the cap, never falling.
    #[test]
    fn two_thousand_years_never_pass_the_cap() {
        let (mut issued, mut carry) = (0u64, 0u128);
        for _ in 0..2_000u64 * 365 * 24 {
            let (p, c) = epoch_pool(issued, 3_600_000, carry).unwrap();
            issued = issued.checked_add(p).unwrap();
            assert!(issued <= SUPPLY_CAP_MICRO);
            carry = c;
        }
        println!("issued after 2000 years: {issued} of {SUPPLY_CAP_MICRO} micro");
    }

    #[test]
    fn extreme_inputs_stay_inside_the_cap() {
        assert_eq!(epoch_pool(SUPPLY_CAP_MICRO, u64::MAX, 0).unwrap().0, 0);
        assert!(epoch_pool(SUPPLY_CAP_MICRO + 1, 1, 0).is_err());
        let mut r = Rng(2);
        for _ in 0..100_000 {
            let issued = r.next() % (SUPPLY_CAP_MICRO + 1);
            let ms = r.next() >> (r.next() % 64);
            let (p, _) = epoch_pool(issued, ms, r.next() as u128).unwrap();
            assert!(p <= SUPPLY_CAP_MICRO - issued);
        }
    }
}
