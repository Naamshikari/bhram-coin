//! The four spending conditions a note can carry, and the material a
//! spender presents for them. The rules that decide a spend are in the
//! `bhram-script` gate; this module only says which locks are
//! well-formed, so a note nobody could ever spend is not created.
//!
//! All times are unix milliseconds compared with the block timestamp.

use crate::encoding::{put_bytes, put_list, Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, OwnerCommit};
use crate::params::{MAX_MULTI_KEY_MEMBERS, MAX_PREIMAGE_BYTES};
use crate::Amount;
use alloc::vec::Vec;

/// Times past this (year 2286) are refused as unit mistakes.
pub const MAX_TIME_MS: u64 = 10_000_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lock {
    /// The note's owner may spend from `unlock_at_ms` on.
    Timelock { unlock_at_ms: u64 },
    /// Before `refund_at_ms` the note's owner (the named recipient) may
    /// spend by revealing the preimage of the SHA3-256 `hash`. From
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
    /// `spender` may take up to `limit` (fee included) per period; the
    /// rest goes back into the same lock. If `revocable`, the note's
    /// owner may take everything back at any time.
    Allowance {
        spender: OwnerCommit,
        limit: Amount,
        period_ms: u64,
        /// Period 0 starts here; nothing can be taken earlier.
        start_ms: u64,
        /// Period of the latest withdrawal and the total taken in it.
        period: u64,
        spent: Amount,
        revocable: bool,
    },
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
        let rule = |ok: bool, why| if ok { Ok(()) } else { Err(CoreError::Rule(why)) };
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
            Self::Allowance {
                spender,
                limit,
                period_ms,
                start_ms,
                period,
                spent,
                ..
            } => {
                rule(
                    !limit.is_zero() && spent <= limit,
                    "allowance limit out of range",
                )?;
                rule(
                    (Self::MIN_PERIOD_MS..=MAX_TIME_MS).contains(period_ms),
                    "allowance period out of range",
                )?;
                rule(
                    time_ok(*start_ms) && *period <= MAX_TIME_MS,
                    "allowance start out of range",
                )?;
                rule(!spender.is_zero(), "allowance has no spender")
            }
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
            Self::Allowance {
                spender,
                limit,
                period_ms,
                start_ms,
                period,
                spent,
                revocable,
            } => {
                out.push(3);
                spender.encode(out);
                limit.encode(out);
                period_ms.encode(out);
                start_ms.encode(out);
                period.encode(out);
                spent.encode(out);
                out.push(u8::from(*revocable));
            }
        }
    }
}
impl Decode for Lock {
    const MAX_BYTES: usize = 6 + 32 * MAX_MULTI_KEY_MEMBERS;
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
            3 => Self::Allowance {
                spender: Decode::decode(r)?,
                limit: Decode::decode(r)?,
                period_ms: r.u64()?,
                start_ms: r.u64()?,
                period: r.u64()?,
                spent: Decode::decode(r)?,
                revocable: r.bool()?,
            },
            _ => return Err(CoreError::Invalid("lock kind")),
        })
    }
}

/// How an input is being spent. Part of the signed transaction.
#[derive(Clone, PartialEq, Eq)]
pub enum Unlock {
    /// Signature only: an unlocked note, a timelock, a multi_key, or
    /// the owner revoking an allowance.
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
    const MAX_BYTES: usize = 5 + MAX_PREIMAGE_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Key,
            1 => {
                let preimage = r.bytes(MAX_PREIMAGE_BYTES, "preimage")?;
                if preimage.is_empty() {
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
