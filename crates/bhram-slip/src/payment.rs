//! The payment that members do not read, and the payee who does.

use crate::hash::{hash, keys};
use crate::note::{commitment, digest_type, NoteNumber, NoteTag};
use crate::slip::{Slip, SlipId};
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::error::Result;
use bhram_core::hash::tagged_hash;

digest_type!(
    /// Hash of the whole public part. The second half of the proof is
    /// made for it. The first half is older than the payment; the id
    /// covers everything the first half says.
    PaymentId
);

pub const STATEMENT_BYTES: usize = 32 + 4 + 4 * 32 + 8 + 8 + 32;

/// The public part of a private payment. The payee, the packer and the
/// folding members all check the proof against exactly this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    /// Hash of the genesis document: a payment is for one chain, also if
    /// another is started under the same name.
    pub network: [u8; 32],
    /// Hash of the rules under which it was made, zero for those of the
    /// genesis file.
    pub rules: [u8; 32],
    /// An anchor: both real notes are leaves under this root.
    pub tree: u32,
    pub root: [u8; 32],
    /// In the same order as in the slip.
    pub spent: [NoteNumber; 2],
    pub taps: [[u8; 32]; 2],
    pub made: [[u8; 32]; 2],
    /// Hashes of the sealed notes, which travel with the proof.
    pub sealed: [[u8; 32]; 2],
    pub fee: u64,
}

impl Payment {
    pub const BYTES: usize = 2 * 32 + 4 + 32 + 4 * 64 + 8;

    pub fn id(&self) -> PaymentId {
        PaymentId(hash(&keys().payment, &[&self.to_bytes()]))
    }

    /// What the second half of the proof is made for.
    pub fn context(&self) -> [u8; 32] {
        tagged_hash("pool-context", &[&self.id().0])
    }

    /// The statement of the proof, kind 2: root, tree, note numbers, new
    /// commitments, value in, value out, context. One text for the
    /// payee, the packer and the fold.
    pub fn statement(&self) -> [u8; STATEMENT_BYTES] {
        let context = self.context();
        let mut out = [0; STATEMENT_BYTES];
        let mut rest = out.as_mut_slice();
        for part in [
            &self.root[..],
            &self.tree.to_le_bytes(),
            &self.spent[0].0,
            &self.spent[1].0,
            &self.made[0],
            &self.made[1],
            &0u64.to_le_bytes(),
            &self.fee.to_le_bytes(),
            &context,
        ] {
            let (head, tail) = rest.split_at_mut(part.len());
            head.copy_from_slice(part);
            rest = tail;
        }
        out
    }
    /// What a folding proof shows of it.
    pub fn statement_digest(&self) -> [u8; 32] {
        hash(&keys().statement, &[&self.statement()])
    }
}
impl Encode for Payment {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.network);
        out.extend_from_slice(&self.rules);
        out.extend_from_slice(&self.tree.to_le_bytes());
        out.extend_from_slice(&self.root);
        out.extend_from_slice(&self.spent[0].0);
        out.extend_from_slice(&self.spent[1].0);
        for pair in [&self.taps, &self.made, &self.sealed] {
            out.extend_from_slice(pair.as_flattened());
        }
        out.extend_from_slice(&self.fee.to_le_bytes());
    }
}
impl Decode for Payment {
    const MAX_BYTES: usize = Self::BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            network: r.array()?,
            rules: r.array()?,
            tree: r.u32()?,
            root: r.array()?,
            spent: [NoteNumber::decode(r)?, NoteNumber::decode(r)?],
            taps: [r.array()?, r.array()?],
            made: [r.array()?, r.array()?],
            sealed: [r.array()?, r.array()?],
            fee: r.u64()?,
        })
    }
}

/// What the payer opens to the payee: which output is his.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub output: u8,
    pub value: u64,
    pub r: [u8; 24],
}

/// What the payee asked for. The tag was made for this one payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    pub tag: NoteTag,
    pub value: u64,
    pub network: [u8; 32],
    pub rules: [u8; 32],
}

/// The two checks that live elsewhere: the pool proof, and the count of
/// votes (rules P1 to P3 of the vote).
pub trait Outside {
    /// Both halves of the proof hold for this payment, and its root is
    /// an anchor of a record. Sealed notes match their hashes.
    fn proof(&self, payment: &Payment, proof: &[u8]) -> bool;
    /// A valid count of votes for this slip.
    fn count(&self, slip: &SlipId, count: &[u8]) -> bool;
    /// The payee has had money on this tag before.
    fn tag_used(&self, tag: &NoteTag) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The slip is damaged, run out, or badly signed.
    Slip,
    /// Slip and payment are not about the same thing.
    Mismatch,
    /// No output pays the payee what he asked, on his tag.
    NotToMe,
    /// The tag has carried money before: the new note would have the
    /// same number as the old one, and only one of them can be spent.
    TagUsed,
    /// Made for another chain or under other rules.
    Rules,
    Proof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Not paid yet. Which of the two is missing.
    Waiting {
        proof: bool,
        count: bool,
    },
    /// Final. The new note can be spent when an anchor contains it.
    Paid,
    Refused(Refusal),
}

/// One payment at the payee. Proof and count may come in either order;
/// neither is enough alone.
#[derive(Debug)]
pub struct Intake {
    payment: Payment,
    slip: SlipId,
    proof: bool,
    count: bool,
    refused: Option<Refusal>,
}

impl Intake {
    /// Everything that can be said without proof and count. A refusal
    /// here means: tell the payer, nothing was accepted.
    pub fn open(
        asked: &Asked,
        payment: Payment,
        offer: &Offer,
        slip: &Slip,
        epoch: u64,
        outside: &impl Outside,
    ) -> core::result::Result<Self, Refusal> {
        if payment.rules != asked.rules || payment.network != asked.network {
            return Err(Refusal::Rules);
        }
        let mine = payment.made.get(usize::from(offer.output));
        if offer.value != asked.value
            || mine != Some(&commitment(&asked.tag, offer.value, &offer.r))
        {
            return Err(Refusal::NotToMe);
        }
        if outside.tag_used(&asked.tag) {
            return Err(Refusal::TagUsed);
        }
        if slip.draft.payment != payment.id() || slip.draft.spent.map(|s| s.note) != payment.spent {
            return Err(Refusal::Mismatch);
        }
        let slip = slip.check(epoch).map_err(|_| Refusal::Slip)?;
        Ok(Self {
            payment,
            slip,
            proof: false,
            count: false,
            refused: None,
        })
    }

    pub fn slip(&self) -> SlipId {
        self.slip
    }

    /// A bad proof ends it for good: the payer has shown himself, and
    /// the slip may already be final without being worth anything.
    pub fn proof(&mut self, bytes: &[u8], outside: &impl Outside) -> Verdict {
        if !self.proof {
            if outside.proof(&self.payment, bytes) {
                self.proof = true;
            } else {
                self.refused = Some(Refusal::Proof);
            }
        }
        self.verdict()
    }

    /// A count that does not hold is only not a count. Another one may
    /// follow, from anybody.
    pub fn count(&mut self, bytes: &[u8], outside: &impl Outside) -> Verdict {
        self.count |= outside.count(&self.slip, bytes);
        self.verdict()
    }

    pub fn verdict(&self) -> Verdict {
        match (self.refused, self.proof, self.count) {
            (Some(r), _, _) => Verdict::Refused(r),
            (None, true, true) => Verdict::Paid,
            (None, proof, count) => Verdict::Waiting { proof, count },
        }
    }
}
