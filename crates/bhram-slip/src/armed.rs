//! Armed money: locked for one shop before the tap, finished at the tap
//! by a few hashes, without a network.
//!
//! The amount is signed by showing secrets. The contract holds the
//! hashes of up to 24 secrets; the i-th stands for `2^i` grains. To sign
//! 5 grains the payer shows secrets 0 and 2. The shop can leave secrets
//! out, which only lowers the amount, and cannot invent one.

use crate::hash::hash;
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::error::{CoreError, Result};
use bhram_core::hash::sha3_256;
use zeroize::Zeroizing;

/// The contract, in BHRAM Script.
pub const CONTRACT: &str = include_str!("../contracts/armed.bhs");
pub const MAX_MARKS: usize = 24;
/// The shop has to get its call into a block before the end. It takes
/// no promise later than this before it.
pub const SHOP_MARGIN_MS: u64 = 60 * 60 * 1000;

/// What the shop reads from the final contract on the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Armed {
    pub contract: [u8; 32],
    /// Micro-BHRAM in the pot.
    pub pot: u64,
    /// Micro-BHRAM of the smallest step.
    pub grain: u64,
    pub marks: Vec<[u8; 32]>,
    pub end_ms: u64,
}

pub struct ArmedKeys {
    secrets: Vec<Zeroizing<[u8; 32]>>,
    /// Never show secrets for a second amount: the shop could join both.
    signed: Option<u32>,
}

impl ArmedKeys {
    /// Enough marks for `pot / grain`, or an error if 24 do not do.
    pub fn new(wallet: &[u8; 32], salt: &[u8; 16], pot: u64, grain: u64) -> Result<Self> {
        let most = pot
            .checked_div(grain)
            .filter(|n| *n > 0)
            .ok_or(CoreError::Invalid("grain"))?;
        let marks = most.ilog2() as u8 + 1;
        if usize::from(marks) > MAX_MARKS {
            return Err(CoreError::TooLarge("pot in grains"));
        }
        let secrets = (0..marks)
            .map(|i| Zeroizing::new(hash(wallet, &[b"armed", salt, &[i]])))
            .collect();
        Ok(Self {
            secrets,
            signed: None,
        })
    }
    pub fn marks(&self) -> Vec<[u8; 32]> {
        self.secrets.iter().map(|s| sha3_256(&**s)).collect()
    }
    /// What the wallet wrote down before it sent a promise.
    pub fn restore(&mut self, signed: Option<u32>) {
        self.signed = signed;
    }
    /// The caller writes `grains` to disk before it sends the promise.
    pub fn promise(&mut self, armed: &Armed, grains: u32) -> Result<Promise> {
        if armed.marks != self.marks() {
            return Err(CoreError::Rule("another contract's marks"));
        }
        if worth(armed.grain, grains).is_none_or(|v| v > armed.pot) {
            return Err(CoreError::Rule("more than is armed"));
        }
        if self.signed.is_some_and(|s| s != grains) {
            return Err(CoreError::Rule("another amount is signed already"));
        }
        self.signed = Some(grains);
        Ok(Promise {
            contract: armed.contract,
            grains,
            shown: (0u32..)
                .zip(&self.secrets)
                .filter(|(i, _)| grains >> i & 1 == 1)
                .map(|(_, s)| **s)
                .collect(),
        })
    }
}

fn worth(grain: u64, grains: u32) -> Option<u64> {
    grain.checked_mul(grains.into())
}

/// What crosses at the tap: 36 bytes and 32 for every set bit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promise {
    pub contract: [u8; 32],
    pub grains: u32,
    /// One secret for each set bit of `grains`, lowest first.
    pub shown: Vec<[u8; 32]>,
}

impl Promise {
    /// The shop's whole check, offline. `asked` is the price in
    /// micro-BHRAM. The contract itself must have been final before.
    pub fn check(&self, armed: &Armed, asked: u64, now_ms: u64) -> Result<()> {
        if self.contract != armed.contract {
            return Err(CoreError::Rule("a promise of another contract"));
        }
        if now_ms.saturating_add(SHOP_MARGIN_MS) >= armed.end_ms {
            return Err(CoreError::Rule("too close to the end"));
        }
        let worth = worth(armed.grain, self.grains).ok_or(CoreError::AmountRange)?;
        if worth < asked || worth > armed.pot {
            return Err(CoreError::Rule("not the price"));
        }
        // Bits without a mark would be worth nothing in the contract.
        if armed.marks.len() > MAX_MARKS || self.grains >> armed.marks.len() != 0 {
            return Err(CoreError::Invalid("grains"));
        }
        if self.shown.len() != self.grains.count_ones() as usize {
            return Err(CoreError::Invalid("number of secrets"));
        }
        let set = (0u32..)
            .zip(&armed.marks)
            .filter(|(i, _)| self.grains >> i & 1 == 1);
        for ((_, mark), secret) in set.zip(&self.shown) {
            if sha3_256(secret) != *mark {
                return Err(CoreError::BadSignature);
            }
        }
        Ok(())
    }

    /// The argument of the contract's `collect`: one entry a mark, empty
    /// where nothing is shown.
    pub fn argument(&self, marks: usize) -> Vec<Vec<u8>> {
        let mut shown = self.shown.iter();
        (0..marks)
            .map(|i| match self.grains.checked_shr(i as u32) {
                Some(n) if n & 1 == 1 => shown.next().map(|s| s.to_vec()).unwrap_or_default(),
                _ => Vec::new(),
            })
            .collect()
    }
}

impl Encode for Promise {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.contract);
        out.extend_from_slice(&self.grains.to_le_bytes());
        out.extend_from_slice(self.shown.as_flattened());
    }
}
impl Decode for Promise {
    const MAX_BYTES: usize = 32 + 4 + 32 * MAX_MARKS;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (contract, grains) = (r.array()?, r.u32()?);
        if grains >> MAX_MARKS != 0 {
            return Err(CoreError::Invalid("grains"));
        }
        let shown = (0..grains.count_ones())
            .map(|_| r.array())
            .collect::<Result<_>>()?;
        Ok(Self {
            contract,
            grains,
            shown,
        })
    }
}
