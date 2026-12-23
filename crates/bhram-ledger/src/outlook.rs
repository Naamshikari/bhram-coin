//! What a validator's bond needs now and at the next rise of the minimum,
//! so that a node or an app can warn long before. Forecasts only: no rule
//! depends on anything here.

use crate::emission::{epoch_pool, open_part, share};
use crate::params::*;
use crate::state::{Ledger, Validator};
use bhram_core::OwnerCommit;

/// The next rise of the minimum bond.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextMinimum {
    pub minimum: u64,
    /// It rises at the end of the epoch in which this much is minted.
    pub at_minted: u64,
    /// Not before this time: as if every pool were paid out in full.
    pub earliest_ms: u64,
    /// If as many validators as now go on voting and nobody answers duty
    /// challenges. `None`: not within a hundred years.
    pub about_ms: Option<u64>,
}

/// One validator's bond against the minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BondOutlook {
    /// Permanent name, as in `ValidatorInfo`.
    pub id: OwnerCommit,
    pub bond: u64,
    /// The least it must have now; 0 for a starter while the start lasts.
    pub minimum: u64,
    /// Missing now.
    pub short: u64,
    /// The minimum has risen, enough others have reached it and this bond
    /// has only the old one: from this time on it no longer counts for a
    /// seat or for the size of the pool.
    pub counts_until_ms: Option<u64>,
    pub next: Option<NextMinimum>,
    /// Missing at the next rise, with today's bond.
    pub next_short: u64,
}

impl Ledger {
    /// For every validator that is not banned. Empty in a zone, whose
    /// witnesses have their bonds on the main network.
    pub fn bond_outlook(&self) -> Vec<BondOutlook> {
        if self.genesis.zone.is_some() {
            return Vec::new();
        }
        let ordinary = self.next_minimum(self.totals.minted);
        // While the start lasts, a starter needs a bond only at its end.
        let starters = self.next_minimum(START_ENDS.saturating_sub(1));
        self.validators
            .iter()
            .filter(|(_, v)| !v.banned)
            .map(|(id, v)| {
                let starter = v.founding && self.starting();
                let (minimum, next) = if starter {
                    (0, starters)
                } else {
                    (self.min_bond(), ordinary)
                };
                BondOutlook {
                    id: *id,
                    bond: v.bond,
                    minimum,
                    short: minimum.saturating_sub(v.bond),
                    counts_until_ms: self.grace_of(v).filter(|_| v.bond < minimum),
                    next,
                    next_short: next.map_or(0, |n| n.minimum.saturating_sub(v.bond)),
                }
            })
            .collect()
    }

    /// End of the week after enough have reached a new minimum, while it
    /// runs and if this bond met the one before.
    fn grace_of(&self, v: &Validator) -> Option<u64> {
        let end = self.reached_ms?.saturating_add(RAISE_GRACE_MS);
        (v.bond >= self.old_min_bond.max(START_BOND)).then_some(end)
    }

    /// The first level that is higher than the present minimum and begins
    /// above `minted`.
    fn next_minimum(&self, minted: u64) -> Option<NextMinimum> {
        let (at_minted, minimum) = BOND_LEVELS
            .iter()
            .find(|(from, min)| *from > minted && *min > self.min_bond())
            .copied()?;
        let bonded = self.bonded_members();
        Some(NextMinimum {
            minimum,
            at_minted,
            earliest_ms: self
                .minted_by(at_minted, |pool| pool)
                .unwrap_or(self.time_ms),
            about_ms: self.minted_by(at_minted, |pool| {
                share(open_part(pool, bonded), POOL_VOTES_BPS)
            }),
        })
    }

    /// When `target` will have been minted, a day at a time, if `paid` of
    /// each day's pool is.
    fn minted_by(&self, target: u64, paid: impl Fn(u64) -> u64) -> Option<u64> {
        let (mut issued, mut minted) = (self.totals.issued, self.totals.minted);
        let mut carry = 0;
        for day in 0..100 * 365 {
            if minted >= target {
                return self.time_ms.checked_add(day * DAY_MS);
            }
            let (pool, rest) = epoch_pool(issued, DAY_MS, carry).ok()?;
            carry = rest;
            issued = issued.checked_add(paid(pool))?;
            minted = minted.checked_add(paid(pool))?;
        }
        None
    }
}
