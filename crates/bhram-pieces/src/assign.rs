//! Which member keeps which columns.
//!
//! Every member works it out alone, from its stake, the total stake and a
//! value known only once the epoch is over. Nobody's columns change
//! because somebody else came or went; how many it keeps changes only when
//! its share of all stake doubles or halves, and then the first ones stay.

use crate::code::{COLUMNS, DATA};
use bhram_core::hash::tagged_hash;
use bhram_core::Hash32;

/// Copies of every column all members together are asked to keep.
pub const COPIES: u64 = 8;

/// What a stake is measured against: all stakes, less those above a 24th
/// of them. Such a large one keeps everything anyway, and one machine is
/// one copy however rich it is; the others make the 8 copies without it.
pub fn base(stakes: impl Iterator<Item = u64> + Clone) -> u64 {
    let sum = |least: u64| {
        let few = stakes.clone().filter(|s| *s <= least);
        few.fold(0u64, u64::saturating_add)
    };
    let all = sum(u64::MAX);
    match sum(all / (COPIES * COLUMNS as u64 / DATA as u64)) {
        0 => all,
        small => small,
    }
}

/// Columns of each epoch a stake must keep: its share of 8 x 96 by
/// [`base`], rounded up to a power of two. 32 are the whole history, so
/// never more.
///
/// By stake and not by head: a crowd of small stakes keeps, and can lose,
/// no more than one large one, and the work is in step with the pay.
pub fn load(stake: u64, base: u64) -> usize {
    let all = u128::from(COPIES) * COLUMNS as u128;
    let share = (u128::from(stake) * all)
        .div_ceil(u128::from(base.max(1)))
        .clamp(1, DATA as u128);
    // 1 to 32, and 32 is a power of two.
    (share as usize).next_power_of_two()
}

/// The first `count` columns of this member's own order for one epoch.
/// `epoch` is a value fixed by the epoch's last block.
pub fn columns_of(member: &Hash32, epoch: &Hash32, count: usize) -> Vec<u8> {
    let mut order: Vec<u8> = (0..COLUMNS as u8).collect();
    let count = count.min(COLUMNS);
    let numbers = (0u64..).flat_map(|n| {
        let h = tagged_hash("piece-place", &[&epoch.0, &member.0, &n.to_le_bytes()]);
        let (words, _) = h.as_chunks::<4>();
        words
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect::<Vec<_>>()
    });
    for (i, r) in (0..count).zip(numbers) {
        // At most 95, so the bias of the remainder is under 1 in 40 million.
        order.swap(i, i + r as usize % (COLUMNS - i));
    }
    order.truncate(count);
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> Hash32 {
        Hash32(tagged_hash("test", &[&n.to_le_bytes()]))
    }

    #[test]
    fn load_follows_the_stake() {
        assert_eq!(load(5, 5), 32, "alone: everything");
        assert_eq!(load(1, 24), 32);
        assert_eq!(load(1, 25), 32, "30.7 becomes 32");
        assert_eq!(load(1, 100), 8);
        assert_eq!(load(1, 1_000), 1);
        assert_eq!(load(0, 0), 1);
        assert_eq!(load(u64::MAX, u64::MAX), 32);
        assert_eq!(load(1, u64::MAX), 1);
        // Never less than its share, unless that is above the whole.
        for total in 1..3_000u64 {
            let l = load(1, total) as u64;
            assert!(l == 32 || l * total >= COPIES * 96);
        }
    }

    /// However the stake is spread, those without the large ones promise
    /// eight copies, or each of them keeps everything.
    #[test]
    fn large_stakes_do_not_stand_in_for_many() {
        let of = |s: &[u64]| base(s.iter().copied());
        assert_eq!(of(&[]), 0);
        assert_eq!(of(&[5, 5]), 10, "only large ones: all count");
        assert_eq!(of(&[9_000, 10, 10]), 20);
        assert_eq!(of(&[u64::MAX, u64::MAX]), u64::MAX);
        for whale in [1, 1_000, 1_000_000] {
            let mut stakes = vec![10u64; 500];
            stakes.push(whale);
            let b = of(&stakes);
            assert_eq!(load(10, b), 2);
            assert_eq!(load(whale, b) == 32, whale > 1);
        }
    }

    #[test]
    fn more_columns_keep_the_first_ones_and_none_twice() {
        for n in 0..200 {
            let all = columns_of(&id(n), &id(1_000), COLUMNS);
            let mut sorted = all.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, (0..96).collect::<Vec<u8>>());
            for count in [1, 2, 4, 8, 16, 32] {
                assert_eq!(columns_of(&id(n), &id(1_000), count), all[..count]);
            }
        }
        assert_ne!(
            columns_of(&id(1), &id(1_000), 8),
            columns_of(&id(1), &id(1_001), 8)
        );
    }

    /// A thousand equal members, and then nine in ten are gone at once.
    #[test]
    fn a_tenth_of_the_members_still_restores_everything() {
        for epoch in 0..200u64 {
            let mut seen = [0u32; COLUMNS];
            for m in 0..100u64 {
                for c in columns_of(&id(m), &id(1 << 32 | epoch), load(1, 1_000)) {
                    seen[usize::from(c)] += 1;
                }
            }
            let left = seen.iter().filter(|n| **n > 0).count();
            assert!(left >= DATA, "epoch {epoch}: {left}");
        }
    }

    #[test]
    fn columns_are_spread_evenly() {
        let mut seen = [0u32; COLUMNS];
        for m in 0..9_600u64 {
            for c in columns_of(&id(m), &id(7), 4) {
                seen[usize::from(c)] += 1;
            }
        }
        // 400 expected, standard deviation about 20.
        assert!(seen.iter().all(|n| (280..520).contains(n)), "{seen:?}");
    }
}
