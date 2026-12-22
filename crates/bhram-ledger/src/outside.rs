//! Randomness from outside: a public beacon that somebody else runs.
//!
//! Which source counts is a setting in the genesis file, from the list
//! [`Source`]; the default is none. The internal beacon works alone and
//! must be secure alone. No source here gives quantum randomness.
//!
//! With an active source the leaders of blocks state the day's value as
//! they saw it. When validators with a quorum of the weight have stated
//! the same source, round and value, it is mixed into the internal
//! beacon. It can only add: the mix is a hash over both.
//!
//! Nobody gains a choice. Which round counts must be fixed by the
//! source's rule before that round exists. And
//! the count closes at least two epochs before the draw: whoever helps
//! or blocks a value does so before the internal values that follow it
//! are known, so nobody can tell which way would be better for them.
//!
//! What stays: the last leaders before a draw can withhold their block
//! and so exchange their value for the next leader's. That is the same
//! with and without a value from outside.

use crate::error::Result;
use crate::params::DRAW_MS;
use crate::state::add;
use crate::validators::ValidatorSet;
use bhram_core::encoding::put_length;
use bhram_core::{CoreError, Decode, Encode, Hash32, OwnerCommit, Reader};
use std::collections::BTreeMap;

/// Beacons this version knows. Numbers are never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    /// drand, network "quicknet": every 3 seconds, BLS signatures,
    /// classical and not quantum-safe.
    DrandQuicknet = 1,
}
impl Source {
    pub fn from_u8(n: u8) -> Option<Self> {
        (n == Self::DrandQuicknet as u8).then_some(Self::DrandQuicknet)
    }
    /// The one round that counts for the draw of `day`: the round of
    /// noon (UTC) the day before. Known for all time, so nobody can pick.
    pub fn round_for(self, day: u64) -> Option<u64> {
        const START_S: u64 = 1_692_803_367;
        const EVERY_S: u64 = 3;
        let noon = day
            .checked_sub(1)?
            .checked_mul(DRAW_MS)?
            .checked_add(OUTSIDE_FROM_MS)?
            / 1000;
        // Round 1 came at the start. The first round not before noon.
        noon.checked_sub(START_S)?.div_ceil(EVERY_S).checked_add(1)
    }
}

/// Statements count from this time of the day before the draw.
pub const OUTSIDE_FROM_MS: u64 = 12 * 3600 * 1000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    /// The draw it is for, in days since 1970.
    pub day: u64,
    /// Voting key and the hash of the first source, round and value it
    /// stated.
    pub said: BTreeMap<OwnerCommit, Hash32>,
    pub done: bool,
}

/// The day whose draw a value stated now is for, if values count now.
pub fn outside_day(time_ms: u64, epoch_ms: u64) -> Option<u64> {
    let day = time_ms.checked_div(DRAW_MS)?;
    let into = time_ms.checked_rem(DRAW_MS)?;
    let close = DRAW_MS.checked_sub(epoch_ms.checked_mul(2)?)?;
    (into >= OUTSIDE_FROM_MS && into < close)
        .then(|| day.checked_add(1))
        .flatten()
}

impl Encode for Tally {
    fn encode(&self, o: &mut Vec<u8>) {
        self.day.encode(o);
        o.push(u8::from(self.done));
        put_length(o, self.said.len());
        for (id, v) in &self.said {
            id.encode(o);
            v.encode(o);
        }
    }
}
impl Decode for Tally {
    const MAX_BYTES: usize = 16 + 4096 * 64;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let (day, done) = (r.u64()?, r.bool()?);
        let mut said = BTreeMap::new();
        // One set of up to a hundred per epoch, at most a day of epochs.
        for _ in 0..r.length(1 << 20, "statements")? {
            said.insert(Decode::decode(r)?, Decode::decode(r)?);
        }
        Ok(Self { day, said, done })
    }
}
impl Tally {
    /// Count one leader's statement. Returns the value when it has just
    /// been agreed on; once per day.
    pub fn state(
        &mut self,
        who: OwnerCommit,
        value: Hash32,
        day: u64,
        set: &ValidatorSet,
    ) -> Result<Option<Hash32>> {
        if day != self.day {
            *self = Self {
                day,
                ..Self::default()
            };
        }
        if self.done {
            return Ok(None);
        }
        // The first word counts: nobody votes for one value to see who
        // follows, and then for another.
        self.said.entry(who).or_insert(value);
        let mut weight = 0u64;
        for m in set.members() {
            if self.said.get(&m.id) == Some(&value) {
                weight = add(weight, m.weight)?;
            }
        }
        if weight < set.quorum() {
            return Ok(None);
        }
        self.done = true;
        self.said.clear();
        Ok(Some(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Member;
    use bhram_core::{KeyPair, KeyRole};

    const HOUR: u64 = 3600 * 1000;

    fn set(n: u8) -> ValidatorSet {
        let members = (0..n)
            .map(|i| {
                let k = KeyPair::from_seed(&[i + 1; 32], KeyRole::Validator).unwrap();
                Member {
                    id: k.commit(),
                    keys: k.public().clone(),
                    weight: 1,
                }
            })
            .collect();
        ValidatorSet::new(members, Hash32::default()).unwrap()
    }

    #[test]
    fn counts_from_noon_until_two_epochs_before_midnight() {
        let at = |h: u64, epoch| outside_day(20_000 * DRAW_MS + h * HOUR, epoch);
        assert_eq!(at(11, HOUR), None);
        assert_eq!(at(12, HOUR), Some(20_001));
        assert_eq!(at(21, HOUR), Some(20_001));
        assert_eq!(at(22, HOUR), None);
        // Epochs too long to leave two after noon: never.
        assert!((0..24).all(|h| at(h, 6 * HOUR).is_none()));
        assert!((0..24).all(|h| at(h, 24 * HOUR).is_none()));
        assert_eq!(outside_day(u64::MAX, u64::MAX), None);
    }

    #[test]
    fn the_round_is_the_first_one_from_noon_on() {
        let s = Source::DrandQuicknet;
        for day in 20_000..20_050 {
            let r = s.round_for(day).unwrap();
            let at = 1_692_803_367 + (r - 1) * 3;
            let noon = (day - 1) * 86_400 + 43_200;
            assert!((noon..noon + 3).contains(&at), "{at} {noon}");
        }
        // Before drand began, and nonsense.
        assert_eq!(s.round_for(0), None);
        assert_eq!(s.round_for(10_000), None);
        assert_eq!(s.round_for(u64::MAX), None);
        assert_eq!(Source::from_u8(0), None);
        assert_eq!(Source::from_u8(1), Some(s));
        assert_eq!(Source::from_u8(2), None);
    }

    #[test]
    fn a_quorum_for_one_value_once_a_day() {
        let s = set(7);
        let id = |i: usize| s.members()[i].id;
        let (good, bad) = (Hash32([1; 32]), Hash32([2; 32]));
        let mut p = Tally::default();
        // Two liars, one of whom changes its mind; repeats count once.
        assert_eq!(p.state(id(0), bad, 5, &s), Ok(None));
        assert_eq!(p.state(id(1), bad, 5, &s), Ok(None));
        for _ in 0..9 {
            assert_eq!(p.state(id(0), good, 5, &s), Ok(None));
        }
        for i in 2..6 {
            assert_eq!(p.state(id(i), good, 5, &s), Ok(None), "{i}");
        }
        // The fifth of seven honest voices decides.
        assert_eq!(p.state(id(6), good, 5, &s), Ok(Some(good)));
        assert_eq!(p.state(id(6), good, 5, &s), Ok(None));
        // A new day starts from nothing.
        for i in 0..4 {
            assert_eq!(p.state(id(i), bad, 6, &s), Ok(None));
        }
        assert_eq!(p.state(id(4), bad, 6, &s), Ok(Some(bad)));
    }

    #[test]
    fn those_who_left_do_not_count() {
        let (big, small) = (set(7), set(4));
        let v = Hash32([3; 32]);
        let mut p = Tally::default();
        for m in big.members() {
            if small.get(&m.id).is_none() {
                assert_eq!(p.state(m.id, v, 1, &big), Ok(None));
            }
        }
        for m in &small.members()[..2] {
            assert_eq!(p.state(m.id, v, 1, &small), Ok(None));
        }
        assert_eq!(p.state(small.members()[2].id, v, 1, &small), Ok(Some(v)));
    }
}
