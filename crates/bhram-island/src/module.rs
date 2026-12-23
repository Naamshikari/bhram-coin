//! The part of island notes the ledger runs.
//!
//! Money it holds: values, bonds and fees of live notes, bonds and
//! earnings of keepers, and slashed money waiting for people a cheating
//! keeper harmed. [`held`] adds these up again from the records.
//!
//! Life of a note locked at time 0: until t1 it can be paid; until t2
//! its payment can be claimed. With a certificate the payee is paid at
//! once. Without one, claims wait for t2, because a certificate may
//! still be on its way; then one claim gets the note, several get what
//! [`Params::share`] says, and with none everything goes back.
//!
//! The value counts against the island's cap until t2, also when it has
//! been paid. Until then a second certificate can turn up, and what the
//! keepers lose must be more than all the second certificates together.
//!
//! Under the emergency lock a payment is claimed without a certificate, a
//! signature or a fee: the secret under the note's seal stands for it.
//! Two payments prove nothing then, but the payer does not get his money
//! back either: what was claimed before the lock is paid at t2, the rest
//! stays (`NoteRec::doubt`) for the release that ends the lock to decide.

use crate::error::{ensure, Error, Result};
use crate::params::*;
use crate::types::*;
use bhram_core::encoding::{put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{
    Amount, CoreError, Decode, Encode, GenesisHash, Hash32, OwnerCommit, PublicKeys, Reader,
};

type Decoded<T> = core::result::Result<T, CoreError>;

/// Raise with every change of behaviour.
pub const VERSION: u16 = 2;
pub const OPEN: u8 = 64;
pub const JOIN: u8 = 65;
pub const LEAVE: u8 = 66;
pub const COLLECT: u8 = 67;
pub const LOCK: u8 = 68;
pub const CLAIM: u8 = 69;
pub const COPY_PROOF: u8 = 70;
pub const KEEPER_PROOF: u8 = 71;
pub const KINDS: [u8; 8] = [
    OPEN,
    JOIN,
    LEAVE,
    COLLECT,
    LOCK,
    CLAIM,
    COPY_PROOF,
    KEEPER_PROOF,
];

pub trait Read {
    fn get(&self, key: &Hash32) -> Option<Vec<u8>>;
}
/// What the ledger offers. `pay`, `burn` and `to_insurance` take from
/// this module's bucket.
pub trait Host: Read {
    fn time_ms(&self) -> u64;
    fn genesis(&self) -> GenesisHash;
    fn signed_by(&self, who: &OwnerCommit) -> bool;
    /// First record at or after `key`.
    fn first_from(&self, key: &Hash32) -> Option<(Hash32, Vec<u8>)>;
    fn put(&mut self, key: Hash32, value: Vec<u8>) -> Result<()>;
    fn delete(&mut self, key: &Hash32);
    fn pay(&mut self, to: OwnerCommit, amount: Amount) -> Result<()>;
    fn burn(&mut self, amount: Amount) -> Result<()>;
    fn to_insurance(&mut self, amount: Amount) -> Result<()>;
    fn insurance(&self) -> u64;
    /// Does the emergency lock hold (docs/KEYS.md)?
    fn locked(&self) -> bool;
}

/// Transaction bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// Name seven keepers, the bond each must put up, the most value the
    /// island may hold and what keepers earn. Whoever sends this has no
    /// rights afterwards. `salt` tells islands with equal terms apart.
    Open {
        salt: Hash32,
        seats: [OwnerCommit; KEEPERS],
        bond: Amount,
        cap: Amount,
        fee_ppm: u32,
    },
    /// Take a seat; brings the bond. Keeper key and `owner` both sign.
    /// The first seven must be the named ones. Later an empty seat needs
    /// five approvals from the last full roster.
    Join {
        island: Hash32,
        seat: u8,
        keys: Box<PublicKeys>,
        owner: OwnerCommit,
        approvals: Vec<Approval>,
    },
    /// Give up a seat. `owner` signs; the keeper key may be lost.
    Leave {
        keeper: OwnerCommit,
    },
    /// Pay out earnings, and the bond once its time is over.
    Collect {
        keeper: OwnerCommit,
    },
    /// Lock a note. Brings value, bond (if `fallback`) and fee.
    Lock {
        owner: OwnerCommit,
        island: Hash32,
        roster: u32,
        spend_key: OwnerCommit,
        seal: Hash32,
        value: Amount,
        fallback: bool,
        /// t1 - now.
        spend_ms: u64,
    },
    /// Show where a note went. Anybody may send it; the money goes to the
    /// payee named in the request.
    Claim {
        spend: Box<Spend>,
        request: Request,
        certificate: Option<Box<Certificate>>,
    },
    CopyProof(Box<CopyProof>),
    KeeperProof(Box<KeeperProof>),
}
impl Call {
    pub fn kind(&self) -> u8 {
        match self {
            Self::Open { .. } => OPEN,
            Self::Join { .. } => JOIN,
            Self::Leave { .. } => LEAVE,
            Self::Collect { .. } => COLLECT,
            Self::Lock { .. } => LOCK,
            Self::Claim { .. } => CLAIM,
            Self::CopyProof(_) => COPY_PROOF,
            Self::KeeperProof(_) => KEEPER_PROOF,
        }
    }
    pub fn body(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            Self::Open {
                salt,
                seats,
                bond,
                cap,
                fee_ppm,
            } => {
                salt.encode(&mut o);
                for s in seats {
                    s.encode(&mut o);
                }
                bond.encode(&mut o);
                cap.encode(&mut o);
                fee_ppm.encode(&mut o);
            }
            Self::Join {
                island,
                seat,
                keys,
                owner,
                approvals,
            } => {
                island.encode(&mut o);
                seat.encode(&mut o);
                keys.encode(&mut o);
                owner.encode(&mut o);
                put_approvals(&mut o, approvals);
            }
            Self::Leave { keeper } | Self::Collect { keeper } => keeper.encode(&mut o),
            Self::Lock {
                owner,
                island,
                roster,
                spend_key,
                seal,
                value,
                fallback,
                spend_ms,
            } => {
                owner.encode(&mut o);
                island.encode(&mut o);
                roster.encode(&mut o);
                spend_key.encode(&mut o);
                seal.encode(&mut o);
                value.encode(&mut o);
                o.push(u8::from(*fallback));
                spend_ms.encode(&mut o);
            }
            Self::Claim {
                spend,
                request,
                certificate,
            } => {
                spend.encode(&mut o);
                request.encode(&mut o);
                match certificate {
                    None => o.push(0),
                    Some(c) => {
                        o.push(1);
                        c.encode(&mut o);
                    }
                }
            }
            Self::CopyProof(p) => p.encode(&mut o),
            Self::KeeperProof(p) => p.encode(&mut o),
        }
        o
    }
    pub fn parse(kind: u8, body: &[u8]) -> Result<Self> {
        if body.len() > bhram_core::params::MAX_TX_BYTES {
            return Err(CoreError::TooLarge("island body").into());
        }
        let r = &mut Reader::new(body);
        let call = match kind {
            OPEN => {
                let salt = Decode::decode(r)?;
                let mut seats = [OwnerCommit([0; 32]); KEEPERS];
                for s in &mut seats {
                    *s = Decode::decode(r)?;
                }
                Self::Open {
                    salt,
                    seats,
                    bond: Decode::decode(r)?,
                    cap: Decode::decode(r)?,
                    fee_ppm: r.u32()?,
                }
            }
            JOIN => Self::Join {
                island: Decode::decode(r)?,
                seat: r.u8()?,
                keys: Box::new(Decode::decode(r)?),
                owner: Decode::decode(r)?,
                approvals: r.list(QUORUM, "approvals")?,
            },
            LEAVE => Self::Leave {
                keeper: Decode::decode(r)?,
            },
            COLLECT => Self::Collect {
                keeper: Decode::decode(r)?,
            },
            LOCK => Self::Lock {
                owner: Decode::decode(r)?,
                island: Decode::decode(r)?,
                roster: r.u32()?,
                spend_key: Decode::decode(r)?,
                seal: Decode::decode(r)?,
                value: Decode::decode(r)?,
                fallback: r.bool()?,
                spend_ms: r.u64()?,
            },
            CLAIM => Self::Claim {
                spend: Box::new(Decode::decode(r)?),
                request: Decode::decode(r)?,
                certificate: r.option::<Certificate>()?.map(Box::new),
            },
            COPY_PROOF => Self::CopyProof(Box::new(Decode::decode(r)?)),
            KEEPER_PROOF => Self::KeeperProof(Box::new(Decode::decode(r)?)),
            k => return Err(CoreError::UnknownTxKind(k).into()),
        };
        if r.remaining() != 0 {
            return Err(CoreError::TrailingBytes.into());
        }
        Ok(call)
    }
    /// Signatures to check, about a millisecond each.
    pub fn work(&self) -> u32 {
        match self {
            Self::Join { approvals, .. } => approvals.len() as u32,
            Self::Claim { certificate, .. } => 1 + certificate.as_ref().map_or(0, |_| 5),
            Self::CopyProof(_) | Self::KeeperProof(_) => 2,
            _ => 0,
        }
    }
}

// --- records ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seat {
    /// The keeper named or sitting here.
    pub keeper: OwnerCommit,
    pub taken: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IslandRec {
    pub bond: Amount,
    pub cap: Amount,
    pub fee_ppm: u32,
    /// Last full roster, 0 for none yet. New notes only while every seat
    /// is taken.
    pub roster: u32,
    /// Value of the notes that are not closed, paid ones too.
    pub locked: Amount,
    /// Slashed money for people with a certificate that lost.
    pub pot: Amount,
    pub pot_until: u64,
    pub seats: Vec<Seat>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeeperRec {
    pub island: Hash32,
    pub seat: u8,
    pub owner: OwnerCommit,
    pub bond: Amount,
    pub earned: Amount,
    pub slashed: bool,
    /// 0 while in office; else when the bond is free.
    pub free_ms: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayerRec {
    pub since_ms: u64,
    pub locks: u64,
    /// Caught copying. For good.
    pub flagged: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimRec {
    pub challenge: Hash32,
    pub payee: OwnerCommit,
    /// Already paid out of slashed keeper bonds.
    pub got: Amount,
    /// Claimed under the emergency lock.
    pub late: bool,
}
/// What changes about a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRec {
    /// t2 on the ledger's own clock.
    pub due: u64,
    pub value: Amount,
    pub bond: Amount,
    pub fee: Amount,
    pub copied: bool,
    /// Two payments were shown under the lock. Nothing goes back.
    pub doubt: bool,
    /// Payment that got a certificate first, and who signed it.
    pub certified: Option<Winner>,
    pub claims: Vec<ClaimRec>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Winner {
    pub challenge: Hash32,
    pub seats: Vec<u8>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Clock {
    last_ms: u64,
    halted_ms: u64,
}

/// Records are written field by field; `bool` has no encoding of its own
/// in bhram-core.
trait Field: Sized {
    fn out(&self, o: &mut Vec<u8>);
    fn read(r: &mut Reader<'_>) -> Decoded<Self>;
}
macro_rules! plain {
    ($($t:ty),*) => {$(impl Field for $t {
        fn out(&self, o: &mut Vec<u8>) { self.encode(o) }
        fn read(r: &mut Reader<'_>) -> Decoded<Self> { Decode::decode(r) }
    })*};
}
plain!(u8, u32, u64, Amount, OwnerCommit, Hash32);
impl Field for bool {
    fn out(&self, o: &mut Vec<u8>) {
        o.push(u8::from(*self))
    }
    fn read(r: &mut Reader<'_>) -> Decoded<Self> {
        r.bool()
    }
}
impl Field for Option<Winner> {
    fn out(&self, o: &mut Vec<u8>) {
        put_option(o, self)
    }
    fn read(r: &mut Reader<'_>) -> Decoded<Self> {
        r.option()
    }
}
macro_rules! list {
    ($($t:ty, $max:expr);*) => {$(impl Field for Vec<$t> {
        fn out(&self, o: &mut Vec<u8>) { put_list(o, self) }
        fn read(r: &mut Reader<'_>) -> Decoded<Self> { r.list($max, "records") }
    })*};
}
list!(Seat, KEEPERS; ClaimRec, MAX_CLAIMS; u8, KEEPERS);
macro_rules! record {
    ($($t:ident { $($f:ident),* })*) => {$(
        impl Encode for $t {
            fn encode(&self, o: &mut Vec<u8>) { $(self.$f.out(o);)* }
        }
        impl Decode for $t {
            const MAX_BYTES: usize = 8 * 1024;
            fn decode(r: &mut Reader<'_>) -> Decoded<Self> {
                Ok(Self { $($f: Field::read(r)?),* })
            }
        }
    )*};
}
record! {
    Seat { keeper, taken }
    IslandRec { bond, cap, fee_ppm, roster, locked, pot, pot_until, seats }
    KeeperRec { island, seat, owner, bond, earned, slashed, free_ms }
    PayerRec { since_ms, locks, flagged }
    ClaimRec { challenge, payee, got, late }
    NoteRec { due, value, bond, fee, copied, doubt, certified, claims }
    Winner { challenge, seats }
    Clock { last_ms, halted_ms }
}

// The first byte of a key says what the record is, so that money can be
// counted again and the queue can be read in order of time.
const T_CLOCK: u8 = 1;
const T_ISLAND: u8 = 2;
const T_ROSTER: u8 = 3;
const T_KEEPER: u8 = 4;
const T_LOCK: u8 = 5;
const T_NOTE: u8 = 6;
const T_PAYER: u8 = 7;
const T_KEYS: u8 = 8;
const T_QUEUE: u8 = 9;

fn key(tag: u8, parts: &[&[u8]]) -> Hash32 {
    let mut h = tagged_hash("island/key", parts);
    if let Some(first) = h.first_mut() {
        *first = tag;
    }
    Hash32(h)
}
pub fn island_key(id: &Hash32) -> Hash32 {
    key(T_ISLAND, &[&id.0])
}
/// Where the bytes of a [`Roster`] are; prove this record to phones.
pub fn roster_key(island: &Hash32, version: u32) -> Hash32 {
    key(T_ROSTER, &[&island.0, &version.to_le_bytes()])
}
pub fn keeper_key(k: &OwnerCommit) -> Hash32 {
    key(T_KEEPER, &[&k.0])
}
/// Where the bytes of a [`Lock`] are; prove this record to phones.
pub fn lock_key(id: &Hash32) -> Hash32 {
    key(T_LOCK, &[&id.0])
}
pub fn note_key(id: &Hash32) -> Hash32 {
    key(T_NOTE, &[&id.0])
}
pub fn payer_key(owner: &OwnerCommit) -> Hash32 {
    key(T_PAYER, &[&owner.0])
}
fn keys_key(k: &OwnerCommit) -> Hash32 {
    key(T_KEYS, &[&k.0])
}
fn clock_key() -> Hash32 {
    key(T_CLOCK, &[])
}
/// Sorted by due time.
fn queue_key(due: u64, what: &Hash32) -> Hash32 {
    let mut k = [0u8; 32];
    let parts = [T_QUEUE].into_iter().chain(due.to_be_bytes()).chain(what.0);
    for (to, from) in k.iter_mut().zip(parts) {
        *to = from;
    }
    Hash32(k)
}
fn queue_due(k: &Hash32) -> Option<u64> {
    let (tag, rest) = k.0.split_first()?;
    let due = rest.first_chunk::<8>()?;
    (*tag == T_QUEUE).then(|| u64::from_be_bytes(*due))
}
pub fn island_id(genesis: &GenesisHash, body: &[u8]) -> Hash32 {
    Hash32(tagged_hash("island/id", &[&genesis.0, body]))
}
/// Id of the `number`-th lock of a wallet, counted from 1. Never used
/// twice, so no two notes can ever share votes.
pub fn lock_id(genesis: &GenesisHash, owner: &OwnerCommit, number: u64) -> Hash32 {
    Hash32(tagged_hash(
        "island/lock",
        &[&genesis.0, &owner.0, &number.to_le_bytes()],
    ))
}

/// Read a record.
pub fn read<T: Decode>(h: &dyn Read, k: &Hash32) -> Result<Option<T>> {
    h.get(k).map(|b| Ok(T::from_bytes(&b)?)).transpose()
}
fn need<T: Decode>(h: &dyn Read, k: &Hash32, what: &'static str) -> Result<T> {
    read(h, k)?.ok_or(Error::Rule(what))
}
fn write<T: Encode>(h: &mut dyn Host, k: Hash32, v: &T) -> Result<()> {
    h.put(k, v.to_bytes())
}

/// Money in the records, for the ledger's audit.
pub fn held<'a>(records: impl Iterator<Item = (&'a Hash32, &'a [u8])>) -> Result<u128> {
    let mut sum = 0u128;
    for (k, v) in records {
        let parts: Vec<Amount> = match k.0.first() {
            Some(&T_ISLAND) => vec![IslandRec::from_bytes(v)?.pot],
            Some(&T_KEEPER) => {
                let r = KeeperRec::from_bytes(v)?;
                vec![r.bond, r.earned]
            }
            Some(&T_NOTE) => {
                let r = NoteRec::from_bytes(v)?;
                vec![r.value, r.bond, r.fee]
            }
            _ => vec![],
        };
        for p in parts {
            sum = sum.saturating_add(u128::from(p.micro()));
        }
    }
    Ok(sum)
}

fn amount(micro: u64) -> Result<Amount> {
    Ok(Amount::from_micro(micro)?)
}
fn plus(a: Amount, b: Amount) -> Result<Amount> {
    amount(a.micro().saturating_add(b.micro()))
}
fn minus(a: Amount, b: Amount) -> Result<Amount> {
    let left = a.micro().checked_sub(b.micro());
    amount(left.ok_or(Error::Rule("not enough money in the record"))?)
}
fn times(a: Amount, n: u64) -> Result<Amount> {
    amount(a.micro().checked_mul(n).ok_or(CoreError::AmountRange)?)
}
/// `a * num / den`, rounded down.
fn part(a: Amount, num: u64, den: u64) -> Result<Amount> {
    let x = u128::from(a.micro()) * u128::from(num) / u128::from(den.max(1));
    amount(u64::try_from(x).map_err(|_| CoreError::AmountRange)?)
}

/// The rules, with their numbers. `C` is [`Real`] outside tests.
#[derive(Debug, Clone, Copy)]
pub struct Islands<C = Real> {
    pub p: Params,
    pub check: C,
}
impl Islands {
    pub fn new(p: Params) -> Self {
        Self { p, check: Real }
    }
}

impl<C: Check> Islands<C> {
    /// Money in and out. Cheap; refuses junk before any signature is
    /// checked.
    pub fn quote(
        &self,
        h: &dyn Read,
        call: &Call,
        fee_from_note: Amount,
    ) -> Result<(Amount, Amount)> {
        let zero = Amount::ZERO;
        Ok(match call {
            Call::Join { island, .. } => {
                let i: IslandRec = need(h, &island_key(island), "no such island")?;
                (i.bond, zero)
            }
            Call::Lock {
                island,
                value,
                fallback,
                ..
            } => {
                let i: IslandRec = need(h, &island_key(island), "no such island")?;
                let all = plus(*value, self.keeper_fee(&i, *value)?)?;
                (plus(all, self.bond_for(*value, *fallback)?)?, zero)
            }
            Call::Claim { spend, .. } => {
                need::<NoteRec>(h, &note_key(&spend.lock), "no such note")?;
                (zero, fee_from_note)
            }
            Call::CopyProof(p) => {
                let n: NoteRec = need(h, &note_key(p.lock()), "no such note")?;
                ensure(!n.copied, "already known")?;
                (zero, zero)
            }
            Call::KeeperProof(p) => {
                let k: KeeperRec = need(h, &keeper_key(&p.keeper), "no such keeper")?;
                ensure(!k.slashed && !k.bond.is_zero(), "nothing left to take")?;
                (zero, zero)
            }
            _ => (zero, zero),
        })
    }
    pub fn keeper_fee(&self, i: &IslandRec, value: Amount) -> Result<Amount> {
        part(value, u64::from(i.fee_ppm), 1_000_000)
    }
    pub fn bond_for(&self, value: Amount, fallback: bool) -> Result<Amount> {
        if fallback {
            times(value, self.p.bond_ratio)
        } else {
            Ok(Amount::ZERO)
        }
    }

    /// Time that counts for deadlines: the chain's, without its halts.
    fn now(&self, h: &dyn Host) -> Result<u64> {
        let c: Clock = read(h, &clock_key())?.unwrap_or_default();
        Ok(h.time_ms().saturating_sub(c.halted_ms))
    }

    /// The deposit is in the bucket already; `fee_from_note` leaves it
    /// afterwards.
    pub fn apply(&self, h: &mut dyn Host, call: &Call, fee_from_note: Amount) -> Result<()> {
        match call {
            Call::Open {
                seats,
                bond,
                cap,
                fee_ppm,
                ..
            } => self.open(h, call, seats, *bond, *cap, *fee_ppm),
            Call::Join {
                island,
                seat,
                keys,
                owner,
                approvals,
            } => self.join(h, island, *seat, keys, owner, approvals),
            Call::Leave { keeper } => self.leave(h, keeper),
            Call::Collect { keeper } => self.collect(h, keeper),
            Call::Lock {
                owner,
                island,
                roster,
                spend_key,
                seal,
                value,
                fallback,
                spend_ms,
            } => self.lock(
                h, owner, island, *roster, spend_key, seal, *value, *fallback, *spend_ms,
            ),
            Call::Claim {
                spend,
                request,
                certificate,
            } => self.claim(h, spend, request, certificate.as_deref(), fee_from_note),
            Call::CopyProof(p) => {
                let lock: Lock = need(h, &lock_key(p.lock()), "no such note")?;
                let mut n: NoteRec = need(h, &note_key(p.lock()), "no such note")?;
                ensure(!n.copied, "already known")?;
                p.verify(&self.check, &h.genesis(), &lock)?;
                self.copied(h, &lock, &mut n)?;
                write(h, note_key(&lock.id), &n)
            }
            Call::KeeperProof(p) => {
                let k: KeeperRec = need(h, &keeper_key(&p.keeper), "no such keeper")?;
                ensure(!k.slashed && !k.bond.is_zero(), "nothing left to take")?;
                let keys: PublicKeys = need(h, &keys_key(&p.keeper), "no such keeper")?;
                p.verify(&self.check, &h.genesis(), &keys)?;
                self.slash(h, &p.keeper)
            }
        }
    }

    fn open(
        &self,
        h: &mut dyn Host,
        call: &Call,
        seats: &[OwnerCommit; KEEPERS],
        bond: Amount,
        cap: Amount,
        fee_ppm: u32,
    ) -> Result<()> {
        let mut sorted = *seats;
        sorted.sort();
        ensure(
            sorted.is_sorted_by(|a, b| a < b) && !sorted.iter().any(|s| s.is_zero()),
            "seven different keepers are needed",
        )?;
        ensure(
            bond.micro() >= self.p.min_keeper_bond,
            "the keepers' bond is too small",
        )?;
        ensure(
            !cap.is_zero() && cap <= times(bond, self.p.cap_ratio)?,
            "the cap is too high for these bonds",
        )?;
        ensure(
            u64::from(fee_ppm) <= self.p.max_fee_ppm,
            "the keepers' fee is too high",
        )?;
        let k = island_key(&island_id(&h.genesis(), &call.body()));
        ensure(h.get(&k).is_none(), "this island exists")?;
        let seats = seats.iter().map(|s| Seat {
            keeper: *s,
            taken: false,
        });
        write(
            h,
            k,
            &IslandRec {
                bond,
                cap,
                fee_ppm,
                roster: 0,
                locked: Amount::ZERO,
                pot: Amount::ZERO,
                pot_until: 0,
                seats: seats.collect(),
            },
        )
    }

    fn join(
        &self,
        h: &mut dyn Host,
        id: &Hash32,
        seat: u8,
        keys: &PublicKeys,
        owner: &OwnerCommit,
        approvals: &[Approval],
    ) -> Result<()> {
        let mut i: IslandRec = need(h, &island_key(id), "no such island")?;
        let me = keys.commit();
        ensure(is_keeper(keys), "not a keeper's key")?;
        ensure(
            h.signed_by(&me) && h.signed_by(owner),
            "keeper and owner must both sign",
        )?;
        // A key sits once in its life. So its votes belong to one island
        // and a keeper that lost its journal cannot come back as itself.
        ensure(
            h.get(&keeper_key(&me)).is_none(),
            "a keeper key is used only once",
        )?;
        let s = i
            .seats
            .get(usize::from(seat))
            .copied()
            .ok_or(Error::Rule("no such seat"))?;
        ensure(!s.taken, "this seat is taken")?;
        if i.roster == 0 {
            ensure(s.keeper == me, "this seat is for another keeper")?;
            ensure(approvals.is_empty(), "no approval needed")?;
        } else {
            let old: Roster = need(h, &roster_key(id, i.roster), "no roster")?;
            ensure(
                approvals.len() == QUORUM && approvals.is_sorted_by(|a, b| a.seat < b.seat),
                "five keepers must approve",
            )?;
            let now = h.time_ms();
            for a in approvals {
                ensure(
                    now <= a.until_ms && a.until_ms <= now.saturating_add(APPROVAL_MS),
                    "an approval is over or lasts too long",
                )?;
                let d = Approval::digest(&h.genesis(), &old, seat, &me, owner, a.until_ms);
                let k = old.key(a.seat)?;
                let r: KeeperRec = need(h, &keeper_key(&k.commit()), "no such keeper")?;
                ensure(!r.slashed, "a cheating keeper has no say")?;
                ensure(self.check.check(k, &d, &a.sig), "an approval is not valid")?;
            }
        }
        if let Some(s) = i.seats.get_mut(usize::from(seat)) {
            *s = Seat {
                keeper: me,
                taken: true,
            };
        }
        write(
            h,
            keeper_key(&me),
            &KeeperRec {
                island: *id,
                seat,
                owner: *owner,
                bond: i.bond,
                earned: Amount::ZERO,
                slashed: false,
                free_ms: 0,
            },
        )?;
        write(h, keys_key(&me), keys)?;
        if i.seats.iter().all(|s| s.taken) {
            i.roster = i
                .roster
                .checked_add(1)
                .ok_or(Error::Rule("too many rosters"))?;
            let keys: Vec<PublicKeys> = i
                .seats
                .iter()
                .map(|s| need(h, &keys_key(&s.keeper), "no such keeper"))
                .collect::<Result<_>>()?;
            let r = Roster {
                island: *id,
                version: i.roster,
                keys: keys.try_into().map_err(|_| Error::Rule("no roster"))?,
            };
            write(h, roster_key(id, i.roster), &r)?;
        }
        write(h, island_key(id), &i)
    }

    fn vacate(&self, h: &mut dyn Host, id: &Hash32, seat: u8, who: &OwnerCommit) -> Result<()> {
        let mut i: IslandRec = need(h, &island_key(id), "no such island")?;
        if let Some(s) = i.seats.get_mut(usize::from(seat)) {
            if s.keeper == *who {
                s.taken = false;
            }
        }
        write(h, island_key(id), &i)
    }

    /// The bond stays until every note that counted on this keeper is
    /// closed and its evidence time is over.
    fn leave(&self, h: &mut dyn Host, who: &OwnerCommit) -> Result<()> {
        let mut k: KeeperRec = need(h, &keeper_key(who), "no such keeper")?;
        ensure(h.signed_by(&k.owner), "the owner did not sign")?;
        ensure(!k.slashed && k.free_ms == 0, "not in office")?;
        k.free_ms = self
            .now(h)?
            .saturating_add(self.p.max_life_ms())
            .saturating_add(self.p.evidence_ms);
        write(h, keeper_key(who), &k)?;
        self.vacate(h, &k.island, k.seat, who)
    }

    fn collect(&self, h: &mut dyn Host, who: &OwnerCommit) -> Result<()> {
        let mut k: KeeperRec = need(h, &keeper_key(who), "no such keeper")?;
        ensure(h.signed_by(&k.owner), "the owner did not sign")?;
        let mut sum = k.earned;
        k.earned = Amount::ZERO;
        if k.free_ms != 0 && self.now(h)? >= k.free_ms {
            sum = plus(sum, k.bond)?;
            k.bond = Amount::ZERO;
        }
        ensure(!sum.is_zero(), "nothing to collect yet")?;
        write(h, keeper_key(who), &k)?;
        h.pay(k.owner, sum)
    }

    #[allow(clippy::too_many_arguments)]
    fn lock(
        &self,
        h: &mut dyn Host,
        owner: &OwnerCommit,
        island: &Hash32,
        roster: u32,
        spend_key: &OwnerCommit,
        seal: &Hash32,
        value: Amount,
        fallback: bool,
        spend_ms: u64,
    ) -> Result<()> {
        ensure(h.signed_by(owner), "the owner did not sign")?;
        ensure(!spend_key.is_zero(), "no key to pay with")?;
        ensure(
            (self.p.min_note..=self.p.max_note).contains(&value.micro()),
            "a note of this value is not allowed",
        )?;
        ensure(
            spend_ms > 0 && spend_ms <= self.p.max_spend_ms,
            "the time to pay is not allowed",
        )?;
        let mut i: IslandRec = need(h, &island_key(island), "no such island")?;
        ensure(
            i.roster == roster && roster != 0 && i.seats.iter().all(|s| s.taken),
            "the island has an empty seat or other keepers",
        )?;
        i.locked = plus(i.locked, value)?;
        ensure(i.locked <= i.cap, "the island is full")?;
        let now = self.now(h)?;
        let mut payer = read(h, &payer_key(owner))?.unwrap_or(PayerRec {
            since_ms: now,
            locks: 0,
            flagged: false,
        });
        ensure(!payer.flagged, "this wallet was caught copying")?;
        ensure(
            !fallback || now.saturating_sub(payer.since_ms) >= self.p.wallet_age_ms,
            "a wallet needs seven days before its notes get a fallback",
        )?;
        payer.locks = payer
            .locks
            .checked_add(1)
            .ok_or(Error::Rule("too many locks"))?;
        let id = lock_id(&h.genesis(), owner, payer.locks);
        let wall = h.time_ms();
        let bond = self.bond_for(value, fallback)?;
        let t1 = wall.saturating_add(spend_ms);
        let lock = Lock {
            id,
            island: *island,
            roster,
            owner: *owner,
            spend_key: *spend_key,
            seal: *seal,
            value,
            bond,
            locked_ms: wall,
            bonded_until_ms: if fallback {
                wall.saturating_add(self.p.bonded_ms).min(t1)
            } else {
                0
            },
            spend_until_ms: t1,
            claim_until_ms: t1.saturating_add(self.p.claim_ms),
        };
        let n = NoteRec {
            due: now.saturating_add(spend_ms).saturating_add(self.p.claim_ms),
            value,
            bond,
            fee: self.keeper_fee(&i, value)?,
            copied: false,
            doubt: false,
            certified: None,
            claims: Vec::new(),
        };
        write(h, island_key(island), &i)?;
        write(h, payer_key(owner), &payer)?;
        write(h, lock_key(&id), &lock)?;
        write(h, queue_key(n.due, &id), &id)?;
        write(h, note_key(&id), &n)
    }

    fn claim(
        &self,
        h: &mut dyn Host,
        spend: &Spend,
        request: &Request,
        certificate: Option<&Certificate>,
        fee: Amount,
    ) -> Result<()> {
        let id = spend.lock;
        let lock: Lock = need(h, &lock_key(&id), "no such note")?;
        let mut n: NoteRec = need(h, &note_key(&id), "no such note")?;
        let c = spend.challenge;
        let late = h.locked();
        ensure(
            !late || certificate.is_none(),
            "under the lock no keeper's signature counts; claim without them",
        )?;
        ensure(!n.doubt || late, "this note waits for a decision")?;
        ensure(request.challenge() == c, "paid to somebody else")?;
        ensure(!request.payee.is_zero(), "nobody to pay")?;
        ensure(
            n.certified.as_ref().is_none_or(|w| w.challenge != c),
            "already paid",
        )?;
        spend.verify(&self.check, &h.genesis(), &lock)?;
        let known = n.claims.iter().position(|x| x.challenge == c);
        // Any payment other than one we know is a proof of copying.
        let copied = n.certified.is_some() || n.claims.iter().any(|x| x.challenge != c);

        let mut paid_now = Amount::ZERO;
        if let Some(cert) = certificate {
            ensure(cert.challenge == c, "certificate for another payment")?;
            let roster: Roster = need(h, &roster_key(&lock.island, lock.roster), "no roster")?;
            cert.verify(&self.check, &h.genesis(), &lock, &roster)?;
            match &n.certified {
                None => {
                    if let Some(k) = known {
                        n.claims.remove(k);
                    }
                    paid_now = n.value;
                    n.value = Amount::ZERO;
                    self.reward(h, &roster, &cert.seats(), &mut n)?;
                    n.certified = Some(Winner {
                        challenge: c,
                        seats: cert.seats(),
                    });
                }
                // Three or more bad keepers. The first certificate has
                // the note; this one gets what slashed bonds can give.
                Some(w) => {
                    for seat in cert.seats().iter().filter(|s| w.seats.contains(s)) {
                        self.slash(h, &roster.key(*seat)?.commit())?;
                    }
                    let before = known
                        .and_then(|k| n.claims.get(k))
                        .map_or(Amount::ZERO, |x| x.got);
                    let mut i: IslandRec = need(h, &island_key(&lock.island), "no such island")?;
                    paid_now = minus(lock.value, before)?.min(i.pot);
                    ensure(known.is_none() || !paid_now.is_zero(), "nothing new")?;
                    i.pot = minus(i.pot, paid_now)?;
                    write(h, island_key(&lock.island), &i)?;
                    let got = plus(before, paid_now)?;
                    if let Some(x) = known.and_then(|k| n.claims.get_mut(k)) {
                        x.got = got;
                    } else {
                        // Without room to remember it no money either: it
                        // could be handed in again and again.
                        ensure(n.claims.len() < MAX_CLAIMS, "too many claims on this note")?;
                        n.claims.push(ClaimRec {
                            challenge: c,
                            payee: request.payee,
                            got,
                            late,
                        });
                    }
                }
            }
        } else {
            ensure(known.is_none(), "already known")?;
            ensure(n.claims.len() < MAX_CLAIMS, "too many claims on this note")?;
            n.claims.push(ClaimRec {
                challenge: c,
                payee: request.payee,
                got: Amount::ZERO,
                late,
            });
        }
        if copied && !n.copied {
            if late {
                n.doubt = true;
            } else {
                self.copied(h, &lock, &mut n)?;
            }
        }
        write(h, note_key(&id), &n)?;
        if !fee.is_zero() {
            ensure(
                h.signed_by(&request.payee) && fee.micro() <= MAX_FEE_FROM_NOTE && paid_now > fee,
                "the fee cannot come out of this note",
            )?;
            paid_now = minus(paid_now, fee)?;
        }
        if !paid_now.is_zero() {
            h.pay(request.payee, paid_now)?;
        }
        Ok(())
    }

    fn unlock_value(&self, h: &mut dyn Host, lock: &Lock) -> Result<()> {
        let mut i: IslandRec = need(h, &island_key(&lock.island), "no such island")?;
        i.locked = minus(i.locked, lock.value)?;
        write(h, island_key(&lock.island), &i)
    }

    /// The note's fee, in equal parts to the five who signed.
    fn reward(&self, h: &mut dyn Host, r: &Roster, seats: &[u8], n: &mut NoteRec) -> Result<()> {
        let share = part(n.fee, 1, QUORUM as u64)?;
        for s in seats {
            let k = keeper_key(&r.key(*s)?.commit());
            let mut rec: KeeperRec = need(h, &k, "no such keeper")?;
            if !rec.slashed {
                rec.earned = plus(rec.earned, share)?;
                n.fee = minus(n.fee, share)?;
                write(h, k, &rec)?;
            }
        }
        self.fine(h, std::mem::replace(&mut n.fee, Amount::ZERO))
    }

    /// The payer signed two payments: penalty now, the rest of the bond
    /// waits for those he harmed.
    fn copied(&self, h: &mut dyn Host, lock: &Lock, n: &mut NoteRec) -> Result<()> {
        n.copied = true;
        let penalty = times(lock.value, self.p.penalty_ratio)?.min(n.bond);
        n.bond = minus(n.bond, penalty)?;
        let k = payer_key(&lock.owner);
        let mut payer: PayerRec = need(h, &k, "no such wallet")?;
        payer.flagged = true;
        write(h, k, &payer)?;
        self.fine(h, penalty)
    }

    fn slash(&self, h: &mut dyn Host, who: &OwnerCommit) -> Result<()> {
        let mut k: KeeperRec = need(h, &keeper_key(who), "no such keeper")?;
        if k.slashed {
            return Ok(());
        }
        k.slashed = true;
        let all = plus(k.bond, k.earned)?;
        k.bond = Amount::ZERO;
        k.earned = Amount::ZERO;
        write(h, keeper_key(who), &k)?;
        self.vacate(h, &k.island, k.seat, who)?;
        let lost = part(all, self.p.keeper_penalty_permille.min(1000), 1000)?;
        let mut i: IslandRec = need(h, &island_key(&k.island), "no such island")?;
        i.pot = plus(i.pot, minus(all, lost)?)?;
        i.pot_until = self.now(h)?.saturating_add(self.p.max_life_ms());
        write(h, queue_key(i.pot_until, &k.island), &k.island)?;
        write(h, island_key(&k.island), &i)?;
        self.fine(h, lost)
    }

    fn fine(&self, h: &mut dyn Host, a: Amount) -> Result<()> {
        let room = self.p.insurance_cap.saturating_sub(h.insurance());
        let insured = amount(a.micro().min(room))?;
        let burned = minus(a, insured)?;
        if !insured.is_zero() {
            h.to_insurance(insured)?;
        }
        if !burned.is_zero() {
            h.burn(burned)?;
        }
        Ok(())
    }

    /// Before the transactions of every block. A note that is due but
    /// has to wait for the next block stays open, also for claims.
    pub fn on_block(&self, h: &mut dyn Host) -> Result<()> {
        let time = h.time_ms();
        let mut c: Clock = read(h, &clock_key())?.unwrap_or(Clock {
            last_ms: time,
            halted_ms: 0,
        });
        let gap = time.saturating_sub(c.last_ms);
        if gap > HALT_MS {
            c.halted_ms = c.halted_ms.saturating_add(gap);
        }
        c.last_ms = time;
        write(h, clock_key(), &c)?;
        let now = time.saturating_sub(c.halted_ms);
        let mut steps = 0usize;
        while steps < MAX_STEPS_PER_BLOCK {
            let Some((k, what)) = h.first_from(&queue_key(0, &Hash32::ZERO)) else {
                break;
            };
            if queue_due(&k).is_none_or(|due| due > now) {
                break;
            }
            h.delete(&k);
            let id = Hash32::from_bytes(&what)?;
            steps = steps.saturating_add(if h.get(&note_key(&id)).is_some() {
                self.close(h, &id)?
            } else {
                self.sweep(h, &id, now)?
            });
        }
        Ok(())
    }

    /// Slashed money nobody can claim any more.
    fn sweep(&self, h: &mut dyn Host, island: &Hash32, now: u64) -> Result<usize> {
        let mut i: IslandRec = need(h, &island_key(island), "no such island")?;
        if i.pot_until <= now {
            let pot = std::mem::replace(&mut i.pot, Amount::ZERO);
            write(h, island_key(island), &i)?;
            self.fine(h, pot)?;
        }
        Ok(1)
    }

    fn close(&self, h: &mut dyn Host, id: &Hash32) -> Result<usize> {
        let lock: Lock = need(h, &lock_key(id), "no such note")?;
        let mut n: NoteRec = need(h, &note_key(id), "no such note")?;
        self.unlock_value(h, &lock)?;
        // In doubt only what was claimed before the lock is sure.
        let doubt = n.doubt;
        let sure = |c: &&ClaimRec| !(doubt && c.late);
        let asking = n.claims.iter().filter(sure).count() as u64;
        let all = asking.saturating_add(u64::from(n.certified.is_some()));
        let mut pot = plus(n.value, n.bond)?;
        let most = amount(self.p.share(lock.value.micro(), all))?;
        let share = part(pot, 1, asking.max(1))?.min(most);
        for c in n.claims.iter().filter(sure) {
            let due = minus(lock.value, c.got)?.min(share);
            if !due.is_zero() {
                pot = minus(pot, due)?;
                h.pay(c.payee, due)?;
            }
        }
        let steps = n.claims.len().saturating_add(2);
        if n.doubt {
            // `value` and `bond` are only two names for one sum here.
            n.value = pot.min(lock.value);
            n.bond = minus(pot, n.value)?;
            n.claims.retain(|c| c.late);
            write(h, note_key(id), &n)?;
            return Ok(steps);
        }
        h.delete(&lock_key(id));
        h.delete(&note_key(id));
        if n.copied {
            self.fine(h, plus(pot, n.fee)?)?;
        } else {
            let back = plus(pot, n.fee)?;
            if !back.is_zero() {
                h.pay(lock.owner, back)?;
            }
        }
        Ok(steps)
    }
}
