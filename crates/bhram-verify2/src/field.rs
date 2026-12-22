//! The base field F_p, p = 2^31 - 2^27 + 1, and its extension
//! E = F_p[X]/(X^5 - 2). Section 2 of PRIVATE-SPEC.md.
//!
//! Plain arithmetic on canonical values (0 <= v < p) in u64; nothing is
//! clever, everything is meant to be read.

pub const P: u32 = 0x7800_0001;
const P64: u64 = P as u64;

/// An element of F_p, always canonical.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct F(u32);

impl F {
    pub const ZERO: F = F(0);
    pub const ONE: F = F(1);

    /// The element with this integer value, reduced mod p.
    pub const fn new(v: u64) -> F {
        F((v % P64) as u32)
    }

    /// The element `-v` for a small integer v.
    pub fn neg_int(v: u64) -> F {
        F::new(v).neg()
    }

    pub fn value(self) -> u32 {
        self.0
    }

    pub fn add(self, o: F) -> F {
        F::new(self.0 as u64 + o.0 as u64)
    }

    pub fn sub(self, o: F) -> F {
        F::new(self.0 as u64 + P64 - o.0 as u64)
    }

    pub fn neg(self) -> F {
        F::ZERO.sub(self)
    }

    pub const fn mul(self, o: F) -> F {
        F::new(self.0 as u64 * o.0 as u64)
    }

    pub const fn pow(self, mut e: u64) -> F {
        let mut base = self;
        let mut acc = F::ONE;
        while e > 0 {
            if e & 1 == 1 {
                acc = acc.mul(base);
            }
            base = base.mul(base);
            e >>= 1;
        }
        acc
    }

    /// Inverse by Fermat; the inverse of 0 is given as 0 and callers
    /// check for zero themselves where it matters.
    pub const fn inv(self) -> F {
        self.pow(P64 - 2)
    }

    /// Byte form (section 2): 4 bytes LE of v * 2^32 mod p.
    pub fn to_bytes(self) -> [u8; 4] {
        let m = ((self.0 as u64) << 32) % P64;
        (m as u32).to_le_bytes()
    }

    /// Reads the byte form; None if the u32 is not below p.
    pub fn from_bytes(b: [u8; 4]) -> Option<F> {
        let u = u32::from_le_bytes(b);
        if u >= P {
            return None;
        }
        Some(F::new(u as u64).mul(TWO_POW_MINUS_32))
    }
}

/// 2^-32 mod p.
const TWO_POW_MINUS_32: F = F::new(1u64 << 32).inv();

/// g(k) = 0x1A427A41 ^ (2^(27-k)), of order 2^k (k <= 27).
pub fn g(k: u32) -> F {
    let base = F(0x1A42_7A41);
    let mut x = base;
    let mut i = k;
    while i < 27 {
        x = x.mul(x);
        i += 1;
    }
    x
}

/// rev(i, k): the k low bits of i reversed.
pub fn rev(i: usize, k: u32) -> usize {
    let mut r = 0usize;
    for b in 0..k {
        if (i >> b) & 1 == 1 {
            r |= 1 << (k - 1 - b);
        }
    }
    r
}

/// The coset shift.
pub const SHIFT: u64 = 31;

/// An element of E: (c0..c4), c0 the constant.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct E(pub [F; 5]);

/// W in X^5 = W.
const W: u64 = 2;

impl E {
    pub const ZERO: E = E([F::ZERO; 5]);
    pub const ONE: E = E([F::ONE, F::ZERO, F::ZERO, F::ZERO, F::ZERO]);

    pub fn from_f(x: F) -> E {
        E([x, F::ZERO, F::ZERO, F::ZERO, F::ZERO])
    }

    /// The generator X of E over F_p.
    pub fn x() -> E {
        E([F::ZERO, F::ONE, F::ZERO, F::ZERO, F::ZERO])
    }

    pub fn add(self, o: E) -> E {
        let mut r = [F::ZERO; 5];
        for (i, ri) in r.iter_mut().enumerate() {
            *ri = self.0[i].add(o.0[i]);
        }
        E(r)
    }

    pub fn sub(self, o: E) -> E {
        let mut r = [F::ZERO; 5];
        for (i, ri) in r.iter_mut().enumerate() {
            *ri = self.0[i].sub(o.0[i]);
        }
        E(r)
    }

    pub fn add_f(self, o: F) -> E {
        self.add(E::from_f(o))
    }

    pub fn sub_f(self, o: F) -> E {
        self.sub(E::from_f(o))
    }

    pub fn mul_f(self, o: F) -> E {
        let mut r = [F::ZERO; 5];
        for (i, ri) in r.iter_mut().enumerate() {
            *ri = self.0[i].mul(o);
        }
        E(r)
    }

    pub fn mul(self, o: E) -> E {
        // Schoolbook product, then X^(5+k) = 2 X^k.
        let mut wide = [F::ZERO; 9];
        for i in 0..5 {
            for j in 0..5 {
                wide[i + j] = wide[i + j].add(self.0[i].mul(o.0[j]));
            }
        }
        let mut r = [F::ZERO; 5];
        for k in 0..5 {
            r[k] = wide[k];
            if k + 5 < 9 {
                r[k] = r[k].add(wide[k + 5].mul(F::new(W)));
            }
        }
        E(r)
    }

    pub fn square(self) -> E {
        self.mul(self)
    }

    pub fn pow(self, mut e: u64) -> E {
        let mut base = self;
        let mut acc = E::ONE;
        while e > 0 {
            if e & 1 == 1 {
                acc = acc.mul(base);
            }
            base = base.square();
            e >>= 1;
        }
        acc
    }

    pub fn is_zero(self) -> bool {
        self == E::ZERO
    }

    /// The Frobenius map a -> a^p. With X^p = X * 2^((p-1)/5), the
    /// coefficient of X^i is multiplied by 2^(i (p-1)/5).
    pub fn frobenius(self) -> E {
        let z = F::new(W).pow((P64 - 1) / 5);
        let mut r = [F::ZERO; 5];
        let mut zi = F::ONE;
        for (i, ri) in r.iter_mut().enumerate() {
            *ri = self.0[i].mul(zi);
            zi = zi.mul(z);
        }
        E(r)
    }

    /// Inverse: a^-1 = a^(r-1) / N(a), r = 1 + p + p^2 + p^3 + p^4, where
    /// a^(r-1) = a^p a^(p^2) a^(p^3) a^(p^4) and N(a) = a * a^(r-1) is in F.
    /// None for zero.
    pub fn inv(self) -> Option<E> {
        if self.is_zero() {
            return None;
        }
        let f1 = self.frobenius();
        let f2 = f1.frobenius();
        let f3 = f2.frobenius();
        let f4 = f3.frobenius();
        let conj = f1.mul(f2).mul(f3).mul(f4);
        let norm = self.mul(conj);
        // The norm lies in F: its other coefficients are zero.
        let n = norm.0[0];
        if n == F::ZERO {
            return None;
        }
        Some(conj.mul_f(n.inv()))
    }

    pub fn to_bytes(self) -> [u8; 20] {
        let mut out = [0u8; 20];
        for (i, c) in self.0.iter().enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&c.to_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_orders() {
        for k in 0..=27u32 {
            let x = g(k);
            assert_eq!(x.pow(1u64 << k), F::ONE);
            if k > 0 {
                assert_ne!(x.pow(1u64 << (k - 1)), F::ONE);
            }
        }
    }

    #[test]
    fn byte_form_round_trip() {
        for v in [0u64, 1, 2, 12345, P64 - 1] {
            let x = F::new(v);
            assert_eq!(F::from_bytes(x.to_bytes()), Some(x));
        }
        assert_eq!(F::from_bytes(P.to_le_bytes()), None);
        // 1 is stored as 2^32 mod p.
        assert_eq!(
            u32::from_le_bytes(F::ONE.to_bytes()) as u64,
            (1u64 << 32) % P64
        );
    }

    #[test]
    fn extension_inverse() {
        let a = E([F::new(3), F::new(7), F::new(0), F::new(P64 - 5), F::new(99)]);
        let b = a.inv();
        assert_eq!(b.map(|b| a.mul(b)), Some(E::ONE));
        assert_eq!(E::x().pow(5), E::from_f(F::new(2)));
        assert_eq!(E::ZERO.inv(), None);
    }

    #[test]
    fn rev_bits() {
        assert_eq!(rev(1, 3), 4);
        assert_eq!(rev(6, 3), 3);
        assert_eq!(rev(0b10110, 5), 0b01101);
    }
}
