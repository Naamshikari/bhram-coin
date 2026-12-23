//! The wallet's part: sign once (W1), show what you were paid (P4).

use crate::records::Records;
use crate::types::{Epoch, PaymentId, Slip, Spend, State};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::encoding::put_bytes;
use bhram_core::{CoreError, Decode, Encode, OwnerCommit, Reader};

/// Largest signed payment or count a purse keeps.
pub const MAX_KEPT: usize = 64 * 1024 * 1024;

/// Records after which a count is shown although nobody quarrels.
const PATIENCE: u64 = 3;
/// P4: members who store a payee's count, at least. He picks them
/// himself, never on the word of the payer.
pub const KEEPERS: u32 = 3;

/// P4: does this count have to go into a block now?
pub(crate) fn must_show(records: &Records, slip: &Slip, epoch: Epoch) -> bool {
    records.in_quarrel(slip) || records.newest() >= epoch.saturating_add(PATIENCE)
}
fn note_gone(records: &Records, s: &Spend) -> bool {
    let m = records.current(&s.note);
    m.is_some_and(|m| m.version > s.version || matches!(m.state, State::Spent(_)))
}
fn note_names(records: &Records, s: &Spend, id: &PaymentId) -> bool {
    let m = records.current(&s.note);
    m.is_some_and(|m| m.version == s.version && m.names(id))
}
/// Is it settled? A note is spent or free again, or the last epoch is
/// over and no record names the payment. (A final payment is named by the
/// record of its epoch, Theorem 1.)
pub(crate) fn is_over(records: &Records, slip: &Slip) -> bool {
    let (id, p) = (slip.id(), slip.payment());
    p.spends.iter().any(|s| note_gone(records, s))
        || records.newest() >= p.last && !p.spends.iter().any(|s| note_names(records, s, &id))
}

/// What the wallet has to remember.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PurseEntry {
    /// W1: the payment as it is sent, byte for byte.
    Signed { slip: Arc<Slip>, bytes: Vec<u8> },
    /// P4: a count of `epoch` he was paid with, as it is shown.
    Paid {
        slip: Arc<Slip>,
        epoch: Epoch,
        /// How many members are to keep it, see [`KEEPERS`].
        keepers: u32,
        count: Vec<u8>,
    },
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
        match self {
            Self::Signed { slip, bytes } => {
                out.push(0);
                slip.encode(out);
                put_bytes(out, bytes);
            }
            Self::Paid {
                slip,
                epoch,
                keepers,
                count,
            } => {
                out.push(1);
                slip.encode(out);
                epoch.encode(out);
                keepers.encode(out);
                put_bytes(out, count);
            }
        }
    }
}
impl Decode for PurseEntry {
    const MAX_BYTES: usize = 13 + Slip::MAX_BYTES + MAX_KEPT;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let tag = r.u8()?;
        let slip = Arc::new(Decode::decode(r)?);
        match tag {
            0 => Ok(Self::Signed {
                slip,
                bytes: r.bytes(MAX_KEPT, "kept bytes")?,
            }),
            1 => Ok(Self::Paid {
                slip,
                epoch: r.u64()?,
                keepers: r.u32()?,
                count: r.bytes(MAX_KEPT, "kept bytes")?,
            }),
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
    /// two packers or to all members (W2). A count goes to the
    /// members who keep it, see [`Purse::to_keep`].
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
    paid: BTreeMap<PaymentId, (Arc<Slip>, Epoch, u32, Vec<u8>)>,
    /// Not in the log: after a restart he asks again.
    keepers: BTreeMap<PaymentId, BTreeSet<OwnerCommit>>,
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
            PurseEntry::Paid {
                slip,
                epoch,
                keepers,
                count,
            } => {
                let kept = (slip.clone(), *epoch, *keepers, count.clone());
                self.paid.insert(slip.id(), kept);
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
    /// `keepers`: how many members are to store it, by the amount and by
    /// how long the payee may be away; never fewer than [`KEEPERS`].
    pub fn paid(
        &mut self,
        slip: Arc<Slip>,
        epoch: Epoch,
        count: Vec<u8>,
        keepers: u32,
    ) -> Result<PurseStep, PurseError> {
        if count.len() > MAX_KEPT {
            return Err(PurseError::TooLarge);
        }
        let e = PurseEntry::Paid {
            slip,
            epoch,
            keepers: keepers.max(KEEPERS),
            count,
        };
        self.enter(&e);
        Ok(PurseStep(e))
    }
    /// Payments to send again: at the start, and until a record books
    /// them.
    pub fn again(&self) -> impl Iterator<Item = &[u8]> {
        self.out.values().map(|(_, b)| b.as_slice())
    }
    /// P4: the counts that have to go into a block now. Ask with every
    /// record, after [`Purse::settle`]. Normally there is none, because
    /// the members' reports are the count. The keepers do the same for
    /// him while he is offline.
    pub fn to_show<'a>(&'a self, records: &'a Records) -> impl Iterator<Item = &'a [u8]> {
        self.paid
            .values()
            .filter(|(slip, epoch, ..)| must_show(records, slip, *epoch))
            .map(|(.., b)| b.as_slice())
    }
    /// A member says that he has stored the count (P4).
    pub fn kept(&mut self, id: PaymentId, keeper: OwnerCommit) {
        if self.paid.contains_key(&id) {
            self.keepers.entry(id).or_default().insert(keeper);
        }
    }
    /// P4: counts that too few members have stored, with
    /// the members who have. Hand them to others directly after accepting;
    /// before that the payee may not be offline for the week.
    pub fn to_keep(&self) -> impl Iterator<Item = (PaymentId, &[u8], BTreeSet<OwnerCommit>)> {
        self.paid.iter().filter_map(|(id, (_, _, want, bytes))| {
            let have = self.keepers.get(id).cloned().unwrap_or_default();
            u32::try_from(have.len())
                .is_ok_and(|n| n < *want)
                .then_some((*id, bytes.as_slice(), have))
        })
    }
    /// With every record: forgets what is settled. Returns it, for the
    /// log and the screen; notes that are not spent may pay again.
    pub fn settle(&mut self, records: &Records) -> Vec<PaymentId> {
        let gone: Vec<PaymentId> = self
            .out
            .values()
            .map(|(slip, _)| slip)
            .chain(self.paid.values().map(|(slip, ..)| slip))
            .filter(|slip| is_over(records, slip))
            .map(|slip| slip.id())
            .collect();
        self.out.retain(|_, (slip, _)| !is_over(records, slip));
        self.paid.retain(|_, (slip, ..)| !is_over(records, slip));
        self.keepers.retain(|id, _| self.paid.contains_key(id));
        self.signed.retain(|s, by| {
            !note_gone(records, s) && (!gone.contains(by) || note_names(records, s, by))
        });
        gone
    }
}
