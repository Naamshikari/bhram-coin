//! The wallet's part: sign once (W1), show what you were paid (P4).

use crate::records::Records;
use crate::types::{PaymentId, Slip, Spend};
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};
use bhram_core::encoding::put_bytes;
use bhram_core::{CoreError, Decode, Encode, Reader};

/// Largest signed payment or count a purse keeps.
pub const MAX_KEPT: usize = 64 * 1024 * 1024;

/// What the wallet has to remember.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PurseEntry {
    /// W1: the payment as it is sent, byte for byte.
    Signed { slip: Arc<Slip>, bytes: Vec<u8> },
    /// P4: a count he was paid with, as it is shown.
    Paid { slip: Arc<Slip>, count: Vec<u8> },
}
impl PurseEntry {
    fn bytes(&self) -> &Vec<u8> {
        match self {
            Self::Signed { bytes, .. } => bytes,
            Self::Paid { count, .. } => count,
        }
    }
}
impl Encode for PurseEntry {
    fn encode(&self, out: &mut Vec<u8>) {
        let (tag, slip, bytes) = match self {
            Self::Signed { slip, bytes } => (0, slip, bytes),
            Self::Paid { slip, count } => (1, slip, count),
        };
        out.push(tag);
        slip.encode(out);
        put_bytes(out, bytes);
    }
}
impl Decode for PurseEntry {
    const MAX_BYTES: usize = 5 + Slip::MAX_BYTES + MAX_KEPT;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let tag = r.u8()?;
        let slip = Arc::new(Decode::decode(r)?);
        let bytes = r.bytes(MAX_KEPT, "kept bytes")?;
        match tag {
            0 => Ok(Self::Signed { slip, bytes }),
            1 => Ok(Self::Paid { slip, count: bytes }),
            _ => Err(CoreError::Invalid("purse entry")),
        }
    }
}

/// Write this before you send that, as for a member.
#[derive(Clone, PartialEq, Eq, Debug)]
#[must_use]
pub struct PurseStep(PurseEntry);
impl PurseStep {
    pub fn write(&self) -> &PurseEntry {
        &self.0
    }
    /// Call it when [`PurseStep::write`] is on the disk. What to send to
    /// two packers or to all members (W2), or to several members (P4).
    pub fn written(self) -> Vec<u8> {
        self.0.bytes().clone()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PurseError {
    /// W1: this note already pays for another payment, in this version.
    SignedAlready {
        spend: Spend,
        by: PaymentId,
    },
    TooLarge,
}

/// Every payment made and every count received that no record has booked
/// yet.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Purse {
    signed: BTreeMap<Spend, PaymentId>,
    out: BTreeMap<PaymentId, (Arc<Slip>, Vec<u8>)>,
    paid: BTreeMap<PaymentId, (Arc<Slip>, Vec<u8>)>,
}
impl Purse {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn restore(log: impl IntoIterator<Item = PurseEntry>) -> Self {
        let mut p = Self::new();
        for e in log {
            p.enter(&e);
        }
        p
    }
    fn enter(&mut self, e: &PurseEntry) {
        match e {
            PurseEntry::Signed { slip, bytes } => {
                for s in &slip.payment().spends {
                    self.signed.insert(*s, slip.id());
                }
                self.out.insert(slip.id(), (slip.clone(), bytes.clone()));
            }
            PurseEntry::Paid { slip, count } => {
                self.paid.insert(slip.id(), (slip.clone(), count.clone()));
            }
        }
    }
    /// W1. Ask before signing: which payment already uses these notes?
    pub fn uses(&self, spends: &[Spend]) -> Option<(Spend, PaymentId)> {
        spends
            .iter()
            .find_map(|s| self.signed.get(s).map(|id| (*s, *id)))
    }
    /// W1: a signed payment on its way out. The same one again is fine
    /// and gives the first bytes; a rival is refused.
    pub fn pay(&mut self, slip: Arc<Slip>, bytes: Vec<u8>) -> Result<PurseStep, PurseError> {
        if bytes.len() > MAX_KEPT {
            return Err(PurseError::TooLarge);
        }
        if let Some((slip, bytes)) = self.out.get(&slip.id()) {
            return Ok(PurseStep(PurseEntry::Signed {
                slip: slip.clone(),
                bytes: bytes.clone(),
            }));
        }
        let other = |s: &&Spend| self.signed.get(s).is_some_and(|id| *id != slip.id());
        let rival = slip.payment().spends.iter().find(other);
        if let Some((spend, by)) = rival.and_then(|s| self.uses(&[*s])) {
            return Err(PurseError::SignedAlready { spend, by });
        }
        let e = PurseEntry::Signed { slip, bytes };
        self.enter(&e);
        Ok(PurseStep(e))
    }
    /// A wallet from its 24 words: what the members say its notes are
    /// held for. It finishes these and makes no second payment.
    pub fn learn(&mut self, spend: Spend, by: PaymentId) {
        self.signed.entry(spend).or_insert(by);
    }
    /// P4: he accepted this count ([`crate::count::payee_accepts`]).
    pub fn paid(&mut self, slip: Arc<Slip>, count: Vec<u8>) -> Result<PurseStep, PurseError> {
        if count.len() > MAX_KEPT {
            return Err(PurseError::TooLarge);
        }
        let e = PurseEntry::Paid { slip, count };
        self.enter(&e);
        Ok(PurseStep(e))
    }
    /// Payments and counts to send again: at the start, and until a
    /// record books them.
    pub fn again(&self) -> impl Iterator<Item = &[u8]> {
        self.out
            .values()
            .chain(self.paid.values())
            .map(|(_, b)| b.as_slice())
    }
    /// With every record: forgets what is booked, and what can never
    /// finish because the note is spent or free again. Returns it, for
    /// the log and the screen.
    pub fn settle(&mut self, records: &Records) -> Vec<PaymentId> {
        let over = |slip: &Slip| {
            slip.payment().spends.iter().any(|s| {
                let m = records.current(&s.note);
                m.version > s.version || matches!(m.state, crate::types::State::Spent(_))
            })
        };
        let gone: Vec<PaymentId> = self
            .out
            .values()
            .chain(self.paid.values())
            .filter(|(slip, _)| over(slip))
            .map(|(slip, _)| slip.id())
            .collect();
        self.out.retain(|_, (slip, _)| !over(slip));
        self.paid.retain(|_, (slip, _)| !over(slip));
        // The signature stays known while its version lives: a payment
        // that lost its other note was struck, and this note may pay
        // again only when the record says nothing about it.
        self.signed.retain(|s, by| {
            let m = records.current(&s.note);
            let open = m.version == s.version && !matches!(m.state, crate::types::State::Spent(_));
            open && !(gone.contains(by) && m.state == crate::types::State::Nothing)
        });
        gone
    }
}
