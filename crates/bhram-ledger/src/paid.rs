//! Payments that are final by votes, before and without a block. See
//! docs/VOTE-NODE.md, sections 3 and 6.
//!
//! The vote decides *that* a payment happened; this file decides what it
//! does to the books. A final payment is always booked: if what it was to
//! do besides paying has become impossible, its value less the fee goes
//! back to its owner, never nowhere.

use crate::error::{Error, Result};
use crate::state::{sub, Ledger, TxReceipt};
use bhram_core::{Amount, CoreError, Hash32, NoteId, OwnerCommit, Payload, Tx, TxKind, Unlock};
use std::collections::BTreeSet;

/// Index of the note that brings the value back when an action failed.
/// No transaction has so many outputs.
pub const RETURNED: u32 = u32::MAX;

/// Why a transaction is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    /// It stands in a block of its own right: every rule of this moment.
    Block,
    /// It was final before this block. A lock or a recovery that began
    /// later does not undo it.
    Votes,
}

/// What a voted transaction spends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voted {
    /// Note number and version, in the order of [`Tx::versions`].
    pub spends: Vec<(Hash32, u32)>,
    pub owner: OwnerCommit,
    /// Signed by the backup key, as the emergency lock asks.
    pub by_backup: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booked {
    pub receipt: TxReceipt,
    /// Why its action did not happen and the value came back.
    pub returned: Option<Error>,
}

/// Does it only move money? What such a payment makes can be spent on
/// before a record names it. The outputs of any other are there only once
/// a block has carried the action out.
pub fn only_pays(tx: &Tx, ledger: &Ledger) -> bool {
    match tx.kind() {
        TxKind::Transfer | TxKind::BackupTransfer => true,
        _ => ledger.private_spends(tx).is_some_and(|s| !s.is_empty()) && tx.inputs.is_empty(),
    }
}

impl Ledger {
    /// Numbers of the private notes a module transaction spends.
    fn private_spends(&self, tx: &Tx) -> Option<Vec<Hash32>> {
        let Payload::Module { kind, body } = &tx.payload else {
            return Some(Vec::new());
        };
        let m = self.running.iter().find(|m| m.kinds().contains(kind))?;
        m.spends(*kind, body)
    }

    /// Is this for the vote? `Ok(None)`: it belongs into a block as it
    /// is, because it spends nothing or a note that two may open. An
    /// unknown note is an error: nobody can say yet.
    pub fn voted(&self, tx: &Tx) -> Result<Option<Voted>> {
        // Signed by the backup key against the will of the normal ones.
        if matches!(tx.payload, Payload::Recover(_)) {
            return Ok(None);
        }
        let private = self
            .private_spends(tx)
            .ok_or(Error::Core(CoreError::Invalid("module transaction")))?;
        let mut owners = BTreeSet::new();
        for i in &tx.inputs {
            let n = self.note(&i.note).ok_or(Error::UnknownNote(i.note))?;
            if n.lock.is_some() || i.unlock != Unlock::Key {
                return Ok(None);
            }
            owners.insert(n.owner);
        }
        if tx.inputs.is_empty() && private.is_empty() {
            return Ok(None);
        }
        if owners.len() > 1 {
            return Err(Error::Votes("money of two owners in one payment"));
        }
        if tx.valid_until == 0 {
            return Err(Error::Votes("a payment names its last epoch"));
        }
        let numbers = tx.inputs.iter().map(|i| Hash32(i.note.0)).chain(private);
        let spends: Vec<_> = numbers
            .enumerate()
            .map(|(at, n)| (n, tx.version(at)))
            .collect();
        if tx.versions.len() > spends.len() {
            return Err(Error::Votes("a version without its note"));
        }
        Ok(Some(Voted {
            spends,
            // Private notes have no public owner; their proof speaks for
            // all of them at once.
            owner: owners.into_iter().next().unwrap_or_default(),
            by_backup: tx.kind() == TxKind::BackupTransfer,
        }))
    }

    /// M1, first half: signature or proof, the notes exist, the money
    /// adds up. Everything here follows from the last record and the
    /// payments before this one, so every member says the same. Whether
    /// an action will succeed is not asked: only a block can tell.
    pub fn check_slip(&self, tx: &Tx) -> Result<Voted> {
        let v = self
            .voted(tx)?
            .ok_or(Error::Votes("this goes into a block, not to the vote"))?;
        if tx.rules != self.rules() {
            return Err(Error::Votes("made under other rules"));
        }
        let mut l = self.clone();
        if only_pays(tx, self) {
            l.apply_by(tx, By::Votes)?;
        } else {
            l.give_back(tx)?;
        }
        Ok(v)
    }

    /// The hash of the rules in force: zero for those of the genesis
    /// file.
    pub fn rules(&self) -> Hash32 {
        Hash32::default()
    }

    /// Book a payment that is final. The caller has its count or a record
    /// that names it. An error means that this payment can never have
    /// become final under an honest quorum: the block is refused.
    pub fn book(&mut self, tx: &Tx) -> Result<Booked> {
        let mut l = self.clone();
        // The work was done when it was voted on, not in this block.
        l.new_block_limits();
        let done = match l.apply_by(tx, By::Votes) {
            Ok(receipt) => Booked {
                receipt,
                returned: None,
            },
            Err(e) if only_pays(tx, self) => return Err(e),
            Err(why) => {
                l = self.clone();
                Booked {
                    receipt: l.give_back(tx)?,
                    returned: Some(why),
                }
            }
        };
        l.new_block_limits();
        *self = l;
        Ok(done)
    }

    /// The notes are spent, the fee is paid, the rest goes back.
    fn give_back(&mut self, tx: &Tx) -> Result<TxReceipt> {
        tx.check_shape(&self.genesis_hash)?;
        tx.check_signatures()?;
        let spent = self.consume(tx, By::Votes)?;
        let owner = spent
            .first()
            .map(|n| n.owner)
            .ok_or(Error::Votes("an action without a note"))?;
        let sum = Amount::sum(spent.iter().map(|n| n.value))?;
        let rest = sub(sum.micro(), tx.fee.micro(), "fee")?;
        let hash = tx.hash();
        let mut created = Vec::new();
        if rest > 0 {
            let id = NoteId::from_tx(&hash, RETURNED);
            created.push(self.create_note(id, Amount::from_micro(rest)?, owner, None)?);
        }
        self.totals.fees = crate::state::add(self.totals.fees, tx.fee.micro())?;
        Ok(TxReceipt {
            hash,
            spent,
            created,
        })
    }

    /// This state with payments on top that are final but in no record
    /// yet, parents first. What a wallet may spend and what a member
    /// checks new slips against.
    pub fn ahead<'a>(&self, paid: impl IntoIterator<Item = &'a Tx>) -> Result<Ledger> {
        let mut l = self.clone();
        for tx in paid {
            l.book_ahead(tx)?;
        }
        Ok(l)
    }
    /// As [`Ledger::book`], for a state that is only looked at: an action
    /// waits for its block, and until then its notes are just gone.
    pub fn book_ahead(&mut self, tx: &Tx) -> Result<()> {
        if only_pays(tx, self) {
            return self.book(tx).map(|_| ());
        }
        self.consume(tx, By::Votes).map(|_| ())
    }
}
