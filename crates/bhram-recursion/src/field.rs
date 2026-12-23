//! K = F_2[x]/(x^64 + x^4 + x^3 + x + 1), bit i of a word at x^i, and F = K[y]/(y^3 + y + 1), whose
//! 2^192 elements are three words, constant term first. Adding is XOR in both.
use core::ops::{Add, AddAssign, Mul, MulAssign};


#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct K(pub u64);

/// The low 64 bits of the carry-less product: ordinary products of every fourth bit, whose carries stay in
/// the holes between them (at most 16 terms meet in one place).
fn low(x: u64, y: u64) -> u64 {
    const M: [u64; 4] = [0x1111_1111_1111_1111, 0x2222_2222_2222_2222, 0x4444_4444_4444_4444, 0x8888_8888_8888_8888];
    let (a, b) = (M.map(|m| x & m), M.map(|m| y & m));
    let mut out = 0;
    for (k, m) in M.iter().enumerate() {
        let z = (0..4).fold(0u64, |z, i| z ^ a[i].wrapping_mul(b[(4 + k - i) & 3]));
        out |= z & m;
    }
    out
}

/// Carry-less product of two words, as (low, high).
pub(crate) fn clmul(a: u64, b: u64) -> (u64, u64) {
    (low(a, b), low(a.reverse_bits(), b.reverse_bits()).reverse_bits() >> 1)
}

/// Reduces hi * x^64 + lo.
#[inline(always)]
pub(crate) fn reduce(lo: u64, hi: u64) -> u64 {
    // hi * x^64 = hi (x^4 + x^3 + x + 1), of degree below 68; the 4 bits above 64 are folded once more.
    let top = hi ^ (hi >> 63) ^ (hi >> 61) ^ (hi >> 60);
    lo ^ top ^ (top << 1) ^ (top << 3) ^ (top << 4)
}

impl K {
    pub const ZERO: K = K(0);
    pub const ONE: K = K(1);
    pub fn square(self) -> K {
        self * self
    }
    pub fn pow(self, mut e: u128) -> K {
        let (mut r, mut b) = (K::ONE, self);
        while e > 0 {
            if e & 1 == 1 {
                r *= b;
            }
            b = b.square();
            e >>= 1;
        }
        r
    }
    /// The inverse; 0 has none.
    pub fn inv(self) -> Option<K> {
        (self != K::ZERO).then(|| self.pow((1u128 << 64) - 2))
    }
}
impl Add for K {
    type Output = K;
    fn add(self, o: K) -> K {
        K(self.0 ^ o.0)
    }
}
impl AddAssign for K {
    fn add_assign(&mut self, o: K) {
        self.0 ^= o.0;
    }
}
impl Mul for K {
    type Output = K;
    fn mul(self, o: K) -> K {
        let (lo, hi) = clmul(self.0, o.0);
        K(reduce(lo, hi))
    }
}
impl MulAssign for K {
    fn mul_assign(&mut self, o: K) {
        *self = *self * o;
    }
}

/// An element c0 + c1 y + c2 y^2 of F.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct F(pub [K; 3]);

impl F {
    pub const ZERO: F = F([K::ZERO; 3]);
    pub const ONE: F = F([K::ONE, K::ZERO, K::ZERO]);
    pub fn from_k(a: K) -> F {
        F([a, K::ZERO, K::ZERO])
    }
    pub fn scale(self, a: K) -> F {
        F(self.0.map(|c| c * a))
    }
    /// a^2 = a0^2 + a2^2 y + (a1 + a2)^2 y^2.
    pub fn square(self) -> F {
        let [a, b, c] = self.0;
        F([a.square(), c.square(), (b + c).square()])
    }
    pub fn pow(self, mut e: u128) -> F {
        let (mut r, mut b) = (F::ONE, self);
        while e > 0 {
            if e & 1 == 1 {
                r = r * b;
            }
            b = b.square();
            e >>= 1;
        }
        r
    }
    /// The inverse, by Fermat: |F| = 2^192, so a^(2^192 - 2). 0 has none.
    pub fn inv(self) -> Option<F> {
        if self == F::ZERO {
            return None;
        }
        // 2^192 - 2 does not fit a u128: a^(2^192-2) = (a^(2^128))^(2^64-1) * a^(2^128-2).
        let mut a128 = self;
        for _ in 0..128 {
            a128 = a128.square();
        }
        Some(a128.pow((1u128 << 64) - 1) * self.pow(u128::MAX - 1))
    }
}
impl Add for F {
    type Output = F;
    fn add(self, o: F) -> F {
        F([self.0[0] + o.0[0], self.0[1] + o.0[1], self.0[2] + o.0[2]])
    }
}
impl AddAssign for F {
    fn add_assign(&mut self, o: F) {
        *self = *self + o;
    }
}
impl Mul for F {
    type Output = F;
    fn mul(self, o: F) -> F {
        let (a, b) = (self.0, o.0);
        // Karatsuba: the products of sums give the mixed terms
        let p = [a[0] * b[0], a[1] * b[1], a[2] * b[2]];
        let c = [
            p[0],
            (a[0] + a[1]) * (b[0] + b[1]) + p[0] + p[1],
            (a[0] + a[2]) * (b[0] + b[2]) + p[0] + p[1] + p[2],
            (a[1] + a[2]) * (b[1] + b[2]) + p[1] + p[2],
            p[2],
        ];
        // y^3 = y + 1, y^4 = y^2 + y
        F([c[0] + c[3], c[1] + c[3] + c[4], c[2] + c[4]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(n: usize, seed: u64) -> Vec<u64> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x
            })
            .collect()
    }

    #[test]
    fn the_product_is_the_schoolbook_one() {
        let slow = |a: u64, b: u64| (0..64).filter(|i| b >> i & 1 == 1).fold(0u128, |s, i| s ^ (a as u128) << i);
        let mut w = words(60, 5);
        w.extend([0, 1, u64::MAX, 1 << 63]);
        for &a in &w {
            for &b in &w {
                let (lo, hi) = clmul(a, b);
                assert_eq!(lo as u128 | (hi as u128) << 64, slow(a, b));
                // x^64 folded one bit at a time
                let mut r = slow(a, b);
                for i in (64..128).rev() {
                    if r >> i & 1 == 1 {
                        r ^= (1 << i) | 0b1_1011u128 << (i - 64);
                    }
                }
                assert_eq!(reduce(lo, hi), r as u64);
            }
        }
    }

    #[test]
    fn k_is_a_field() {
        let w = words(60, 7);
        for c in w.chunks(3) {
            let (a, b, d) = (K(c[0]), K(c[1]), K(c[2]));
            assert_eq!(a * b, b * a);
            assert_eq!((a * b) * d, a * (b * d));
            assert_eq!(a * (b + d), a * b + a * d);
            assert_eq!(a * a.inv().unwrap(), K::ONE);
        }
        // x^64 = x^4 + x^3 + x + 1
        assert_eq!(K(1 << 63) * K(2), K(0b1_1011));
        assert_eq!(K::ZERO.inv(), None);
        // The multiplicative group has order 2^64 - 1.
        assert_eq!(K(2).pow((1u128 << 64) - 1), K::ONE);
    }

    #[test]
    fn f_is_a_field() {
        let w = words(90, 11);
        for c in w.chunks(9) {
            let a = F([K(c[0]), K(c[1]), K(c[2])]);
            let b = F([K(c[3]), K(c[4]), K(c[5])]);
            let d = F([K(c[6]), K(c[7]), K(c[8])]);
            assert_eq!(a * b, b * a);
            let mut c = [K::ZERO; 5];
            for i in 0..3 {
                for j in 0..3 {
                    c[i + j] += a.0[i] * b.0[j];
                }
            }
            assert_eq!(a * b, F([c[0] + c[3], c[1] + c[3] + c[4], c[2] + c[4]]));
            assert_eq!((a * b) * d, a * (b * d));
            assert_eq!(a * (b + d), a * b + a * d);
            assert_eq!(a * a.inv().unwrap(), F::ONE);
            assert_eq!(a.square(), a * a);
        }
        // y^3 + y + 1 = 0
        let y = F([K::ZERO, K::ONE, K::ZERO]);
        assert_eq!(y * y * y + y + F::ONE, F::ZERO);
    }
}
