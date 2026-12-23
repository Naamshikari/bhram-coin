//! One purchase from the moment a slip is signed: paid once, whatever
//! gets lost on the way (docs/NEIGHBOUR.md, section 4).
//!
//! The payer's notes are guarded by `bhram_vote::wallet::Purse` (W1).
//! This adds the offline note that may stand in for a payment whose fate
//! nobody here knows.

use crate::light::Light;
use bhram_core::encoding::{put_bytes, put_list, Decode, Encode, Reader};
use bhram_core::CoreError;
use bhram_vote::records::Records;
use bhram_vote::types::{Epoch, PaymentId, Slip, Spend, State, MAX_NOTES};
use bhram_vote::wallet::MAX_KEPT;
use std::sync::Arc;

/// Life of a slip that goes through a neighbour. Short, so that both
/// sides soon know: about an hour.
pub const LIFE_EPOCHS: u64 = 6;
/// How long to wait for a good count before offering something else.
pub const WAIT_PUBLIC_MS: u64 = 12_000;
pub const WAIT_PRIVATE_MS: u64 = 30_000;
/// Helpers asked at the same time.
pub const HELPERS: usize = 3;

/// The last epoch to write into the slip.
pub fn last_epoch(light: &Light, now: u64) -> Epoch {
    light.epoch(now).saturating_add(LIFE_EPOCHS)
}

/// What an offline note says when it is given after a slip was signed:
/// "only if that payment does not come true". Part of what the giver
/// signs. **The ledger does not know this rule yet.**
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Instead {
    pub payment: PaymentId,
    pub last: Epoch,
    pub spends: Vec<Spend>,
}
impl Instead {
    pub fn of(slip: &Slip) -> Self {
        Self {
            payment: slip.id(),
            last: slip.payment().last,
            spends: slip.payment().spends.clone(),
        }
    }
    /// The payee takes the note only if it speaks of the slip he holds.
    pub fn fits(&self, slip: &Slip) -> bool {
        *self == Self::of(slip)
    }
    /// The ledger's rule. Asked when the note would be paid out, and again
    /// with each record while it waits.
    pub fn due(&self, records: &Records) -> Due {
        let mark = |s: &Spend| records.current(&s.note).map(|m| (s.version, m));
        let marks: Vec<_> = self.spends.iter().filter_map(mark).collect();
        let spent = State::Spent(self.payment);
        if records.is_spent_by(&self.payment) || marks.iter().any(|(_, m)| m.state == spent) {
            return Due::Void;
        }
        // Beaten by a rival, or freed after the week: it can never come.
        let gone = |(version, m): &(u32, bhram_vote::types::Mark)| {
            m.version > *version || matches!(m.state, State::Spent(_))
        };
        if marks.iter().any(gone) {
            return Due::Pays;
        }
        // A final payment is named by the record of its epoch and by all
        // later ones (Theorem 1b).
        if records.newest() >= self.last && !marks.iter().any(|(_, m)| m.names(&self.payment)) {
            Due::Pays
        } else {
            Due::Waits
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Due {
    /// Nobody knows yet.
    Waits,
    /// The payment came true: back to the giver.
    Void,
    /// The payment is dead: the holder gets the note.
    Pays,
}
impl Encode for Instead {
    fn encode(&self, o: &mut Vec<u8>) {
        self.payment.encode(o);
        self.last.encode(o);
        put_list(o, &self.spends);
    }
}
impl Decode for Instead {
    const MAX_BYTES: usize = 44 + MAX_NOTES * Spend::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            payment: Decode::decode(r)?,
            last: r.u64()?,
            spends: r.list(MAX_NOTES, "spent notes")?,
        })
    }
}

/// On disk before anything that follows from it is sent or shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Entry {
    /// The slip is signed (payer) or in hand (payee). `papers`: what goes
    /// into the envelope. From here on only an [`Instead`] note.
    Began { slip: Arc<Slip>, papers: Vec<u8> },
    /// An `Instead` note was given or taken.
    Note,
    /// Checked by this phone itself.
    Final,
}
impl Encode for Entry {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Began { slip, papers } => {
                o.push(0);
                slip.encode(o);
                put_bytes(o, papers);
            }
            Self::Note => o.push(1),
            Self::Final => o.push(2),
        }
    }
}
impl Decode for Entry {
    const MAX_BYTES: usize = 5 + Slip::MAX_BYTES + MAX_KEPT;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Began {
                slip: Arc::new(Decode::decode(r)?),
                papers: r.bytes(MAX_KEPT, "kept bytes")?,
            },
            1 => Self::Note,
            2 => Self::Final,
            _ => return Err(CoreError::Invalid("purchase")),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Helpers are asked.
    Sending,
    /// Time is up. It may be final already; the same papers can be sent
    /// again, and an `Instead` note may be given.
    Unknown,
    /// The note is with the payee; one of the two will pay.
    Backed,
    /// Final. A note given before is void.
    Final,
}

/// The same on both phones.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Purchase {
    slip: Arc<Slip>,
    papers: Vec<u8>,
    note: bool,
    done: bool,
}
impl Purchase {
    pub fn begin(slip: Arc<Slip>, papers: Vec<u8>) -> (Self, Entry) {
        let entry = Entry::Began {
            slip: slip.clone(),
            papers: papers.clone(),
        };
        let new = Self {
            slip,
            papers,
            note: false,
            done: false,
        };
        (new, entry)
    }
    /// From the log of one purchase, in order.
    pub fn restore(log: impl IntoIterator<Item = Entry>) -> Option<Self> {
        let mut log = log.into_iter();
        let Some(Entry::Began { slip, papers }) = log.next() else {
            return None;
        };
        let (mut p, _) = Self::begin(slip, papers);
        for e in log {
            match e {
                Entry::Began { .. } => return None,
                Entry::Note => p.note = true,
                Entry::Final => p.done = true,
            }
        }
        Some(p)
    }
    pub fn slip(&self) -> &Arc<Slip> {
        &self.slip
    }
    /// The same bytes every time.
    pub fn papers(&self) -> &[u8] {
        &self.papers
    }
    /// `waited`: since the first envelope left, on this phone's running
    /// clock; `limit`: [`WAIT_PUBLIC_MS`] or [`WAIT_PRIVATE_MS`].
    pub fn stage(&self, waited: u64, limit: u64) -> Stage {
        match (self.done, self.note) {
            (true, _) => Stage::Final,
            (_, true) => Stage::Backed,
            _ if waited < limit => Stage::Sending,
            _ => Stage::Unknown,
        }
    }
    /// Payer: what the note has to say. Payee: whether to take it.
    /// `None`: it is final, no note is needed.
    pub fn note(&self) -> Option<Instead> {
        (!self.done).then(|| Instead::of(&self.slip))
    }
    /// The note changes hands. Write the entry first. `None`: it is final,
    /// or a note was given already.
    pub fn give_note(&mut self) -> Option<Entry> {
        if self.done || self.note {
            return None;
        }
        self.note = true;
        Some(Entry::Note)
    }
    /// Only after [`Light::accept`] or [`Light::booked`] said yes. `None`:
    /// known already.
    pub fn is_final(&mut self) -> Option<Entry> {
        if self.done {
            return None;
        }
        self.done = true;
        Some(Entry::Final)
    }
    /// Must the note go back to the giver? Both apps then show it as void.
    pub fn note_is_void(&self) -> bool {
        self.done && self.note
    }
}
