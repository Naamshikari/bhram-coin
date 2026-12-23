//! Transaction bodies and stored records. Canonical bytes.
use crate::Tree;
use bhram_core::encoding::{put_list, put_option};
use bhram_core::error::Result;
use bhram_core::params::MAX_MODULE_PROOF_BYTES;
use bhram_core::{Amount, CoreError, Decode, Encode, Hash32, OwnerCommit, Reader, Tx};

macro_rules! record {
    ($(#[$m:meta])* $name:ident, $max:expr, { $($(#[$fm:meta])* $f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

record!(
    /// Lock coins for `to` in a zone.
    Enter, 72, { zone: Hash32, to: OwnerCommit, amount: Amount }
);
record!(
    /// The zone's next step. What was paid and the opened tree are the
    /// proof of the same transaction, see [`StepData`]; its hash is here,
    /// so the author's signature covers them.
    Step, 144, {
        zone: Hash32,
        /// Counts from 0 without gaps.
        number: u64,
        /// The key that signs it.
        author: OwnerCommit,
        /// All fees in it, those of the items included. They pay the main
        /// network; the author keeps the rest.
        fees: Amount,
        /// The zone's tree afterwards.
        root: Hash32,
        /// [`bhram_core::ModuleProof::commitment`] of the data.
        data: Hash32,
    }
);

/// Open a zone. Every witness signs with the key it votes with on the
/// main network. `reserve` goes in at once and belongs to `owner` there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub owner: OwnerCommit,
    pub reserve: Amount,
    /// Strictly ascending.
    pub witnesses: Vec<OwnerCommit>,
}
impl Encode for Open {
    fn encode(&self, o: &mut Vec<u8>) {
        self.owner.encode(o);
        self.reserve.encode(o);
        put_list(o, &self.witnesses);
    }
}
impl Decode for Open {
    const MAX_BYTES: usize = 44 + 32 * crate::MAX_WITNESSES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            owner: Decode::decode(r)?,
            reserve: Decode::decode(r)?,
            witnesses: r.list(crate::MAX_WITNESSES, "witnesses")?,
        })
    }
}

/// Bring a finished, signed payment of the zone to its door on the main
/// network, past the witnesses. Anybody may do it for anybody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub zone: Hash32,
    pub tx: Tx,
}
impl Encode for Ask {
    fn encode(&self, o: &mut Vec<u8>) {
        self.zone.encode(o);
        self.tx.encode(o);
    }
}
impl Decode for Ask {
    const MAX_BYTES: usize = 32 + crate::MAX_ASK_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            zone: Decode::decode(r)?,
            tx: Decode::decode(r)?,
        })
    }
}

/// What a member needs to compute a step from the root alone, and what
/// anybody needs later to do it again from the step alone. Kept for good.
#[derive(Debug, Clone)]
pub struct StepData {
    /// The zone before the step, opened where it is touched.
    pub tree: Tree,
    /// The items it takes in from the door, in their order.
    pub taken: Vec<Taken>,
    pub txs: Vec<Tx>,
}
/// No payment is that small; only a bound for the decoder.
const MAX_STEP_TXS: usize = 1_024;
impl Encode for StepData {
    fn encode(&self, o: &mut Vec<u8>) {
        self.tree.encode(o);
        put_list(o, &self.taken);
        put_list(o, &self.txs);
    }
}
impl Decode for StepData {
    const MAX_BYTES: usize = MAX_MODULE_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            tree: Decode::decode(r)?,
            taken: r.list(crate::MAX_TAKEN as usize, "items taken")?,
            txs: r.list(MAX_STEP_TXS, "payments of a step")?,
        })
    }
}

/// An item at the door as a step deals with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    Coins {
        to: OwnerCommit,
        amount: Amount,
    },
    /// A brought payment, carried out.
    Done(Tx),
    /// A brought payment that is not possible.
    Refused(Tx),
}
impl Taken {
    pub fn is(&self, what: &What) -> bool {
        match (self, what) {
            (Taken::Coins { to, amount }, What::Coins { to: t, amount: a }) => {
                to == t && amount == a
            }
            (Taken::Done(tx) | Taken::Refused(tx), What::Asked(h)) => crate::full_digest(tx) == *h,
            _ => false,
        }
    }
    pub fn tx(&self) -> Option<&Tx> {
        match self {
            Taken::Coins { .. } => None,
            Taken::Done(tx) | Taken::Refused(tx) => Some(tx),
        }
    }
}
impl Encode for Taken {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Taken::Coins { to, amount } => {
                o.push(0);
                to.encode(o);
                amount.encode(o);
            }
            Taken::Done(tx) => {
                o.push(1);
                tx.encode(o);
            }
            Taken::Refused(tx) => {
                o.push(2);
                tx.encode(o);
            }
        }
    }
}
impl Decode for Taken {
    const MAX_BYTES: usize = 1 + crate::MAX_ASK_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Taken::Coins {
                to: Decode::decode(r)?,
                amount: Decode::decode(r)?,
            },
            1 => Taken::Done(Decode::decode(r)?),
            2 => Taken::Refused(Decode::decode(r)?),
            _ => return Err(CoreError::Invalid("item of a step")),
        })
    }
}

/// Coins that leave a zone: the body of a [`crate::LEAVE`] payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit {
    pub to: OwnerCommit,
    pub amount: Amount,
    /// Another zone, or the main network. A zone that is gone counts as
    /// the main network.
    pub zone: Option<Hash32>,
}
impl Encode for Exit {
    fn encode(&self, o: &mut Vec<u8>) {
        self.to.encode(o);
        self.amount.encode(o);
        put_option(o, &self.zone);
    }
}
impl Decode for Exit {
    const MAX_BYTES: usize = 73;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            to: Decode::decode(r)?,
            amount: Decode::decode(r)?,
            zone: r.option()?,
        })
    }
}

/// The main network's record of a zone: all it keeps of it, besides what
/// waits at the door.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    pub id: Hash32,
    /// Permanent names of the witnesses, ascending.
    pub witnesses: Vec<OwnerCommit>,
    pub root: Hash32,
    /// Main block it was opened in.
    pub opened: u64,
    /// Steps made so far.
    pub steps: u64,
    /// All coins of the zone, those waiting at the door included.
    pub reserve: u64,
    /// Items that came to the door so far, and those taken in.
    pub came: u64,
    pub taken: u64,
}
impl Encode for Zone {
    fn encode(&self, o: &mut Vec<u8>) {
        self.id.encode(o);
        put_list(o, &self.witnesses);
        self.root.encode(o);
        for n in [self.opened, self.steps, self.reserve, self.came, self.taken] {
            n.encode(o);
        }
    }
}
impl Decode for Zone {
    const MAX_BYTES: usize = 108 + 32 * crate::MAX_WITNESSES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            id: Decode::decode(r)?,
            witnesses: r.list(crate::MAX_WITNESSES, "witnesses")?,
            root: Decode::decode(r)?,
            opened: r.u64()?,
            steps: r.u64()?,
            reserve: r.u64()?,
            came: r.u64()?,
            taken: r.u64()?,
        })
    }
}

/// Something at the door of a zone, numbered without gaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub what: What,
    /// Block it came in. A step takes only what came in an earlier one.
    pub height: u64,
    /// Overdue from this epoch on.
    pub due: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// Coins locked for `to`.
    Coins { to: OwnerCommit, amount: Amount },
    /// A payment, by [`crate::full_digest`].
    Asked(Hash32),
}
impl Encode for Item {
    fn encode(&self, o: &mut Vec<u8>) {
        match &self.what {
            What::Coins { to, amount } => {
                o.push(0);
                to.encode(o);
                amount.encode(o);
            }
            What::Asked(h) => {
                o.push(1);
                h.encode(o);
            }
        }
        self.height.encode(o);
        self.due.encode(o);
    }
}
impl Decode for Item {
    const MAX_BYTES: usize = 57;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let what = match r.u8()? {
            0 => What::Coins {
                to: Decode::decode(r)?,
                amount: Decode::decode(r)?,
            },
            1 => What::Asked(Decode::decode(r)?),
            _ => return Err(CoreError::Invalid("item at a zone's door")),
        };
        Ok(Self {
            what,
            height: r.u64()?,
            due: r.u64()?,
        })
    }
}

/// Everything in the main network's table, told apart by a first byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Zone(Zone),
    Item(Item),
    /// Bytes zones may still use, as of this block time.
    Room {
        left: u64,
        time_ms: u64,
    },
}
impl Encode for Record {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Record::Zone(z) => {
                o.push(0);
                z.encode(o);
            }
            Record::Item(i) => {
                o.push(1);
                i.encode(o);
            }
            Record::Room { left, time_ms } => {
                o.push(2);
                left.encode(o);
                time_ms.encode(o);
            }
        }
    }
}
impl Decode for Record {
    const MAX_BYTES: usize = 1 + Zone::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Record::Zone(Decode::decode(r)?),
            1 => Record::Item(Decode::decode(r)?),
            2 => Record::Room {
                left: r.u64()?,
                time_ms: r.u64()?,
            },
            _ => return Err(CoreError::Invalid("zone record")),
        })
    }
}
