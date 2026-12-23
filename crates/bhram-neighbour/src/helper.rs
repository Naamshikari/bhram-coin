//! What a phone is willing to do for others. By its owner's choice, off
//! at first, and never more than this.

use crate::envelope::Call;

const HOUR: u64 = 60 * 60 * 1_000;
const KB: u64 = 1024;
/// Below this battery level (percent) only while charging.
pub const MIN_BATTERY: u8 = 30;
/// An envelope that takes longer is given up.
pub const LONGEST_MS: u64 = 60_000;

/// An allowance that fills up evenly and never holds more than `most`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Fill {
    most: u64,
    /// Time in which it goes from empty to full.
    over_ms: u64,
    used: u64,
    at: u64,
}
impl Fill {
    const fn new(most: u64, over_ms: u64) -> Self {
        Self {
            most,
            over_ms,
            used: 0,
            at: 0,
        }
    }
    fn refill(&mut self, now: u64) {
        // A clock set back refills nothing and blocks nothing for ever.
        let since = u128::from(now.saturating_sub(self.at));
        let back = since * u128::from(self.most) / u128::from(self.over_ms.max(1));
        let back = u64::try_from(back).unwrap_or(u64::MAX);
        // Less than one unit: leave the time running.
        if back > 0 || now < self.at {
            self.used = self.used.saturating_sub(back);
            self.at = now;
        }
    }
    fn has(&self, n: u64) -> bool {
        self.used.saturating_add(n) <= self.most
    }
}

/// The phone at this moment.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Phone {
    pub online: bool,
    /// Mobile data or another line that costs.
    pub metered: bool,
    pub battery: u8,
    pub charging: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Declined {
    Off,
    Offline,
    Battery,
    Metered,
    Busy,
    /// Enough done for this hour or this day.
    Allowance,
    Broken,
}

/// Shown to the owner.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Done {
    pub envelopes: u64,
    pub answered: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug)]
pub struct Helper {
    pub on: bool,
    pub on_metered: bool,
    /// Envelopes and bytes, by the hour and by the day.
    counts: [Fill; 2],
    bytes: [Fill; 2],
    /// Since when it carries one.
    busy: Option<u64>,
    done: Done,
}
impl Default for Helper {
    fn default() -> Self {
        Self {
            on: false,
            on_metered: false,
            counts: [Fill::new(12, HOUR), Fill::new(60, 24 * HOUR)],
            bytes: [
                Fill::new(6 * KB * KB, HOUR),
                Fill::new(30 * KB * KB, 24 * HOUR),
            ],
            busy: None,
            done: Done::default(),
        }
    }
}
impl Helper {
    /// Before it answers a call. Yes takes the envelope's size off the
    /// allowance at once, whatever comes of it.
    pub fn take(&mut self, call: &Call, phone: Phone, now: u64) -> Result<(), Declined> {
        let size = call.bytes().ok_or(Declined::Broken)?;
        let size = u64::try_from(size).map_err(|_| Declined::Broken)?;
        if !self.on {
            return Err(Declined::Off);
        }
        if !phone.online {
            return Err(Declined::Offline);
        }
        if phone.battery < MIN_BATTERY && !phone.charging {
            return Err(Declined::Battery);
        }
        if phone.metered && !self.on_metered {
            return Err(Declined::Metered);
        }
        if self
            .busy
            .is_some_and(|t| now.saturating_sub(t) < LONGEST_MS)
        {
            return Err(Declined::Busy);
        }
        self.refill(now);
        if !self.counts.iter().all(|f| f.has(1)) || !self.bytes.iter().all(|f| f.has(size)) {
            return Err(Declined::Allowance);
        }
        for f in &mut self.counts {
            f.used = f.used.saturating_add(1);
        }
        self.spend(size);
        self.done.envelopes = self.done.envelopes.saturating_add(1);
        self.busy = Some(now);
        Ok(())
    }
    /// How large may the answer be? The helper drops a longer one.
    pub fn room(&mut self, now: u64) -> u64 {
        self.refill(now);
        let left = |f: &Fill| f.most.saturating_sub(f.used);
        self.bytes.iter().map(left).min().unwrap_or(0)
    }
    /// It is over. `answer`: bytes brought back, if any.
    pub fn finish(&mut self, answer: Option<u64>) {
        self.busy = None;
        if let Some(n) = answer {
            self.spend(n);
            self.done.answered = self.done.answered.saturating_add(1);
        }
    }
    pub fn done(&self) -> Done {
        self.done
    }
    fn refill(&mut self, now: u64) {
        for f in self.counts.iter_mut().chain(&mut self.bytes) {
            f.refill(now);
        }
    }
    fn spend(&mut self, bytes: u64) {
        for f in &mut self.bytes {
            f.used = f.used.saturating_add(bytes);
        }
        self.done.bytes = self.done.bytes.saturating_add(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Phone = Phone {
        online: true,
        metered: false,
        battery: 80,
        charging: false,
    };
    fn call(size: u8) -> Call {
        Call {
            nonce: [1; 8],
            door: [2; 8],
            size,
        }
    }

    #[test]
    fn off_at_first_and_only_on_a_phone_that_can_afford_it() {
        let mut h = Helper::default();
        let t = 1_000 * HOUR;
        assert_eq!(h.take(&call(1), GOOD, t), Err(Declined::Off));
        h.on = true;
        let low = Phone {
            battery: 29,
            ..GOOD
        };
        let mobile = Phone {
            metered: true,
            ..GOOD
        };
        let alone = Phone {
            online: false,
            ..GOOD
        };
        assert_eq!(h.take(&call(1), low, t), Err(Declined::Battery));
        assert_eq!(h.take(&call(1), mobile, t), Err(Declined::Metered));
        assert_eq!(h.take(&call(1), alone, t), Err(Declined::Offline));
        assert_eq!(h.take(&call(9), GOOD, t), Err(Declined::Broken));
        let plugged = Phone {
            charging: true,
            ..low
        };
        assert_eq!(h.take(&call(1), plugged, t), Ok(()));
        assert_eq!(h.take(&call(1), GOOD, t + 1), Err(Declined::Busy));
        // One that hangs does not block it for ever.
        assert_eq!(h.take(&call(1), GOOD, t + LONGEST_MS), Ok(()));
    }

    #[test]
    fn a_flood_cannot_take_more_than_the_allowance() {
        let mut h = Helper {
            on: true,
            ..Helper::default()
        };
        let start = 1_000 * HOUR;
        let mut taken = [0u32; 24];
        for second in 0..24 * 3_600u64 {
            let now = start + second * 1_000;
            if h.take(&call(3), GOOD, now).is_ok() {
                taken[usize::try_from(second / 3_600).unwrap()] += 1;
                h.finish(Some(64 * KB));
            }
        }
        // Full at the start, then what comes back in a day.
        assert!(h.done().bytes <= 2 * 30 * KB * KB, "{:?}", h.done());
        assert!(h.done().envelopes <= 120);
        assert!(taken.iter().all(|n| *n <= 24), "{taken:?}");
        // The evening is not lost.
        assert!(taken[20..].iter().sum::<u32>() > 0, "{taken:?}");
    }

    #[test]
    fn a_clock_that_jumps_gives_nothing_for_free() {
        let mut h = Helper {
            on: true,
            ..Helper::default()
        };
        let t = 1_000 * HOUR;
        while h.take(&call(1), GOOD, t).is_ok() {
            h.finish(None);
        }
        assert_eq!(
            h.take(&call(1), GOOD, t - 5 * HOUR),
            Err(Declined::Allowance)
        );
        assert_eq!(h.take(&call(1), GOOD, t - 3 * HOUR), Ok(()));
    }
}
