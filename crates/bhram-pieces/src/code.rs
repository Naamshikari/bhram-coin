//! The code: Reed-Solomon over the field of 256 elements.
//!
//! Row by row, 32 bytes are the values of one polynomial of degree below
//! 32 at the points 0 to 31; the other 64 columns are its values at the
//! points 32 to 95. Any 32 values fix the polynomial, so any 32 columns
//! give every other one. One formula (Lagrange) cuts, restores and
//! repairs.
//!
//! The field is GF(2)[x] / (x^8 + x^4 + x^3 + x^2 + 1).

use std::sync::OnceLock;

/// Columns that carry the bytes themselves, and how many restore all.
pub const DATA: usize = 32;
pub const COLUMNS: usize = 96;

fn double(a: u8) -> u8 {
    (a << 1) ^ (0x1d & (a >> 7).wrapping_neg())
}
fn times(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0;
    while b != 0 {
        if b & 1 == 1 {
            r ^= a;
        }
        a = double(a);
        b >>= 1;
    }
    r
}
/// `a^254`, which is `1/a`, and 0 for 0.
fn invert(a: u8) -> u8 {
    let (mut r, mut square) = (1, times(a, a));
    for _ in 1..8 {
        r = times(r, square);
        square = times(square, square);
    }
    r
}

/// What each column of `from` counts for in column `to`. `None` if one is
/// named twice.
pub fn weights(from: &[u8], to: u8) -> Option<Vec<u8>> {
    from.iter()
        .enumerate()
        .map(|(i, c)| {
            let (mut above, mut below) = (1, 1);
            for (j, other) in from.iter().enumerate() {
                if i != j {
                    above = times(above, to ^ other);
                    below = times(below, c ^ other);
                }
            }
            (below != 0).then(|| times(above, invert(below)))
        })
        .collect()
}

/// The sum of `inputs`, each times its weight. All must be equally long.
///
/// Bit by bit from the top (Horner): eight doublings for the whole sum in
/// place of a multiplication for each input, in loops a compiler turns
/// into wide instructions.
pub fn combine(weights: &[u8], inputs: &[&[u8]]) -> Option<Vec<u8>> {
    const STEP: usize = 1024;
    let len = inputs.first()?.len();
    if weights.len() != inputs.len() || inputs.iter().any(|i| i.len() != len) {
        return None;
    }
    let mut out = vec![0u8; len];
    for (n, sum) in out.chunks_mut(STEP).enumerate() {
        for bit in (0..8).rev() {
            for s in sum.iter_mut() {
                *s = double(*s);
            }
            for (w, input) in weights.iter().zip(inputs) {
                // A plain slice, so that the loop below becomes wide.
                let part = input.get(n * STEP..).unwrap_or_default();
                if (w >> bit) & 1 == 1 {
                    for (s, b) in sum.iter_mut().zip(part) {
                        *s ^= b;
                    }
                }
            }
        }
    }
    Some(out)
}

/// The weights of the 64 added columns. Always the same table.
fn added() -> &'static [Vec<u8>] {
    static TABLE: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let first: Vec<u8> = (0..DATA as u8).collect();
        (DATA as u8..COLUMNS as u8)
            .filter_map(|to| weights(&first, to))
            .collect()
    })
}

/// One item as 96 strips of equal length. In front of the bytes stands
/// their number (`u64`), behind them zeros up to a whole row. Strip `j`
/// takes every 32nd byte from byte `j` on, so the first row alone says how
/// long the item is, and items laid end to end need no index.
pub fn cut(item: &[u8]) -> Vec<Vec<u8>> {
    let mut stream = Vec::with_capacity(item.len() + 8 + DATA);
    stream.extend_from_slice(&(item.len() as u64).to_le_bytes());
    stream.extend_from_slice(item);
    stream.resize(stream.len().next_multiple_of(DATA), 0);
    let mut strips: Vec<Vec<u8>> = (0..DATA)
        .map(|j| stream.iter().skip(j).step_by(DATA).copied().collect())
        .collect();
    let first: Vec<&[u8]> = strips.iter().map(Vec::as_slice).collect();
    let more: Vec<Vec<u8>> = added()
        .iter()
        .filter_map(|w| combine(w, &first))
        .collect();
    strips.extend(more);
    strips
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_is_a_field() {
        for a in 1..=255u8 {
            assert_eq!(times(a, invert(a)), 1, "{a}");
            for b in [1u8, 2, 3, 29, 128, 255] {
                assert_eq!(times(a, b), times(b, a));
                assert_eq!(times(a, b ^ 7), times(a, b) ^ times(a, 7));
            }
        }
        assert_eq!(invert(0), 0);
        // Known: 0x80 doubled is the polynomial itself.
        assert_eq!(double(0x80), 0x1d);
    }

    #[test]
    fn combine_is_the_plain_sum_of_products() {
        let a: Vec<u8> = (0..3000u32).map(|i| (i * 7 + 3) as u8).collect();
        let b: Vec<u8> = (0..3000u32).map(|i| (i * i) as u8).collect();
        for (x, y) in [(0, 0), (1, 255), (29, 142), (200, 77)] {
            let got = combine(&[x, y], &[&a, &b]).unwrap();
            for i in 0..a.len() {
                assert_eq!(got[i], times(x, a[i]) ^ times(y, b[i]));
            }
        }
        assert!(combine(&[1, 2], &[&a, &b[1..]]).is_none());
        assert!(combine(&[1], &[&a, &b]).is_none());
        assert!(weights(&[1, 2, 1], 5).is_none());
    }

    #[test]
    fn strips_are_equally_long_and_the_first_32_hold_the_bytes() {
        for len in [0usize, 1, 23, 24, 25, 5000] {
            let item: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let s = cut(&item);
            assert_eq!(s.len(), COLUMNS);
            assert!(s.iter().all(|x| x.len() == (len + 8).div_ceil(DATA)));
            for (i, b) in item.iter().enumerate() {
                assert_eq!(s[(i + 8) % DATA][(i + 8) / DATA], *b);
            }
        }
    }
}
