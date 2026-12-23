//! What became of a payment, for whoever paid in another way in case it
//! should not come true (docs/NEIGHBOUR.md, section 4).

use crate::records::Records;
use crate::types::{Epoch, PaymentId, Spend, State};
use alloc::vec::Vec;

/// The answer to "is this payment final, or can it never be?". Only
/// `Waits` ever changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fate {
    /// It may still become final, or be final without being booked.
    Waits,
    /// Booked as spent.
    Final,
    /// It can never have a valid count any more, or a count that was
    /// hidden too long is void.
    Dead,
}

impl Records {
    /// `last` and `spends` are those of payment `id`; the caller has them
    /// from the slip. `None`: too early, no member votes on it yet
    /// ([`crate::types::Times::max_life_epochs`]), or so late that the
    /// records have forgotten it. Ask within one longest life after `last`
    /// and keep the answer.
    ///
    /// *Final* is what a record or a count in a block says, and never
    /// changes. *Dead*, one of:
    /// - A note went to another payment. Two rivals are never both final
    ///   (Theorem 1a).
    /// - A note is in a later version. It was freed after the week, and a
    ///   count hidden so long is void (Theorem 3).
    /// - The record of the last epoch is made and no note names the
    ///   payment. A final one is named by the record of its epoch and by
    ///   every later one (Theorem 1b), and no vote after the last epoch
    ///   counts.
    #[must_use]
    pub fn fate(&self, id: &PaymentId, last: Epoch, spends: &[Spend]) -> Option<Fate> {
        let life = self.times().max_life_epochs;
        if last > self.newest().saturating_add(life) {
            return None;
        }
        let marks: Vec<_> = spends
            .iter()
            .map(|s| (s.version, self.current(&s.note)))
            .collect();
        let known = || marks.iter().filter_map(|(v, m)| Some((*v, m.as_ref()?)));
        if self.is_spent_by(id) || known().any(|(_, m)| m.state == State::Spent(*id)) {
            return Some(Fate::Final);
        }
        if known().any(|(v, m)| m.version > v || matches!(m.state, State::Spent(_))) {
            return Some(Fate::Dead);
        }
        if known().any(|(_, m)| m.names(id)) || self.newest() < last {
            return Some(Fate::Waits);
        }
        // Until then the records know every payment that was booked.
        (self.newest() <= last.saturating_add(life)).then_some(Fate::Dead)
    }
}
