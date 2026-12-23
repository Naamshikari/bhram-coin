//! The payer's pen: signs one slip for each version of a note, ever.

use crate::note::NoteKeys;
use crate::slip::{Draft, Slip, SlipId, Spent};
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
}

impl<B: Book> Pen<B> {
    pub fn new(book: B) -> Self {
        let signed = book.kept().into_iter().collect();
        Self { book, signed }
    }

    /// Written down first, then signed. The same draft again gives the
    /// same bytes, so a payment is finished after a crash by sending it
    /// again, and never by making another.
    pub fn sign(&mut self, draft: Draft, notes: [&NoteKeys; 2]) -> Result<Slip> {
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
