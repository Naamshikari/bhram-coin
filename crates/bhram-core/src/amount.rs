use crate::encoding::{Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::params::{DECIMALS, MICRO_PER_BHRAM, SUPPLY_CAP_MICRO};
use alloc::vec::Vec;
use core::{fmt, str::FromStr};

/// Micro-BHRAM. Always between zero and the supply cap: there is no way
/// to construct or decode a larger one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Amount(u64);

impl Amount {
    pub const ZERO: Self = Self(0);
    pub const CAP: Self = Self(SUPPLY_CAP_MICRO);

    pub const fn from_micro(micro: u64) -> Result<Self> {
        if micro > SUPPLY_CAP_MICRO {
            return Err(CoreError::AmountRange);
        }
        Ok(Self(micro))
    }
    pub const fn micro(self) -> u64 {
        self.0
    }
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
    pub fn checked_add(self, other: Self) -> Result<Self> {
        self.0
            .checked_add(other.0)
            .ok_or(CoreError::AmountRange)
            .and_then(Self::from_micro)
    }
    pub fn checked_sub(self, other: Self) -> Result<Self> {
        self.0
            .checked_sub(other.0)
            .map(Self)
            .ok_or(CoreError::AmountRange)
    }
    pub fn sum(items: impl IntoIterator<Item = Self>) -> Result<Self> {
        items
            .into_iter()
            .try_fold(Self::ZERO, |acc, a| acc.checked_add(a))
    }
    /// `floor(self * num / den)`; refuses a zero divisor and any result
    /// over the cap.
    pub fn mul_div(self, num: u64, den: u64) -> Result<Self> {
        let product = u128::from(self.0) * u128::from(num);
        let q = product
            .checked_div(u128::from(den))
            .ok_or(CoreError::AmountRange)?;
        u64::try_from(q)
            .map_err(|_| CoreError::AmountRange)
            .and_then(Self::from_micro)
    }
}

/// Decimal BHRAM without trailing zeros, for example `1.5`.
impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (whole, mut frac) = (self.0 / MICRO_PER_BHRAM, self.0 % MICRO_PER_BHRAM);
        if frac == 0 {
            return write!(f, "{whole}");
        }
        let mut width = DECIMALS as usize;
        while frac % 10 == 0 {
            frac /= 10;
            width -= 1;
        }
        write!(f, "{whole}.{frac:0width$}")
    }
}
impl fmt::Debug for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Amount({} micro)", self.0)
    }
}
/// Decimal BHRAM typed by a person: digits, optionally a point and one
/// to six more digits. No sign, exponent, spaces or separators, and
/// nothing is ever rounded.
impl FromStr for Amount {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<Self> {
        let bad = CoreError::Invalid("amount");
        let digits = |t: &str| -> Result<u64> {
            if t.is_empty() || t.len() > 19 || !t.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad);
            }
            t.parse().map_err(|_| bad)
        };
        let (whole, frac) = match s.split_once('.') {
            None => (s, None),
            Some((w, f)) => (w, Some(f)),
        };
        let mut micro = 0u64;
        if let Some(f) = frac {
            let missing = (DECIMALS as usize).checked_sub(f.len()).ok_or(bad)?;
            micro = digits(f)?;
            for _ in 0..missing {
                micro = micro.checked_mul(10).ok_or(bad)?;
            }
        }
        digits(whole)?
            .checked_mul(MICRO_PER_BHRAM)
            .and_then(|w| w.checked_add(micro))
            .ok_or(CoreError::AmountRange)
            .and_then(Self::from_micro)
    }
}
impl Encode for Amount {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
    }
}
impl Decode for Amount {
    const MAX_BYTES: usize = 8;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Self::from_micro(r.u64()?)
    }
}
