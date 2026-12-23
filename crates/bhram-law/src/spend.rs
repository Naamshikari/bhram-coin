//! Did the owner's rule allow this note to be spent? Written from the
//! description of the locks in `bhram_core::lock`, a second time and on
//! purpose without the script gate, so that one mistake there is not
//! enough to take a coin.

use bhram_core::hash::sha3_256;
use bhram_core::{Allowance, Lock, Note, OwnerCommit, Payload, Tx, Unlock};

/// Who really signed, and who holds whose rights at this place in the
/// block.
pub(crate) struct Who<'a> {
    pub signed: Vec<OwnerCommit>,
    pub heir: &'a dyn Fn(OwnerCommit) -> OwnerCommit,
}
impl Who<'_> {
    pub fn by(&self, owner: &OwnerCommit) -> bool {
        self.signed.contains(&(self.heir)(*owner))
    }
}

/// `drawn` is set by the first allowance of a transaction.
pub(crate) fn allowed(
    tx: &Tx,
    note: &Note,
    unlock: &Unlock,
    who: &Who<'_>,
    now: u64,
    locked: bool,
    drawn: &mut bool,
) -> bool {
    // A backup key moves plain notes of its own wallet: back to it in a
    // recovery, anywhere only under the emergency lock.
    let backup = match &tx.payload {
        Payload::Recover(r) => Some((r.owner(), true)),
        Payload::BackupTransfer(a) => Some((a.owner(), locked)),
        _ => None,
    };
    if let Some((owner, may)) = backup {
        let home = !matches!(tx.payload, Payload::Recover(_))
            || tx
                .outputs
                .iter()
                .all(|o| o.owner == owner && o.lock.is_none());
        return may
            && home
            && note.lock.is_none()
            && (who.heir)(owner) == owner
            && (who.heir)(note.owner) == owner;
    }
    let Some(lock) = &note.lock else {
        return *unlock == Unlock::Key && who.by(&note.owner);
    };
    match lock {
        Lock::Timelock { unlock_at_ms } => {
            *unlock == Unlock::Key && now >= *unlock_at_ms && who.by(&note.owner)
        }
        Lock::Hashlock {
            hash,
            refund_to,
            refund_at_ms,
        } => match unlock {
            Unlock::Claim { preimage } => {
                now < *refund_at_ms && who.by(&note.owner) && sha3_256(preimage) == *hash
            }
            Unlock::Refund => now >= *refund_at_ms && who.by(refund_to),
            _ => false,
        },
        Lock::MultiKey { threshold, members } => {
            let mut distinct: Vec<&OwnerCommit> = members.iter().collect();
            distinct.sort();
            distinct.dedup();
            let n = distinct.into_iter().filter(|m| who.by(m)).count();
            *unlock == Unlock::Key && *threshold > 0 && n >= usize::from(*threshold)
        }
        Lock::Allowance(a) => match unlock {
            Unlock::Key => {
                let over = a.expires_at_ms.is_some_and(|t| now >= t);
                who.by(&note.owner) && (a.revocable || over)
            }
            Unlock::Draw => {
                let first = !std::mem::replace(drawn, true);
                first && who.by(&a.spender) && draw(tx, note, a, now)
            }
            _ => false,
        },
    }
}

/// A spender takes at most what is left of this period's limit, and the
/// rest lies first among the outputs, under the same terms.
fn draw(tx: &Tx, note: &Note, a: &Allowance, now: u64) -> bool {
    if now < a.start_ms || a.expires_at_ms.is_some_and(|t| now >= t) || a.period_ms == 0 {
        return false;
    }
    let period = (now - a.start_ms) / a.period_ms;
    if period < a.period {
        return false;
    }
    let before = if period == a.period {
        a.spent.micro()
    } else {
        0
    };
    let back = tx.outputs.first().and_then(|o| match &o.lock {
        Some(Lock::Allowance(b)) if o.owner == note.owner => Some((o.value.micro(), b)),
        _ => None,
    });
    let rest = back.map_or(0, |b| b.0);
    let Some(taken) = note.value.micro().checked_sub(rest) else {
        return false;
    };
    let total = u128::from(before) + u128::from(taken);
    if taken == 0 || total > u128::from(a.limit.micro()) {
        return false;
    }
    if let Some((_, b)) = back {
        let same_terms = b.spender == a.spender
            && b.limit == a.limit
            && b.period_ms == a.period_ms
            && b.start_ms == a.start_ms
            && b.expires_at_ms == a.expires_at_ms
            && b.payees == a.payees
            && b.revocable == a.revocable;
        if !same_terms || b.period != period || u128::from(b.spent.micro()) != total {
            return false;
        }
    }
    // With a list, only to those on it and nothing else besides.
    a.payees.is_empty()
        || (tx.payload == Payload::Transfer
            && tx.inputs.len() == 1
            && tx.fee.micro() <= bhram_core::params::MAX_BUDGET_FEE_MICRO
            && tx
                .outputs
                .iter()
                .skip(usize::from(back.is_some()))
                .all(|o| o.lock.is_none() && a.payees.contains(&o.owner)))
}
