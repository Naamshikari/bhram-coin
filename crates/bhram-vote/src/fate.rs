//! What became of a payment, for whoever paid in another way in case it
//! should not come true (docs/NEIGHBOUR.md, section 4).

use crate::records::Records;
use crate::types::{Epoch, PaymentId, Spend, State};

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
    /// from the slip. `None`: the last epoch is so far away that no member
    /// would vote for it in weeks.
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
        let ahead = self.times().max_life_epochs.saturating_mul(4);
        if last > self.newest().saturating_add(ahead) {
            return None;
        }
        let marks = || spends.iter().map(|s| (s.version, self.current(&s.note)));
        if self.is_spent_by(id) || marks().any(|(_, m)| m.state == State::Spent(*id)) {
            return Some(Fate::Final);
        }
        if marks().any(|(v, m)| m.version > v || matches!(m.state, State::Spent(_))) {
            return Some(Fate::Dead);
        }
        let named = marks().any(|(_, m)| m.names(id));
        Some(if self.newest() >= last && !named {
            Fate::Dead
        } else {
            Fate::Waits
        })
    }
}
