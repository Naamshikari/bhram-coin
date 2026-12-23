//! The four spending conditions a note can carry, and the material a
//! spender presents for them. The rules that decide a spend are in the
//! `bhram-script` gate; this module only says which locks are
//! well-formed, so a note nobody could ever spend is not created.
//!
//! All times are unix milliseconds compared with the block timestamp.

use crate::encoding::{put_bytes, put_list, put_option, Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, OwnerCommit};
use crate::params::{MAX_MULTI_KEY_MEMBERS, MAX_PAYEES, PREIMAGE_BYTES};
use crate::Amount;
use alloc::vec::Vec;

/// Times past this (year 2286) are refused as unit mistakes.
pub const MAX_TIME_MS: u64 = 10_000_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lock {
    /// The note's owner may spend from `unlock_at_ms` on.
    Timelock { unlock_at_ms: u64 },
    /// Before `refund_at_ms` the note's owner (the named recipient) may
    /// spend by revealing the 32 bytes whose SHA3-256 is `hash`. From
    /// `refund_at_ms` on only `refund_to` may spend.
    Hashlock {
        hash: [u8; 32],
        refund_to: OwnerCommit,
        refund_at_ms: u64,
    },
    /// Any `threshold` of `members` together. The note's owner field is
    /// [`Lock::multi_key_owner`] of the same list.
    MultiKey {
        threshold: u8,
        /// Strictly ascending, so a member list has one form.
        members: Vec<OwnerCommit>,
    },
    /// A budget for somebody else: a child, a subscription, a software
    /// agent.
    Allowance(Allowance),
}

/// `spender` may take up to `limit` (fee included) per period; the rest
/// goes back into the same lock. The note's value is the whole budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowance {
    pub spender: OwnerCommit,
    pub limit: Amount,
    pub period_ms: u64,
    /// Period 0 starts here; nothing can be taken earlier.
    pub start_ms: u64,
    /// From this moment the spender can take nothing and the note's
    /// owner can take everything back.
    pub expires_at_ms: Option<u64>,
    /// If not empty, the spender can only pay these owners, in a
    /// transaction that does nothing else. Strictly ascending.
    pub payees: Vec<OwnerCommit>,
    /// The note's owner may take everything back at any time.
    pub revocable: bool,
    /// Period of the latest withdrawal and the total taken in it. The
    /// only fields that change from one note to the next.
    pub period: u64,
    pub spent: Amount,
}

impl Allowance {
    fn check(&self) -> Result<()> {
        let rule = |ok: bool, why| {
            if ok {
                Ok(())
            } else {
                Err(CoreError::Rule(why))
            }
        };
        rule(
            !self.limit.is_zero() && self.spent <= self.limit,
            "allowance limit out of range",
        )?;
        rule(
            (Lock::MIN_PERIOD_MS..=MAX_TIME_MS).contains(&self.period_ms),
            "allowance period out of range",
        )?;
        rule(
            (1..=MAX_TIME_MS).contains(&self.start_ms) && self.period <= MAX_TIME_MS,
            "allowance start out of range",
        )?;
        rule(
            self.expires_at_ms
                .is_none_or(|t| t > self.start_ms && t <= MAX_TIME_MS),
            "allowance expiry out of range",
        )?;
        rule(!self.spender.is_zero(), "allowance has no spender")?;
        rule(
            self.payees.len() <= MAX_PAYEES && strictly_ascending(&self.payees),
            "allowance payees must be distinct, sorted and at most 16",
        )
    }
}
impl Encode for Allowance {
    fn encode(&self, out: &mut Vec<u8>) {
        self.spender.encode(out);
        self.limit.encode(out);
        self.period_ms.encode(out);
        self.start_ms.encode(out);
        put_option(out, &self.expires_at_ms);
        put_list(out, &self.payees);
        out.push(u8::from(self.revocable));
        self.period.encode(out);
        self.spent.encode(out);
    }
}
impl Decode for Allowance {
    const MAX_BYTES: usize = 32 + 8 * 5 + 9 + 4 + 32 * MAX_PAYEES + 1;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            spender: Decode::decode(r)?,
            limit: Decode::decode(r)?,
            period_ms: r.u64()?,
            start_ms: r.u64()?,
            expires_at_ms: r.option()?,
            payees: r.list(MAX_PAYEES, "payees")?,
            revocable: r.bool()?,
            period: r.u64()?,
            spent: Decode::decode(r)?,
        })
    }
}

impl Lock {
    /// Shortest allowance period: one minute, so that ordinary block
    /// delay does not decide which period a payment lands in.
    pub const MIN_PERIOD_MS: u64 = 60_000;

    /// Owner field of a multi_key note, and so its address.
    pub fn multi_key_owner(threshold: u8, members: &[OwnerCommit]) -> OwnerCommit {
        let mut list = Vec::new();
        put_list(&mut list, members);
        OwnerCommit(tagged_hash("multi-key-owner", &[&[threshold], &list]))
    }

    /// Is this lock well-formed on a note owned by `owner`?
    pub fn check(&self, owner: &OwnerCommit) -> Result<()> {
        let time_ok = |t: u64| (1..=MAX_TIME_MS).contains(&t);
        let rule = |ok: bool, why| {
            if ok {
                Ok(())
            } else {
                Err(CoreError::Rule(why))
            }
        };
        match self {
            Self::Timelock { unlock_at_ms } => {
                rule(time_ok(*unlock_at_ms), "timelock time out of range")
            }
            Self::Hashlock {
                refund_to,
                refund_at_ms,
                ..
            } => {
                rule(time_ok(*refund_at_ms), "hashlock refund time out of range")?;
                rule(!refund_to.is_zero(), "hashlock has no refund owner")
            }
            Self::MultiKey { threshold, members } => {
                let k = usize::from(*threshold);
                rule(
                    k > 0 && k <= members.len() && members.len() <= MAX_MULTI_KEY_MEMBERS,
                    "multi_key threshold out of range",
                )?;
                rule(
                    strictly_ascending(members),
                    "multi_key members must be distinct and sorted",
                )?;
                rule(
                    *owner == Self::multi_key_owner(*threshold, members),
                    "multi_key owner does not match its members",
                )
            }
            Self::Allowance(a) => a.check(),
        }
    }
}

pub(crate) fn strictly_ascending<T: Ord>(items: &[T]) -> bool {
    items.iter().zip(items.iter().skip(1)).all(|(a, b)| a < b)
}

impl Encode for Lock {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Timelock { unlock_at_ms } => {
                out.push(0);
                unlock_at_ms.encode(out);
            }
            Self::Hashlock {
                hash,
                refund_to,
                refund_at_ms,
            } => {
                out.push(1);
                out.extend_from_slice(hash);
                refund_to.encode(out);
                refund_at_ms.encode(out);
            }
            Self::MultiKey { threshold, members } => {
                out.push(2);
                out.push(*threshold);
                put_list(out, members);
            }
            Self::Allowance(a) => {
                out.push(3);
                a.encode(out);
            }
        }
    }
}
impl Decode for Lock {
    // The longest kind is an allowance with a full payee list.
    const MAX_BYTES: usize = 1 + Allowance::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Timelock {
                unlock_at_ms: r.u64()?,
            },
            1 => Self::Hashlock {
                hash: r.array()?,
                refund_to: Decode::decode(r)?,
                refund_at_ms: r.u64()?,
            },
            2 => Self::MultiKey {
                threshold: r.u8()?,
                members: r.list(MAX_MULTI_KEY_MEMBERS, "multi_key members")?,
            },
            3 => Self::Allowance(Decode::decode(r)?),
            _ => return Err(CoreError::Invalid("lock kind")),
        })
    }
}

/// How an input is being spent. Part of the signed transaction.
#[derive(Clone, PartialEq, Eq)]
pub enum Unlock {
    /// Signature only: an unlocked note, a timelock, a multi_key, or
    /// the owner taking back an allowance.
    Key,
    /// Hashlock: the recipient claims with the secret.
    Claim { preimage: Vec<u8> },
    /// Hashlock: the refund owner takes the note back.
    Refund,
    /// Allowance: the spender takes this period's money.
    Draw,
}
impl core::fmt::Debug for Unlock {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // A wallet may log a draft: the secret is public only once sent.
        f.write_str(match self {
            Self::Key => "Key",
            Self::Claim { .. } => "Claim(preimage hidden)",
            Self::Refund => "Refund",
            Self::Draw => "Draw",
        })
    }
}
impl Encode for Unlock {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Key => out.push(0),
            Self::Claim { preimage } => {
                out.push(1);
                put_bytes(out, preimage);
            }
            Self::Refund => out.push(2),
            Self::Draw => out.push(3),
        }
    }
}
impl Decode for Unlock {
    const MAX_BYTES: usize = 5 + PREIMAGE_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Key,
            1 => {
                let preimage = r.bytes(PREIMAGE_BYTES, "preimage")?;
                if preimage.len() != PREIMAGE_BYTES {
                    return Err(CoreError::Invalid("preimage"));
                }
                Self::Claim { preimage }
            }
            2 => Self::Refund,
            3 => Self::Draw,
            _ => return Err(CoreError::Invalid("unlock kind")),
        })
    }
}

const _: () = assert!(6 + 32 * MAX_MULTI_KEY_MEMBERS <= Lock::MAX_BYTES);
