//! What is voted on: note numbers, versions, payments, slips.

use crate::codec;
use alloc::{collections::BTreeSet, vec::Vec};
use bhram_core::encoding::put_list;
use bhram_core::{CoreError, Decode, Encode, Hash32, NoteId, OwnerCommit, Reader, TxHash};

/// About ten minutes with one member list. The first epoch is 1; record
/// 0 is the empty record before it.
pub type Epoch = u64;
/// A week of records, see [`Times::era_records`].
pub type Era = u64;
/// 0 at birth of a note, one more each time the week freed it.
pub type Version = u32;

/// The times of section 11. All members of a network use the same ones.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Times {
    /// One epoch by a member's own clock.
    pub epoch_ms: u64,
    /// P3: how far a vote's time may be from the payee's clock.
    pub day_ms: u64,
    /// The public notice before a quarrelled note is free again.
    pub week_ms: u64,
    /// Records the week lasts at least, whatever the clocks say.
    pub week_records: u64,
    /// Default life of a payment.
    pub life_epochs: u64,
    /// Longest life a payment may ask for. It bounds how long lists and
    /// histories are kept.
    pub max_life_epochs: u64,
    /// Records in one era, at least 3.
    pub era_records: u64,
    /// S7: records after which a proof is due.
    pub grace: u64,
    /// S7: payments all bonds together may have without their proof.
    pub room: u64,
}
impl Encode for Times {
    fn encode(&self, out: &mut Vec<u8>) {
        for v in [
            self.epoch_ms,
            self.day_ms,
            self.week_ms,
            self.week_records,
            self.life_epochs,
            self.max_life_epochs,
            self.era_records,
            self.grace,
            self.room,
        ] {
            v.encode(out);
        }
    }
}
impl Decode for Times {
    const MAX_BYTES: usize = 72;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            epoch_ms: r.u64()?,
            day_ms: r.u64()?,
            week_ms: r.u64()?,
            week_records: r.u64()?,
            life_epochs: r.u64()?,
            max_life_epochs: r.u64()?,
            era_records: r.u64()?,
            grace: r.u64()?,
            room: r.u64()?,
        })
    }
}
impl Default for Times {
    fn default() -> Self {
        Self {
            epoch_ms: 10 * 60 * 1_000,
            day_ms: 24 * 60 * 60 * 1_000,
            week_ms: 7 * 24 * 60 * 60 * 1_000,
            week_records: 900,
            life_epochs: 24 * 6,
            max_life_epochs: 7 * 24 * 6,
            era_records: 7 * 24 * 6,
            // To be set again with the measured speed of checking.
            grace: 6,
            room: 100_000,
        }
    }
}

pub const MAX_NOTES: usize = 64;
/// Members in one list. A longer one needs counting by sample, which is
/// not built.
pub const MAX_MEMBERS: usize = 100;

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
        pub struct $name(pub Hash32);
        impl Encode for $name {
            fn encode(&self, out: &mut Vec<u8>) {
                self.0.encode(out);
            }
        }
        impl Decode for $name {
            const MAX_BYTES: usize = 32;
            fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
                Decode::decode(r).map(Self)
            }
        }
    };
}
id!(
    /// Number of a note in the books: the id of a public note, the
    /// nullifier of a private one.
    NoteKey
);
id!(
    /// Hash of everything a payment says.
    PaymentId
);
impl From<TxHash> for PaymentId {
    fn from(t: TxHash) -> Self {
        Self(Hash32(t.0))
    }
}
impl From<NoteId> for NoteKey {
    fn from(n: NoteId) -> Self {
        Self(Hash32(n.0))
    }
}

/// One note, in the version that is spent.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Spend {
    pub note: NoteKey,
    pub version: Version,
}
impl Encode for Spend {
    fn encode(&self, out: &mut Vec<u8>) {
        self.note.encode(out);
        self.version.encode(out);
    }
}
impl Decode for Spend {
    const MAX_BYTES: usize = 36;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            note: Decode::decode(r)?,
            version: Decode::decode(r)?,
        })
    }
}

/// What the vote needs to know of a payment. Outputs, fee and locks are
/// for the rules; the id, which the owner signs, covers all of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Payment {
    /// The rules it was made under (law kernel, 7b.3).
    pub rules: Hash32,
    /// No member echoes it after this epoch.
    pub last: Epoch,
    /// Strictly ascending by note number.
    pub spends: Vec<Spend>,
    /// E3, for each spent note: in the eras before this one the newest
    /// mark of the note is (nothing, this version), or there is none and
    /// the version is 0. 0 claims nothing. The id has to cover it.
    pub until: Vec<Era>,
    /// S7: the proof may come after the vote. Set by the rules for the
    /// whole kind of payment.
    pub proof_later: bool,
    /// Payments whose outputs are spent here and that no record names as
    /// spent yet (M5). Strictly ascending. The number of a note already
    /// binds the payment that made it, so this is a help for the reader
    /// and not part of the id. Leaving one out makes the note unknown,
    /// and the check of the rules refuses the slip.
    pub parents: Vec<PaymentId>,
}

fn ascending<T: Ord>(items: impl IntoIterator<Item = T>) -> bool {
    let mut last: Option<T> = None;
    for i in items {
        if last.as_ref().is_some_and(|l| *l >= i) {
            return false;
        }
        last = Some(i);
    }
    true
}

impl Payment {
    pub fn check_shape(&self) -> bhram_core::Result<()> {
        let ok = !self.spends.is_empty()
            && self.spends.len() <= MAX_NOTES
            && self.until.len() == self.spends.len()
            && self.parents.len() <= MAX_NOTES
            && ascending(self.spends.iter().map(|s| s.note))
            && ascending(self.parents.iter());
        if ok {
            Ok(())
        } else {
            Err(CoreError::Invalid("payment"))
        }
    }
    pub fn version_of(&self, note: &NoteKey) -> Option<Version> {
        let at = self.spends.binary_search_by(|s| s.note.cmp(note)).ok()?;
        self.spends.get(at).map(|s| s.version)
    }
    /// Each spent note with its claim.
    pub fn claims(&self) -> impl Iterator<Item = (&Spend, Era)> {
        self.spends.iter().zip(self.until.iter().copied())
    }
    /// A note in common, in the same version. Only for two payments with
    /// different ids.
    pub fn shares_note(&self, other: &Self) -> bool {
        self.spends
            .iter()
            .any(|s| other.version_of(&s.note) == Some(s.version))
    }
}
impl Encode for Payment {
    fn encode(&self, out: &mut Vec<u8>) {
        self.rules.encode(out);
        self.last.encode(out);
        put_list(out, &self.spends);
        put_list(out, &self.until);
        out.push(u8::from(self.proof_later));
        put_list(out, &self.parents);
    }
}
impl Decode for Payment {
    const MAX_BYTES: usize = 53 + MAX_NOTES * (Spend::MAX_BYTES + 8 + 32);
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let p = Self {
            rules: Decode::decode(r)?,
            last: Decode::decode(r)?,
            spends: r.list(MAX_NOTES, "spent notes")?,
            until: r.list(MAX_NOTES, "claims")?,
            proof_later: r.bool()?,
            parents: r.list(MAX_NOTES, "parents")?,
        };
        p.check_shape()?;
        Ok(p)
    }
}

/// Why a slip may not be voted on at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlipError {
    Shape,
    /// One owner per note has to be named, and here it is not.
    Owners,
    /// W3: money of two owners never moves in one payment. Each owner
    /// first pays into a shared contract; a block settles it.
    TwoOwners,
}

/// A payment whose signature or proof, input notes and sums the rules
/// have checked (M1, first half). The vote never sees another one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Slip {
    id: PaymentId,
    owner: OwnerCommit,
    by_backup: bool,
    payment: Payment,
}
impl Slip {
    /// The caller vouches for: `id` is the hash of the whole payment on
    /// this network; the owner's signature or the proof over it holds;
    /// every input exists or is an output of a named parent; inputs =
    /// outputs + fee; every claim is true, see
    /// [`crate::records::Records::claim_holds`]. `owners` holds the owner of each spent note in
    /// order. A private payment gives the same value for each: its
    /// circuit has forced one owner. `by_backup` says that the backup
    /// key signed instead of the everyday key, see [`Bars`].
    pub fn checked(
        id: PaymentId,
        payment: Payment,
        owners: &[OwnerCommit],
        by_backup: bool,
    ) -> Result<Self, SlipError> {
        payment.check_shape().map_err(|_| SlipError::Shape)?;
        if owners.len() != payment.spends.len() {
            return Err(SlipError::Owners);
        }
        let owner = *owners.first().ok_or(SlipError::Owners)?;
        if owners.iter().any(|o| *o != owner) {
            return Err(SlipError::TwoOwners);
        }
        Ok(Self {
            id,
            owner,
            by_backup,
            payment,
        })
    }
    pub fn id(&self) -> PaymentId {
        self.id
    }
    pub fn owner(&self) -> OwnerCommit {
        self.owner
    }
    pub fn by_backup(&self) -> bool {
        self.by_backup
    }
    pub fn payment(&self) -> &Payment {
        &self.payment
    }
    /// Two payments with a note in common, in the same version.
    pub fn is_rival_of(&self, other: &Self) -> bool {
        self.id != other.id && self.payment.shares_note(&other.payment)
    }
}
/// For the member's own durable log only: these bytes were checked
/// before they were written.
impl Encode for Slip {
    fn encode(&self, out: &mut Vec<u8>) {
        self.id.encode(out);
        self.owner.encode(out);
        out.push(u8::from(self.by_backup));
        self.payment.encode(out);
    }
}
impl Decode for Slip {
    const MAX_BYTES: usize = 65 + Payment::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            id: Decode::decode(r)?,
            owner: Decode::decode(r)?,
            by_backup: r.bool()?,
            payment: Decode::decode(r)?,
        })
    }
}

/// Who may not pay with the everyday key, as a record says it. It only
/// ever forbids, so it cannot make two rivals final.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Bars {
    /// Owners whose wallet is being recovered. What waits for them
    /// counts as run out.
    pub owners: BTreeSet<OwnerCommit>,
    /// The emergency lock: nobody pays except with the backup key.
    pub all: bool,
}
impl Bars {
    pub fn permits(&self, slip: &Slip) -> bool {
        slip.by_backup || !(self.all || self.owners.contains(&slip.owner))
    }
}
impl Encode for Bars {
    fn encode(&self, out: &mut Vec<u8>) {
        codec::put_set(out, &self.owners);
        out.push(u8::from(self.all));
    }
}
impl Decode for Bars {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            owners: codec::set(r)?,
            all: r.bool()?,
        })
    }
}

/// What a record says about one note.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum State {
    Nothing,
    /// Never changes again.
    Spent(PaymentId),
    /// Echoed, and nobody has shown a count. Never empty.
    Held(BTreeSet<PaymentId>),
}
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mark {
    pub version: Version,
    pub state: State,
}
impl Mark {
    /// One note's part of "the record permits P".
    pub fn permits(&self, id: &PaymentId, version: Version) -> bool {
        self.version == version
            && match &self.state {
                State::Nothing => true,
                State::Spent(_) => false,
                State::Held(set) => set.iter().all(|p| p == id),
            }
    }
    pub fn names(&self, id: &PaymentId) -> bool {
        match &self.state {
            State::Nothing => false,
            State::Spent(p) => p == id,
            State::Held(set) => set.contains(id),
        }
    }
}
impl Encode for Mark {
    fn encode(&self, out: &mut Vec<u8>) {
        self.version.encode(out);
        match &self.state {
            State::Nothing => out.push(0),
            State::Spent(p) => {
                out.push(1);
                p.encode(out);
            }
            State::Held(set) => {
                out.push(2);
                codec::put_set(out, set);
            }
        }
    }
}
impl Decode for Mark {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let version = r.u32()?;
        let state = match r.u8()? {
            0 => State::Nothing,
            1 => State::Spent(Decode::decode(r)?),
            2 => {
                let set = codec::set(r)?;
                if set.is_empty() {
                    return Err(CoreError::Invalid("mark"));
                }
                State::Held(set)
            }
            _ => return Err(CoreError::Invalid("mark")),
        };
        Ok(Self { version, state })
    }
}
