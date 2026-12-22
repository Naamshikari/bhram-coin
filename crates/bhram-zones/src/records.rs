//! Transaction bodies and stored records. Canonical bytes.
use bhram_core::encoding::{put_list, put_option};
use bhram_core::error::Result;
use bhram_core::{
    Amount, BlockHeader, Commit, Decode, Encode, Hash32, LeaderChain, OwnerCommit, Reader, Vote,
};
use bhram_ledger::{Genesis, ModuleProof, NoteProof};

macro_rules! record {
    ($(#[$m:meta])* $name:ident, $max:expr, { $($(#[$fm:meta])* $f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name { $($(#[$fm])* pub $f: $t),* }
        impl Encode for $name {
            fn encode(&self, o: &mut Vec<u8>) { $(self.$f.encode(o);)* }
        }
        impl Decode for $name {
            const MAX_BYTES: usize = $max;
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                Ok(Self { $($f: <$t>::decode(r)?),* })
            }
        }
    };
}

const CERT: usize = BlockHeader::MAX_BYTES + Commit::MAX_BYTES;

record!(
    /// A final header of a zone with the witnesses' signatures.
    Certificate, CERT, { header: BlockHeader, commit: Commit }
);
record!(
    /// Lock coins for `to` in a zone.
    Enter, 80, { zone: Hash32, to: OwnerCommit, amount: Amount }
);
record!(
    /// Prove an [`Exit`] of the zone.
    Claim, 48 + CERT + ModuleProof::MAX_BYTES,
    { zone: Hash32, n: u64, cert: Certificate, proof: ModuleProof }
);
record!(
    /// Name a claim, to pay it out or to cancel it.
    ClaimId, 40, { zone: Hash32, n: u64 }
);
record!(ShowHeader, 32 + CERT, { zone: Hash32, cert: Certificate });
record!(Conflict, 32 + 2 * CERT, { zone: Hash32, a: Certificate, b: Certificate });
record!(DoubleVote, 32 + 2 * Vote::MAX_BYTES, { zone: Hash32, a: Vote, b: Vote });
record!(ClaimNote, 32 + NoteProof::MAX_BYTES, { zone: Hash32, proof: NoteProof });

/// Open a zone. Every witness signs the transaction with the key it
/// votes with on the main network. `reserve` is locked at once and
/// belongs to `owner` inside the zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub epoch_ms: u64,
    pub owner: OwnerCommit,
    pub reserve: Amount,
    /// Strictly ascending.
    pub witnesses: Vec<OwnerCommit>,
    /// Their leader chains inside the zone, in the same order.
    pub chains: Vec<LeaderChain>,
}
impl Encode for Open {
    fn encode(&self, o: &mut Vec<u8>) {
        self.epoch_ms.encode(o);
        self.owner.encode(o);
        self.reserve.encode(o);
        put_list(o, &self.witnesses);
        put_list(o, &self.chains);
    }
}
impl Decode for Open {
    const MAX_BYTES: usize = 68 + (32 + LeaderChain::MAX_BYTES) * crate::MAX_WITNESSES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            epoch_ms: r.u64()?,
            owner: Decode::decode(r)?,
            reserve: Decode::decode(r)?,
            witnesses: r.list(crate::MAX_WITNESSES, "witnesses")?,
            chains: r.list(crate::MAX_WITNESSES, "leader chains")?,
        })
    }
}

/// Coins on their way into a zone, numbered without gaps per zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub to: OwnerCommit,
    pub amount: Amount,
}
impl Encode for Entry {
    fn encode(&self, o: &mut Vec<u8>) {
        self.to.encode(o);
        self.amount.encode(o);
    }
}
impl Decode for Entry {
    const MAX_BYTES: usize = 40;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            to: Decode::decode(r)?,
            amount: Decode::decode(r)?,
        })
    }
}

/// The witnesses' statement that these entries stand in the final state
/// of the main network. A quorum of them signs the transaction: the
/// same quorum decides everything else in the zone too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub first: u64,
    pub entries: Vec<Entry>,
}
pub const MAX_IMPORT: usize = 256;
impl Encode for Import {
    fn encode(&self, o: &mut Vec<u8>) {
        self.first.encode(o);
        put_list(o, &self.entries);
    }
}
impl Decode for Import {
    const MAX_BYTES: usize = 12 + 40 * MAX_IMPORT;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            first: r.u64()?,
            entries: r.list(MAX_IMPORT, "entries")?,
        })
    }
}

/// Coins burned in a zone, to appear elsewhere. The claim and the payout
/// on the main network each cost `fee`, taken from `amount`; nobody can
/// raise it afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit {
    pub to: OwnerCommit,
    pub amount: Amount,
    pub fee: Amount,
    /// Another zone, or the main network.
    pub zone: Option<Hash32>,
}
impl Encode for Exit {
    fn encode(&self, o: &mut Vec<u8>) {
        self.to.encode(o);
        self.amount.encode(o);
        self.fee.encode(o);
        put_option(o, &self.zone);
    }
}
impl Decode for Exit {
    const MAX_BYTES: usize = 81;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            to: Decode::decode(r)?,
            amount: Decode::decode(r)?,
            fee: Decode::decode(r)?,
            zone: r.option()?,
        })
    }
}

/// A zone that is stopping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closing {
    /// Closed from this epoch on.
    pub epoch: u64,
    /// The witnesses signed two histories; nothing from this height on
    /// counts. `None`: somebody says the zone stands still.
    pub limit: Option<u64>,
    /// Last good height shown and its state root.
    pub last: Option<(u64, Hash32)>,
}

/// The main network's record of a zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    pub genesis: Genesis,
    pub reserve: u64,
    /// Entries so far.
    pub entries: u64,
    pub closing: Option<Closing>,
}

/// A proven exit on the main network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending {
    pub exit: Exit,
    /// Zone height of the proof.
    pub height: u64,
    pub ready_epoch: u64,
    /// Paid. The record stays: it is what stops a second claim.
    pub done: bool,
}
impl Pending {
    /// Set aside for it: all but the fee already spent on the claim.
    pub fn held(&self) -> u64 {
        if self.done {
            0
        } else {
            let e = &self.exit;
            e.amount.micro().saturating_sub(e.fee.micro())
        }
    }
}

/// Everything in the main network's table, told apart by a first byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Zone(Box<Zone>),
    Entry(Entry),
    Pending(Pending),
    /// Where a validator is a witness, and the number of its leader chain
    /// there.
    Seat(Hash32, u32),
    /// A note claimed from a closed zone.
    Note,
}
impl Encode for Record {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Record::Zone(z) => {
                o.push(0);
                z.genesis.encode(o);
                z.reserve.encode(o);
                z.entries.encode(o);
                o.push(u8::from(z.closing.is_some()));
                if let Some(c) = &z.closing {
                    c.epoch.encode(o);
                    put_option(o, &c.limit);
                    put_option(o, &c.last.map(|l| l.0));
                    put_option(o, &c.last.map(|l| l.1));
                }
            }
            Record::Entry(e) => {
                o.push(1);
                e.encode(o);
            }
            Record::Pending(p) => {
                o.push(2);
                p.exit.encode(o);
                p.height.encode(o);
                p.ready_epoch.encode(o);
                o.push(u8::from(p.done));
            }
            Record::Seat(z, n) => {
                o.push(3);
                z.encode(o);
                n.encode(o);
            }
            Record::Note => o.push(4),
        }
    }
}
impl Decode for Record {
    const MAX_BYTES: usize = 128 + Genesis::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Record::Zone(Box::new(Zone {
                genesis: Decode::decode(r)?,
                reserve: r.u64()?,
                entries: r.u64()?,
                closing: if r.bool()? {
                    Some(Closing {
                        epoch: r.u64()?,
                        limit: r.option()?,
                        last: Option::zip(r.option()?, r.option()?),
                    })
                } else {
                    None
                },
            })),
            1 => Record::Entry(Decode::decode(r)?),
            2 => Record::Pending(Pending {
                exit: Decode::decode(r)?,
                height: r.u64()?,
                ready_epoch: r.u64()?,
                done: r.bool()?,
            }),
            3 => Record::Seat(Decode::decode(r)?, r.u32()?),
            4 => Record::Note,
            _ => return Err(bhram_core::CoreError::Invalid("zone record")),
        })
    }
}
