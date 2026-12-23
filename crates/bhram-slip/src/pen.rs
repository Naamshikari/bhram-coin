//! The payer's pen: signs one slip for each version of a note, ever.

use crate::note::NoteKeys;
use crate::slip::{Draft, Slip, SlipId, Spent, MAX_LIFE_EPOCHS};
use bhram_core::error::{CoreError, Result};
use std::collections::BTreeMap;

/// Where the pen writes. `keep` returns only when the entries are on
/// disk; an error means nothing is signed.
pub trait Book {
    fn kept(&self) -> Vec<(Spent, SlipId)>;
    fn keep(&mut self, entries: &[(Spent, SlipId)]) -> Result<()>;
}

pub struct Pen<B> {
    book: B,
    signed: BTreeMap<Spent, SlipId>,
    /// After a restore: no new slip before this record exists.
    wait_for: u64,
}

impl<B: Book> Pen<B> {
    pub fn new(book: B) -> Self {
        let signed = book.kept().into_iter().collect();
        Self {
            book,
            signed,
            wait_for: 0,
        }
    }

    /// The wallet was restored from its words or an old copy, and its
    /// first look at the network showed `epoch`. It may have signed slips
    /// it no longer knows; none of them can be voted on once record
    /// `epoch + 144` exists. Never shortens a wait. The caller keeps
    /// `epoch` on disk and says it again after every start until then.
    pub fn restored_at(&mut self, epoch: u64) {
        let until = epoch.saturating_add(MAX_LIFE_EPOCHS);
        self.wait_for = self.wait_for.max(until);
    }

    /// What a quorum says a note is held for. It may be finished at once,
    /// and nothing else may be signed for the note.
    pub fn learn(&mut self, spent: Spent, by: SlipId) -> Result<()> {
        match self.signed.get(&spent) {
            Some(old) if *old == by => Ok(()),
            Some(_) => Err(CoreError::Rule("this version of the note is signed away")),
            None => {
                self.book.keep(&[(spent, by)])?;
                self.signed.insert(spent, by);
                Ok(())
            }
        }
    }

    /// Written down first, then signed. The same draft again gives the
    /// same bytes, so a payment is finished after a crash by sending it
    /// again, and never by making another.
    /// `record`: the newest record the wallet has.
    pub fn sign(&mut self, draft: Draft, notes: [&NoteKeys; 2], record: u64) -> Result<Slip> {
        draft.check()?;
        for (s, k) in draft.spent.iter().zip(notes) {
            if s.note != k.number() {
                return Err(CoreError::Rule("these are not the keys of the note"));
            }
        }
        let id = draft.id();
        let mut new = Vec::new();
        for s in draft.spent {
            match self.signed.get(&s) {
                None => new.push((s, id)),
                Some(old) if *old == id => {}
                Some(_) => return Err(CoreError::Rule("this version of the note is signed away")),
            }
        }
        if !new.is_empty() {
            if record < self.wait_for {
                return Err(CoreError::Rule(
                    "restored wallet: slips signed before may still be paid",
                ));
            }
            self.book.keep(&new)?;
            self.signed.extend(new);
        }
        let one = |i: usize| notes[i].sign(draft.spent[i].version, &id.0);
        Ok(Slip {
            draft,
            sigs: [one(0)?, one(1)?],
        })
    }
}
