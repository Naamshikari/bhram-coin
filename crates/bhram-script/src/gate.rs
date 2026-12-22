//! The one gate every spend passes.

use bhram_core::hash::sha3_256;
use bhram_core::{Amount, Lock, Note, OwnerCommit, Tx, TxOut, Unlock};
use core::fmt;

/// What the ledger knows about the block being applied. The only clock
/// scripts see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockContext {
    pub height: u64,
    pub time_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GateError {
    /// The notes handed in are not the transaction's inputs, in order.
    NotesDoNotMatch,
    /// The unlock presented does not fit the note's lock.
    WrongUnlock,
    /// A key this note needs did not sign.
    NotSigned,
    /// The lock opens later.
    TooEarly,
    /// The recipient's time is over; only the refund is left.
    TooLate,
    WrongSecret,
    /// Fewer multi_key members signed than the threshold.
    TooFewSigners,
    /// Allowance: nothing, or more than what is left for this period.
    OverLimit,
    /// Allowance: the first output is not the exact remaining allowance.
    /// Also happens when the block landed in a later period than the
    /// spender planned for; build the payment again.
    WrongRemainder,
    /// Two allowances drawn in one transaction.
    TwoDraws,
}
impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotesDoNotMatch => "notes do not match the inputs",
            Self::WrongUnlock => "this note is not spent this way",
            Self::NotSigned => "the key this note needs did not sign",
            Self::TooEarly => "this note is still locked",
            Self::TooLate => "the time to claim is over",
            Self::WrongSecret => "the secret does not match",
            Self::TooFewSigners => "not enough members signed",
            Self::OverLimit => "not within the allowance for this period",
            Self::WrongRemainder => "the remaining allowance is not returned exactly",
            Self::TwoDraws => "only one allowance per transaction",
        })
    }
}
impl core::error::Error for GateError {}

/// May `tx` spend `notes` in this block?
///
/// `notes` are the ledger's own records of the inputs, in input order.
/// The caller has already run [`Tx::check`], so every listed signer
/// really signed. Balance and double spends are the ledger's to check.
///
/// The fee needs no special rule: it is part of the balance, so a locked
/// note can pay its own. For an allowance it counts as money taken.
pub fn check_spends(tx: &Tx, notes: &[Note], block: &BlockContext) -> Result<(), GateError> {
    if tx.inputs.len() != notes.len() || tx.inputs.iter().zip(notes).any(|(i, n)| i.note != n.id) {
        return Err(GateError::NotesDoNotMatch);
    }
    let signers = tx.signer_commits();
    let need = |who: &OwnerCommit| {
        if signers.contains(who) {
            Ok(())
        } else {
            Err(GateError::NotSigned)
        }
    };
    let now = block.time_ms;
    let mut drawn = false;
    for (input, note) in tx.inputs.iter().zip(notes) {
        match (&note.lock, &input.unlock) {
            (None, Unlock::Key) => need(&note.owner)?,
            (Some(Lock::Timelock { unlock_at_ms }), Unlock::Key) => {
                need(&note.owner)?;
                if now < *unlock_at_ms {
                    return Err(GateError::TooEarly);
                }
            }
            (
                Some(Lock::Hashlock {
                    hash, refund_at_ms, ..
                }),
                Unlock::Claim { preimage },
            ) => {
                need(&note.owner)?;
                if now >= *refund_at_ms {
                    return Err(GateError::TooLate);
                }
                if sha3_256(preimage) != *hash {
                    return Err(GateError::WrongSecret);
                }
            }
            (
                Some(Lock::Hashlock {
                    refund_to,
                    refund_at_ms,
                    ..
                }),
                Unlock::Refund,
            ) => {
                need(refund_to)?;
                if now < *refund_at_ms {
                    return Err(GateError::TooEarly);
                }
            }
            (Some(Lock::MultiKey { threshold, members }), Unlock::Key) => {
                // Members are distinct: a note with a repeated member is
                // refused when it is created.
                let signed = members.iter().filter(|m| signers.contains(m)).count();
                if signed == 0 || signed < usize::from(*threshold) {
                    return Err(GateError::TooFewSigners);
                }
            }
            (Some(Lock::Allowance { revocable, .. }), Unlock::Key) => {
                if !revocable {
                    return Err(GateError::WrongUnlock);
                }
                need(&note.owner)?;
            }
            (Some(Lock::Allowance { spender, .. }), Unlock::Draw) => {
                need(spender)?;
                // One returned output cannot stand for two allowances.
                if drawn {
                    return Err(GateError::TwoDraws);
                }
                drawn = true;
                check_draw(note, tx.outputs.first(), now)?;
            }
            _ => return Err(GateError::WrongUnlock),
        }
    }
    Ok(())
}

fn check_draw(note: &Note, first: Option<&TxOut>, now: u64) -> Result<(), GateError> {
    // A first output that goes back to the owner under an allowance is
    // the remainder. Without one, the whole note is being taken.
    let returned = match first {
        Some(out)
            if out.owner == note.owner && matches!(out.lock, Some(Lock::Allowance { .. })) =>
        {
            out.value
        }
        _ => Amount::ZERO,
    };
    let taken = note
        .value
        .checked_sub(returned)
        .map_err(|_| GateError::WrongRemainder)?;
    match draw(note, taken, now)? {
        None => Ok(()),
        // Compared whole: value, owner and every field of the lock.
        Some(expected) if first == Some(&expected) => Ok(()),
        Some(_) => Err(GateError::WrongRemainder),
    }
}

/// Take `amount` (the fee included) from an allowance at `time_ms`.
/// Returns the output that must be first in the transaction, or `None`
/// when nothing remains. Wallets build with this and the gate checks
/// with it, so they cannot disagree.
pub fn draw(note: &Note, amount: Amount, time_ms: u64) -> Result<Option<TxOut>, GateError> {
    let Some(Lock::Allowance {
        spender,
        limit,
        period_ms,
        start_ms,
        period: last_period,
        spent,
        revocable,
    }) = &note.lock
    else {
        return Err(GateError::WrongUnlock);
    };
    let elapsed = time_ms.checked_sub(*start_ms).ok_or(GateError::TooEarly)?;
    let period = elapsed
        .checked_div(*period_ms)
        .ok_or(GateError::WrongUnlock)?;
    // A lock may be created with its first period in the future.
    if period < *last_period {
        return Err(GateError::TooEarly);
    }
    let used = if period == *last_period {
        *spent
    } else {
        Amount::ZERO
    };
    let spent = used.checked_add(amount).map_err(|_| GateError::OverLimit)?;
    if amount.is_zero() || spent > *limit {
        return Err(GateError::OverLimit);
    }
    let rest = note
        .value
        .checked_sub(amount)
        .map_err(|_| GateError::OverLimit)?;
    if rest.is_zero() {
        return Ok(None);
    }
    Ok(Some(TxOut {
        value: rest,
        owner: note.owner,
        lock: Some(Lock::Allowance {
            spender: *spender,
            limit: *limit,
            period_ms: *period_ms,
            start_ms: *start_ms,
            period,
            spent,
            revocable: *revocable,
        }),
    }))
}

/// Most that [`draw`] allows at `time_ms`; zero if nothing.
pub fn drawable(note: &Note, time_ms: u64) -> Amount {
    let Some(Lock::Allowance {
        limit,
        period_ms,
        start_ms,
        period,
        spent,
        ..
    }) = &note.lock
    else {
        return Amount::ZERO;
    };
    let now = time_ms
        .checked_sub(*start_ms)
        .and_then(|e| e.checked_div(*period_ms));
    let left = match now {
        Some(p) if p == *period => limit.checked_sub(*spent).unwrap_or(Amount::ZERO),
        Some(p) if p > *period => *limit,
        _ => Amount::ZERO,
    };
    left.min(note.value)
}
