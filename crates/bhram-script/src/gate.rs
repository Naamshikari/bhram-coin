//! The one gate every spend passes.

use bhram_core::hash::sha3_256;
use bhram_core::params::MAX_BUDGET_FEE_MICRO;
use bhram_core::{Allowance, Amount, Lock, Note, OwnerCommit, Payload, Tx, TxOut, Unlock};
use core::cmp::Ordering;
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
    /// A key this note needs did not sign, or was replaced by a recovery.
    NotSigned,
    /// The lock opens later.
    TooEarly,
    /// The recipient's or spender's time is over.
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
    /// This budget only pays its listed payees, without locks, in a plain
    /// transfer of its own and with a small fee.
    WrongPayee,
}
impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotesDoNotMatch => "notes do not match the inputs",
            Self::WrongUnlock => "this note is not spent this way",
            Self::NotSigned => "the key this note needs did not sign",
            Self::TooEarly => "this note is still locked",
            Self::TooLate => "the time for this has passed",
            Self::WrongSecret => "the secret does not match",
            Self::TooFewSigners => "not enough members signed",
            Self::OverLimit => "not within the allowance for this period",
            Self::WrongRemainder => "the remaining allowance is not returned exactly",
            Self::TwoDraws => "only one allowance per transaction",
            Self::WrongPayee => "this budget only pays its listed payees",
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
///
/// `heir` answers who holds the rights of an owner now: the owner itself,
/// or the new owner once a recovery has taken effect (followed to the
/// end if that one was recovered too). The old keys then open nothing.
pub fn check_spends(
    tx: &Tx,
    notes: &[Note],
    block: &BlockContext,
    heir: impl Fn(&OwnerCommit) -> OwnerCommit,
) -> Result<(), GateError> {
    if tx.inputs.len() != notes.len() || tx.inputs.iter().zip(notes).any(|(i, n)| i.note != n.id) {
        return Err(GateError::NotesDoNotMatch);
    }
    let by_backup = match &tx.payload {
        Payload::Recover(r) => Some(r.owner()),
        Payload::BackupTransfer(a) => Some(a.owner()),
        _ => None,
    };
    if let Some(owner) = by_backup {
        // The backup key signed instead of the owner. It moves only plain
        // notes: its own wallet's, and those of wallets recovered to it,
        // which keep their old owner's name. A recovery returns them to its
        // wallet (Tx::check); a backup payment exists only under the
        // emergency lock (ledger).
        return if heir(&owner) != owner {
            Err(GateError::NotSigned)
        } else if notes
            .iter()
            .all(|n| heir(&n.owner) == owner && n.lock.is_none())
        {
            Ok(())
        } else {
            Err(GateError::WrongUnlock)
        };
    }
    let signers = tx.signer_commits();
    let signed_by = |who: &OwnerCommit| signers.contains(&heir(who));
    let need = |who: &OwnerCommit| {
        if signed_by(who) {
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
                let signed = members.iter().filter(|m| signed_by(m)).count();
                if signed == 0 || signed < usize::from(*threshold) {
                    return Err(GateError::TooFewSigners);
                }
            }
            (Some(Lock::Allowance(a)), Unlock::Key) => {
                need(&note.owner)?;
                if !a.revocable && a.expires_at_ms.is_none_or(|t| now < t) {
                    return Err(GateError::TooEarly);
                }
            }
            (Some(Lock::Allowance(a)), Unlock::Draw) => {
                need(&a.spender)?;
                // One returned output cannot stand for two allowances.
                if drawn {
                    return Err(GateError::TwoDraws);
                }
                drawn = true;
                let returned = check_draw(note, tx.outputs.first(), now)?;
                if !a.payees.is_empty() {
                    check_payees(tx, &a.payees, returned)?;
                }
            }
            _ => return Err(GateError::WrongUnlock),
        }
    }
    Ok(())
}

/// Returns whether the first output is the returned remainder.
fn check_draw(note: &Note, first: Option<&TxOut>, now: u64) -> Result<bool, GateError> {
    // A first output that goes back to the owner under an allowance is
    // the remainder. Without one, the whole note is being taken.
    let returned = match first {
        Some(out) if out.owner == note.owner && matches!(out.lock, Some(Lock::Allowance(_))) => {
            out.value
        }
        _ => Amount::ZERO,
    };
    let taken = note
        .value
        .checked_sub(returned)
        .map_err(|_| GateError::WrongRemainder)?;
    match draw(note, taken, now)? {
        None => Ok(false),
        // Compared whole: value, owner and every field of the lock.
        Some(expected) if first == Some(&expected) => Ok(true),
        Some(_) => Err(GateError::WrongRemainder),
    }
}

/// A budget with a payee list pays only those payees. The transaction
/// does nothing else: another input could be mixed in to blur whose
/// money went where, a bond or stake would keep the money, and a lock on
/// an output could send it back to the spender later.
fn check_payees(tx: &Tx, payees: &[OwnerCommit], returned: bool) -> Result<(), GateError> {
    let mut paid = tx.outputs.iter().skip(usize::from(returned));
    if matches!(tx.payload, Payload::Transfer)
        && tx.inputs.len() == 1
        && tx.fee.micro() <= MAX_BUDGET_FEE_MICRO
        && paid.all(|o| o.lock.is_none() && payees.contains(&o.owner))
    {
        Ok(())
    } else {
        Err(GateError::WrongPayee)
    }
}

/// Take `amount` (the fee included) from an allowance at `time_ms`.
/// Returns the output that must be first in the transaction, or `None`
/// when nothing remains. Wallets build with this and the gate checks
/// with it, so they cannot disagree.
pub fn draw(note: &Note, amount: Amount, time_ms: u64) -> Result<Option<TxOut>, GateError> {
    let Some(Lock::Allowance(a)) = &note.lock else {
        return Err(GateError::WrongUnlock);
    };
    let (period, used) = budget_at(a, time_ms)?;
    let spent = used.checked_add(amount).map_err(|_| GateError::OverLimit)?;
    if amount.is_zero() || spent > a.limit {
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
        lock: Some(Lock::Allowance(Allowance {
            period,
            spent,
            ..a.clone()
        })),
    }))
}

/// The period at `time_ms` and what was already taken in it.
fn budget_at(a: &Allowance, time_ms: u64) -> Result<(u64, Amount), GateError> {
    let elapsed = time_ms.checked_sub(a.start_ms).ok_or(GateError::TooEarly)?;
    if a.expires_at_ms.is_some_and(|t| time_ms >= t) {
        return Err(GateError::TooLate);
    }
    let period = elapsed
        .checked_div(a.period_ms)
        .ok_or(GateError::WrongUnlock)?;
    match period.cmp(&a.period) {
        // A lock may be created with its first period in the future.
        Ordering::Less => Err(GateError::TooEarly),
        Ordering::Equal => Ok((period, a.spent)),
        Ordering::Greater => Ok((period, Amount::ZERO)),
    }
}

/// Most that [`draw`] allows at `time_ms`; zero if nothing.
pub fn drawable(note: &Note, time_ms: u64) -> Amount {
    let Some(Lock::Allowance(a)) = &note.lock else {
        return Amount::ZERO;
    };
    budget_at(a, time_ms)
        .ok()
        .and_then(|(_, used)| a.limit.checked_sub(used).ok())
        .map_or(Amount::ZERO, |left| left.min(note.value))
}
