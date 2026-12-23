//! The slip: all that members read before they vote.

use crate::hash::{hash, keys};
use crate::note::{digest_type, NoteNumber, NoteSig, VERSIONS};
use crate::payment::PaymentId;
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::error::{CoreError, Result};

pub const FORMAT: u8 = 1;
/// A day of ten-minute epochs. A restored wallet that waits this long
/// has no slip left that could still be paid.
pub const MAX_LIFE_EPOCHS: u64 = 144;

digest_type!(
    /// What the owner signs and members echo. It covers everything in
    /// the slip but the signatures.
    SlipId
);

/// A note and the version of it that is spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spent {
    pub note: NoteNumber,
    pub version: u8,
}

/// The unsigned part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Draft {
    pub payment: PaymentId,
    /// After this epoch no member echoes it.
    pub last_epoch: u64,
    /// In the order of the payment. A payment always spends two; one of
    /// them may be a dummy of value 0, which nobody but the payer knows.
    pub spent: [Spent; 2],
}

impl Draft {
    pub fn id(&self) -> SlipId {
        let [a, b] = &self.spent;
        SlipId(hash(
            &keys().slip,
            &[
                &[FORMAT],
                &self.payment.0,
                &self.last_epoch.to_le_bytes(),
                &a.note.0,
                &[a.version],
                &b.note.0,
                &[b.version],
            ],
        ))
    }
    pub fn check(&self) -> Result<()> {
        let [a, b] = &self.spent;
        if a.version >= VERSIONS || b.version >= VERSIONS {
            return Err(CoreError::Invalid("note version"));
        }
        if a.note == b.note {
            return Err(CoreError::Rule("a slip spends two different notes"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slip {
    pub draft: Draft,
    pub sigs: [NoteSig; 2],
}

impl Slip {
    pub const BYTES: usize = 1 + 32 + 8 + 2 * (32 + 1 + NoteSig::BYTES);

    /// The two one-time signatures and the form, whatever the epoch. For
    /// a payment that a count has made final already.
    pub fn signed(&self) -> Result<SlipId> {
        self.draft.check()?;
        let id = self.draft.id();
        for (s, sig) in self.draft.spent.iter().zip(&self.sigs) {
            sig.verify(&s.note.0, s.version.into(), &id.0)?;
        }
        Ok(id)
    }

    /// What a member does before he echoes, besides his book: form, last
    /// epoch, two one-time signatures. Hashes only.
    ///
    /// A good slip says that the owner of these numbers wants this
    /// payment. It does not say that the notes exist or that the payment
    /// adds up; that is the proof's part.
    pub fn check(&self, epoch: u64) -> Result<SlipId> {
        if epoch > self.draft.last_epoch {
            return Err(CoreError::Rule("the slip has run out"));
        }
        if self.draft.last_epoch - epoch > MAX_LIFE_EPOCHS {
            return Err(CoreError::Rule("a slip lives 144 epochs at most"));
        }
        self.signed()
    }
}

impl Encode for Slip {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(FORMAT);
        self.draft.payment.encode(out);
        out.extend_from_slice(&self.draft.last_epoch.to_le_bytes());
        for (s, sig) in self.draft.spent.iter().zip(&self.sigs) {
            s.note.encode(out);
            out.push(s.version);
            sig.encode(out);
        }
    }
}
impl Decode for Slip {
    const MAX_BYTES: usize = Self::BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        if r.u8()? != FORMAT {
            return Err(CoreError::Invalid("slip format"));
        }
        let (payment, last_epoch) = (PaymentId::decode(r)?, r.u64()?);
        let mut one = || -> Result<(Spent, NoteSig)> {
            let note = NoteNumber::decode(r)?;
            let version = r.u8()?;
            Ok((Spent { note, version }, NoteSig::decode(r)?))
        };
        let ((a, sig_a), (b, sig_b)) = (one()?, one()?);
        let draft = Draft {
            payment,
            last_epoch,
            spent: [a, b],
        };
        draft.check()?;
        Ok(Self {
            draft,
            sigs: [sig_a, sig_b],
        })
    }
}
