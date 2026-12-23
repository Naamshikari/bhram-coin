//! K = F_2[x]/(x^64 + x^4 + x^3 + x + 1), bit i of a word at x^i, and F = K[y]/(y^3 + y + 1), whose
//! 2^192 elements are three words, constant term first. Adding is XOR in both.
use core::ops::{Add, AddAssign, Mul, MulAssign};

/// The low terms of the modulus of K: x^64 = x^4 + x^3 + x + 1.
const LOW: u64 = 0b1_1011;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct K(pub u64);

/// Carry-less product of two words, as (low, high).
pub(crate) fn clmul(a: u64, b: u64) -> (u64, u64) {
    let (mut lo, mut hi) = (0u64, 0u64);
    for i in 0..64 {
        if b >> i & 1 == 1 {
            lo ^= a << i;
            if i > 0 {
                hi ^= a >> (64 - i);
            }
        }
    }
    (lo, hi)
}

/// Reduces hi * x^64 + lo.
pub(crate) fn reduce(lo: u64, hi: u64) -> u64 {
    // hi * x^64 = hi * LOW, which has degree below 68; fold the 4 bits above 64 once more.
    let (l1, h1) = clmul(hi, LOW);
    let (l2, _) = clmul(h1, LOW);
    lo ^ l1 ^ l2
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
    pub fn pow(self, mut e: u128) -> F {
        let (mut r, mut b) = (F::ONE, self);
        while e > 0 {
            if e & 1 == 1 {
                r = r * b;
            }
            b = b * b;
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
            a128 = a128 * a128;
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
        let mut c = [K::ZERO; 5];
        for i in 0..3 {
            for j in 0..3 {
                c[i + j] += a[i] * b[j];
            }
        }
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
        assert_eq!(K(1 << 63) * K(2), K(LOW));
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
            assert_eq!((a * b) * d, a * (b * d));
            assert_eq!(a * (b + d), a * b + a * d);
            assert_eq!(a * a.inv().unwrap(), F::ONE);
        }
        // y^3 + y + 1 = 0
        let y = F([K::ZERO, K::ONE, K::ZERO]);
        assert_eq!(y * y * y + y + F::ONE, F::ZERO);
    }
}
