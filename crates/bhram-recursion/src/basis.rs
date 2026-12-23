//! The Cantor basis of K, the subspace polynomials sigma_j and the additive FFT of Lin, Chung and Han.
//!
//! sigma_0 = X and sigma_{j+1} = sigma_j^2 + sigma_j. The basis polynomial X_p is the product of the
//! sigma_j over the set bits j of p, of degree p. Point number a is omega(a) = sum of a_i beta_i, where
//! beta_0 = 1 and beta_i is the root of beta^2 + beta = beta_{i-1} with bit 0 clear. Then sigma_j(beta_i)
//! = beta_{i-j} for i >= j and 0 for i < j, so sigma_j(omega(a)) = omega(a >> j): every twiddle factor
//! is a point.
use crate::field::K;
use std::sync::OnceLock;

/// The 64 elements of the Cantor basis.
pub fn cantor() -> &'static [K; 64] {
    static B: OnceLock<[K; 64]> = OnceLock::new();
    B.get_or_init(|| {
        let mut b = [K::ONE; 64];
        for i in 1..64 {
            b[i] = half_trace_root(b[i - 1]).expect("x^2 + x = beta has a root in K for the Cantor basis");
        }
        b
    })
}

/// The root of x^2 + x = c with bit 0 clear, if there is one. x -> x^2 + x is F_2-linear with kernel
/// {0, 1}; solved by elimination on its 64 x 64 bit matrix.
fn half_trace_root(c: K) -> Option<K> {
    // Columns: image of each unit vector.
    let cols: Vec<u64> = (0..64).map(|j| (K(1 << j).square() + K(1 << j)).0).collect();
    // Rows of the augmented system M x = c: row i holds bit i of every column, and bit i of c.
    let mut rows: Vec<(u64, u64)> = (0..64)
        .map(|i| {
            let r = (0..64).fold(0u64, |r, j| r | (cols[j] >> i & 1) << j);
            (r, c.0 >> i & 1)
        })
        .collect();
    // Bit 0 of x is free (kernel {0,1}); fix it to 0 by dropping column 0.
    for r in &mut rows {
        r.0 &= !1;
    }
    let mut pivots = vec![];
    let mut at = 0;
    for col in 1..64 {
        let Some(p) = (at..64).find(|&i| rows[i].0 >> col & 1 == 1) else { continue };
        rows.swap(at, p);
        for i in 0..64 {
            if i != at && rows[i].0 >> col & 1 == 1 {
                rows[i].0 ^= rows[at].0;
                rows[i].1 ^= rows[at].1;
            }
        }
        pivots.push((at, col));
        at += 1;
    }
    if rows[at..].iter().any(|r| r.1 == 1) {
        return None;
    }
    let x = pivots.iter().fold(0u64, |x, &(r, col)| x | rows[r].1 << col);
    Some(K(x))
}

/// omega(a) = sum of a_i beta_i.
pub fn omega(a: u64) -> K {
    let b = cantor();
    (0..64).filter(|i| a >> i & 1 == 1).fold(K::ZERO, |s, i| s + b[i])
}

/// sigma_j(x), directly.
pub fn sigma(j: u32, x: K) -> K {
    (0..j).fold(x, |s, _| s.square() + s)
}

/// X_p(x), directly: the product of sigma_j(x) over the set bits j of p.
pub fn basis_at(p: u64, x: K) -> K {
    (0..64).filter(|j| p >> j & 1 == 1).fold(K::ONE, |r, j| r * sigma(j, x))
}

/// Evaluates sum f_p X_p, with f of length 2^m, at the points omega(base + a), a < 2^m, in place:
/// afterwards f[a] is the value at omega(base + a). `base` must be a multiple of 2^m.
pub fn fft(f: &mut [K], base: u64) {
    let n = f.len();
    assert!(n.is_power_of_two() && base % n as u64 == 0);
    let m = n.trailing_zeros();
    for j in (0..m).rev() {
        let half = 1usize << j;
        for start in (0..n).step_by(2 * half) {
            let t = omega((base + start as u64) >> j);
            for i in start..start + half {
                let g = f[i] + crate::fast::mul(t, f[i + half]);
                f[i] = g;
                f[i + half] += g;
            }
        }
    }
}

/// The inverse of [`fft`]: values at omega(base + a) back to coefficients.
pub fn ifft(f: &mut [K], base: u64) {
    let n = f.len();
    assert!(n.is_power_of_two() && base % n as u64 == 0);
    let m = n.trailing_zeros();
    for j in 0..m {
        let half = 1usize << j;
        for start in (0..n).step_by(2 * half) {
            let t = omega((base + start as u64) >> j);
            for i in start..start + half {
                let h = f[i + half] + f[i];
                f[i] += t * h;
                f[i + half] = h;
            }
        }
    }
}

/// Evaluates sum f_p X_p (any length) at the 2^d points omega(base + a), a < 2^d, where `base` is a
/// multiple of 2^d. The levels above d keep only the half that holds the coset.
pub fn eval_coset(f: &[K], d: u32, base: u64) -> Vec<K> {
    assert!(base % (1u64 << d) == 0);
    let m = (f.len().max(1)).next_power_of_two().trailing_zeros().max(d);
    let mut g = f.to_vec();
    g.resize(1 << m, K::ZERO);
    for j in (d..m).rev() {
        let half = 1usize << j;
        // The coset lies in the block of size 2^(j+1) whose start has the bits of base above j.
        let start = (base >> (j + 1)) << (j + 1);
        let t = omega(start >> j);
        let upper = base >> j & 1 == 1;
        let mut next = vec![K::ZERO; half];
        for i in 0..half {
            let low = g[i] + t * g[i + half];
            next[i] = if upper { low + g[i + half] } else { low };
        }
        g = next;
    }
    fft(&mut g, base);
    g
}

/// A Reed-Solomon codeword: the row of coefficients f evaluated on the first t 2^d points.
pub fn encode(f: &[K], d: u32, t: u64) -> Vec<K> {
    (0..t).flat_map(|c| eval_coset(f, d, c << d)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: usize, seed: u64) -> Vec<K> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                K(x)
            })
            .collect()
    }
    fn direct(f: &[K], x: K) -> K {
        f.iter().enumerate().fold(K::ZERO, |s, (p, c)| s + *c * basis_at(p as u64, x))
    }

    #[test]
    fn the_cantor_basis_has_its_properties() {
        let b = cantor();
        assert_eq!(b[0], K::ONE);
        for i in 1..64 {
            assert_eq!(b[i].square() + b[i], b[i - 1]);
            assert_eq!(b[i].0 & 1, 0);
        }
        // independent: 2^10 sums of the first ten are distinct
        let mut seen: Vec<u64> = (0..1024).map(|a| omega(a).0).collect();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 1024);
        for a in [0u64, 5, 1 << 40 | 77, u64::MAX] {
            for j in 0..10 {
                assert_eq!(sigma(j, omega(a)), omega(a >> j));
            }
        }
        // sigma_j vanishes on the first 2^j points and has degree 2^j
        assert!((0..16).all(|a| sigma(4, omega(a)) == K::ZERO));
    }

    #[test]
    fn the_fft_evaluates_the_basis_polynomials() {
        for (m, base) in [(0u32, 0u64), (3, 0), (5, 32), (6, 1 << 20)] {
            let f = row(1 << m, m as u64 + 3);
            let mut g = f.clone();
            fft(&mut g, base);
            for a in 0..(1u64 << m) {
                assert_eq!(g[a as usize], direct(&f, omega(base + a)), "m {m} base {base} a {a}");
            }
            ifft(&mut g, base);
            assert_eq!(g, f);
        }
    }

    #[test]
    fn a_coset_smaller_than_the_row_is_evaluated_rightly() {
        let f = row(50, 9);
        for (d, base) in [(2u32, 0u64), (3, 8), (4, 48), (2, 100), (1, 1 << 30)] {
            let v = eval_coset(&f, d, base);
            for a in 0..(1u64 << d) {
                assert_eq!(v[a as usize], direct(&f, omega(base + a)), "d {d} base {base}");
            }
        }
        // a codeword of length 6 * 8 for 50 coefficients: points 0..48
        let c = encode(&f, 3, 6);
        assert_eq!(c.len(), 48);
        assert!((0..48).all(|a| c[a] == direct(&f, omega(a as u64))));
    }
}
