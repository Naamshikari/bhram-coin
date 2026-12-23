//! How fast money may leave a module.
//!
//! A broken module can lose at most what is in its bucket, and per day at
//! most [`allowance`]. The day is the block time's day in UTC, so somebody
//! who acts just before and just after midnight gets two allowances.

use bhram_core::{CoreError, Decode, Encode, Reader};

pub const DAY_MS: u64 = 24 * 3600 * 1000;
/// A tenth of what the module had at the day's start and took in since.
pub const RATE_BPS: u64 = 1_000;
/// This much can always leave, or a small module could not be left at all.
pub const FLOOR: u64 = 1_000 * 1_000_000;

/// What may leave in a day a module with this much began with or took in.
pub fn allowance(had: u64) -> u64 {
    let tenth = u128::from(had) * u128::from(RATE_BPS) / 10_000;
    u64::try_from(tenth).unwrap_or(u64::MAX).max(FLOOR)
}

/// One module's day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Meter {
    pub day: u64,
    /// In the bucket when the day began, and what came in since.
    pub had: u64,
    pub left: u64,
    /// Burned or given to the insurance pool: nobody gets that, so it is
    /// not held to the rate.
    pub sunk: u64,
}
impl Meter {
    /// Today's meter of a module that holds `bucket` now.
    pub fn at(self, time_ms: u64, bucket: u64) -> Self {
        let day = time_ms / DAY_MS;
        if day == self.day {
            return self;
        }
        Self {
            day,
            had: bucket,
            left: 0,
            sunk: 0,
        }
    }
    pub fn room(&self) -> u64 {
        allowance(self.had).saturating_sub(self.left)
    }
    pub fn came(&mut self, amount: u64) {
        self.had = self.had.saturating_add(amount);
    }
    /// `false`, and nothing noted, if it is more than there is room for.
    #[must_use]
    pub fn leave(&mut self, amount: u64) -> bool {
        if amount > self.room() {
            return false;
        }
        self.passed(amount);
        true
    }
    /// Left without a limit: in a zone, whose modules only pass coins on.
    pub fn passed(&mut self, amount: u64) {
        self.left = self.left.saturating_add(amount);
    }
    pub fn sank(&mut self, amount: u64) {
        self.sunk = self.sunk.saturating_add(amount);
    }
    /// What the bucket must hold now.
    pub fn rest(&self) -> Option<u64> {
        self.had.checked_sub(self.left)?.checked_sub(self.sunk)
    }
}
impl Encode for Meter {
    fn encode(&self, o: &mut Vec<u8>) {
        self.day.encode(o);
        self.had.encode(o);
        self.left.encode(o);
        self.sunk.encode(o);
    }
}
impl Decode for Meter {
    const MAX_BYTES: usize = 32;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            day: r.u64()?,
            had: r.u64()?,
            left: r.u64()?,
            sunk: r.u64()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const B: u64 = 1_000_000;

    #[test]
    fn a_day_lets_a_tenth_out_and_a_small_module_everything() {
        let mut m = Meter::default().at(5 * DAY_MS, 1_000_000 * B);
        assert_eq!(m.room(), 100_000 * B);
        assert!(m.leave(100_000 * B));
        assert!(!m.leave(1));
        assert_eq!(m.at(6 * DAY_MS - 1, 900_000 * B).room(), 0, "same day");
        assert_eq!(m.at(6 * DAY_MS, 900_000 * B).room(), 90_000 * B);
        assert_eq!(Meter::default().at(DAY_MS, 7 * B).room(), FLOOR);
    }

    /// Paying in and out again never makes room for somebody else's money.
    #[test]
    fn going_in_circles_wins_nothing() {
        let mut m = Meter::default().at(DAY_MS, 100_000 * B);
        let (mut bucket, start) = (100_000 * B, 100_000 * B);
        for _ in 0..100 {
            m.came(50_000 * B);
            bucket += 50_000 * B;
            let out = m.room().min(bucket);
            assert!(m.leave(out));
            bucket -= out;
        }
        assert!(bucket >= start - allowance(start));
    }
}
