//! Which validators vote when more than [`SEATS`] are bonded.
//!
//! The beacon's value fixes the draw, so everybody computes the same
//! set. The validators are laid end to end on a line, each as long as
//! its bond, in an order the beacon shuffles. A comb with one hundred
//! equally spaced teeth, shifted by the beacon, is laid over it; every
//! tooth is a seat. A validator with share `s` of the stake so gets
//! `100 * s` seats, rounded down or up, and never fewer: the draw is as
//! fair as independent draws but strays far less, which keeps a cheater
//! close to its real share.
//!
//! Every seat weighs the same. The bond already decided how likely the
//! seat was; weighing the vote by the bond again would count it twice.

use crate::error::{Error, Result};
use bhram_core::hash::tagged_hash;
use bhram_core::OwnerCommit;

/// Seats per epoch, and the largest set that votes without a draw.
pub const SEATS: u64 = 100;

/// Seats won, for each candidate that won any, in the candidates' own
/// order. `candidates` are names with weights above zero.
pub fn draw(seed: &[u8; 32], candidates: &[(OwnerCommit, u64)]) -> Result<Vec<(usize, u64)>> {
    let total = candidates
        .iter()
        .try_fold(0u64, |t, c| t.checked_add(c.1))
        .ok_or(Error::Overflow)?;
    if total == 0 {
        return Err(Error::Genesis("nobody to draw from"));
    }
    let mut line: Vec<([u8; 32], usize, u64)> = candidates
        .iter()
        .enumerate()
        .map(|(i, (id, w))| (tagged_hash("lottery-order", &[seed, &id.0]), i, *w))
        .collect();
    line.sort();
    let total = u128::from(total);
    let seats = u128::from(SEATS);
    // Tooth k stands at (k * total + shift) / seats, in units of stake.
    let shift = tagged_hash("lottery-shift", &[seed])
        .iter()
        .take(16)
        .fold(0u128, |n, b| n << 8 | u128::from(*b))
        % total;
    // Teeth strictly before stake position x.
    let teeth = |x: u128| (x * seats).saturating_sub(shift).div_ceil(total);
    let mut at = 0u128;
    let mut won: Vec<(usize, u64)> = Vec::new();
    for (_, i, w) in line {
        let end = at + u128::from(w);
        let n = teeth(end) - teeth(at);
        if n > 0 {
            won.push((i, u64::try_from(n).map_err(|_| Error::Overflow)?));
        }
        at = end;
    }
    won.sort_unstable();
    Ok(won)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(n: u64) -> [u8; 32] {
        tagged_hash("test-seed", &[&n.to_le_bytes()])
    }
    fn names(weights: &[u64]) -> Vec<(OwnerCommit, u64)> {
        weights
            .iter()
            .enumerate()
            .map(|(i, w)| (OwnerCommit(seed(1 << 40 | i as u64)), *w))
            .collect()
    }

    /// Whatever the bonds: a hundred seats, each validator's number of
    /// seats is its share rounded down or up, and the order in which the
    /// candidates are listed does not matter.
    #[test]
    fn a_hundred_seats_each_share_rounded() {
        for n in 0..300u64 {
            let s = seed(n);
            let count = 101 + (n * 7) as usize;
            let mut c = names(
                &(0..count as u64)
                    .map(|i| match n % 3 {
                        0 => 1_000_000_000,
                        1 => 1_000_000_000 + i * i * 7_777_777,
                        _ => 1 + u64::from(seed(n ^ i << 9)[0]) * 1_000_000_000_000,
                    })
                    .collect::<Vec<_>>(),
            );
            let total: u128 = c.iter().map(|x| u128::from(x.1)).sum();
            let won = draw(&s, &c).unwrap();
            assert_eq!(won.iter().map(|w| w.1).sum::<u64>(), SEATS);
            let mut got = vec![0; c.len()];
            won.iter().for_each(|(i, k)| got[*i] = *k);
            for (i, (_, w)) in c.iter().enumerate() {
                let exact = u128::from(*w) * 100;
                let low = (exact / total) as u64;
                let high = exact.div_ceil(total) as u64;
                assert!((low..=high).contains(&got[i]), "{} of {w}", got[i]);
            }
            let by_name = |c: &[(OwnerCommit, u64)], w: &[(usize, u64)]| {
                let mut v: Vec<_> = w.iter().map(|(i, k)| (c[*i].0, *k)).collect();
                v.sort();
                v
            };
            let before = by_name(&c, &won);
            c.reverse();
            assert_eq!(before, by_name(&c, &draw(&s, &c).unwrap()));
        }
    }

    /// Over many epochs everybody sits in proportion to its bond.
    #[test]
    fn fair_in_the_long_run() {
        let mut w = vec![1_000u64; 150];
        w[7] = 5_000;
        w[80] = 20_000;
        let c = names(&w);
        let total: u64 = w.iter().sum();
        let rounds = 20_000;
        let mut got = vec![0u64; c.len()];
        for n in 0..rounds {
            for (i, k) in draw(&seed(n), &c).unwrap() {
                got[i] += k;
            }
        }
        for (i, g) in got.iter().enumerate() {
            let want = (rounds * 100 * w[i]) as f64 / total as f64;
            assert!((*g as f64 / want - 1.0).abs() < 0.04, "{i}: {g} of {want}");
        }
    }

    #[test]
    fn extremes() {
        assert!(draw(&seed(1), &[]).is_err());
        assert!(draw(&seed(1), &names(&[u64::MAX, 1])).is_err());
        assert_eq!(draw(&seed(1), &names(&[5])).unwrap(), vec![(0, 100)]);
        let huge = names(&[u64::MAX - 1, 1]);
        let won = draw(&seed(1), &huge).unwrap();
        assert!(won[0].1 >= 99);
    }
}
