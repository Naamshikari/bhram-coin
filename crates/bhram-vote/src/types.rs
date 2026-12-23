//! What is voted on: note numbers, versions, payments, slips.

use alloc::{collections::BTreeSet, vec::Vec};
use bhram_core::encoding::{put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{
    Amount, CoreError, Decode, Encode, GenesisHash, Hash32, NoteId, OwnerCommit, Reader, TxHash,
    TxOut,
};

/// About ten minutes with one member list. The first epoch is 1; record
/// 0 is the empty record before it.
pub type Epoch = u64;
/// 0 at birth of a note, one more each time the week freed it.
pub type Version = u32;

/// One epoch by a member's own clock.
pub const EPOCH_MS: u64 = 10 * 60 * 1_000;
/// P3: how far a vote's time may be from the payee's clock.
pub const DAY_MS: u64 = 24 * 60 * 60 * 1_000;
/// The public notice before a quarrelled note is free again.
pub const WEEK_MS: u64 = 7 * DAY_MS;
/// The week is at least this many records, whatever the clocks say.
pub const WEEK_RECORDS: u64 = 3;
/// Default life of a payment: 24 hours of epochs.
pub const PAYMENT_EPOCHS: u64 = DAY_MS / EPOCH_MS;

pub const MAX_NOTES: usize = 64;
pub const MAX_OUTPUTS: usize = 64;
/// Members in one list. Votes are counted one by one; the counting by
/// dice for large lists is not part of this crate yet.
pub const MAX_MEMBERS: usize = 10_000;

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

/// What a payment makes. Every rule set shares these two forms.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Output {
    Public(TxOut),
    /// Commitment of a private note.
    Private(Hash32),
}
impl Encode for Output {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Public(o) => {
                out.push(0);
                o.encode(out);
            }
            Self::Private(c) => {
                out.push(1);
                c.encode(out);
            }
        }
    }
}
impl Decode for Output {
    const MAX_BYTES: usize = 1 + TxOut::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        match r.u8()? {
            0 => Decode::decode(r).map(Self::Public),
            1 => Decode::decode(r).map(Self::Private),
            _ => Err(CoreError::Invalid("output kind")),
        }
    }
}

/// A payment, without its signature. The id covers every field.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Payment {
    pub network: GenesisHash,
    /// The rules it was made under (law kernel, 7b.3).
    pub rules: Hash32,
    /// No member echoes it after this epoch.
    pub last: Epoch,
    /// Strictly ascending by note number.
    pub spends: Vec<Spend>,
    /// Payments whose outputs are spent here and that no record names as
    /// spent yet (M5). Strictly ascending. Naming one too many is
    /// harmless; leaving one out makes the note unknown, so the slip is
    /// refused by the check of the rules.
    pub parents: Vec<PaymentId>,
    pub outputs: Vec<Output>,
    pub fee: Amount,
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
    pub fn id(&self) -> PaymentId {
        PaymentId(Hash32(tagged_hash("vote-payment", &[&self.to_bytes()])))
    }
    /// Number of public output `index`.
    pub fn output_note(id: &PaymentId, index: u32) -> NoteKey {
        NoteId::from_tx(&TxHash(id.0 .0), index).into()
    }
    pub fn check_shape(&self) -> bhram_core::Result<()> {
        let ok = !self.spends.is_empty()
            && self.spends.len() <= MAX_NOTES
            && self.parents.len() <= MAX_NOTES
            && self.outputs.len() <= MAX_OUTPUTS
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
    /// Another payment with a note in common, in the same version.
    pub fn is_rival_of(&self, other: &Self) -> bool {
        self != other
            && self
                .spends
                .iter()
                .any(|s| other.version_of(&s.note) == Some(s.version))
    }
}
impl Encode for Payment {
    fn encode(&self, out: &mut Vec<u8>) {
        self.network.encode(out);
        self.rules.encode(out);
        self.last.encode(out);
        put_list(out, &self.spends);
        put_list(out, &self.parents);
        put_list(out, &self.outputs);
        self.fee.encode(out);
    }
}
impl Decode for Payment {
    const MAX_BYTES: usize = 72
        + 4
        + MAX_NOTES * Spend::MAX_BYTES
        + 4
        + MAX_NOTES * 32
        + 4
        + MAX_OUTPUTS * Output::MAX_BYTES
        + 8;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let p = Self {
            network: Decode::decode(r)?,
            rules: Decode::decode(r)?,
            last: Decode::decode(r)?,
            spends: r.list(MAX_NOTES, "spent notes")?,
            parents: r.list(MAX_NOTES, "parents")?,
            outputs: r.list(MAX_OUTPUTS, "outputs")?,
            fee: Decode::decode(r)?,
        };
        p.check_shape()?;
        Ok(p)
    }
}

/// Why a slip may not be voted on at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlipError {
    Shape,
    OtherNetwork,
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
    payment: Payment,
}
impl Slip {
    /// The caller vouches for: the owner's signature or the proof over
    /// [`Payment::id`]; every input exists or is an output of a named
    /// parent; inputs = outputs + fee. `owners` holds the owner of each
    /// spent note in order. A private payment gives the same value for
    /// each: its circuit has forced one owner.
    pub fn checked(
        payment: Payment,
        network: &GenesisHash,
        owners: &[OwnerCommit],
    ) -> Result<Self, SlipError> {
        payment.check_shape().map_err(|_| SlipError::Shape)?;
        if payment.network != *network {
            return Err(SlipError::OtherNetwork);
        }
        if owners.len() != payment.spends.len() {
            return Err(SlipError::Owners);
        }
        if owners.iter().collect::<BTreeSet<_>>().len() > 1 {
            return Err(SlipError::TwoOwners);
        }
        Ok(Self {
            id: payment.id(),
            payment,
        })
    }
    /// From the member's own durable log only.
    pub(crate) fn from_log(payment: Payment) -> Self {
        Self {
            id: payment.id(),
            payment,
        }
    }
    pub fn id(&self) -> PaymentId {
        self.id
    }
    pub fn payment(&self) -> &Payment {
        &self.payment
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
    pub const NEW: Self = Self {
        version: 0,
        state: State::Nothing,
    };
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
                put_list(out, &set.iter().copied().collect::<Vec<_>>());
            }
        }
    }
}

/// Field of a hash that may be missing.
pub(crate) fn option_bytes<T: Encode>(v: &Option<T>) -> Vec<u8> {
    let mut out = Vec::new();
    put_option(&mut out, v);
    out
}
