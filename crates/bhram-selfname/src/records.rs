//! What the ledger keeps for this module, as records in its key-value
//! table. Keys are hashes, so nobody can crowd one part of the table;
//! the two lists that are read in order share the first eight bytes of a
//! hash within one minute, or one part of an epoch.

use crate::error::{Error, Result};
use crate::hash::Digest;
use crate::note::{NoteRecord, PAIRS};
pub use bhram_private::state::Stop;
use bhram_core::encoding::{put_length, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, Hash32, OwnerCommit, Reader};

pub trait Records {
    fn get(&self, key: &Hash32) -> Option<Vec<u8>>;
    /// The first record at or after `key`.
    fn next(&self, key: &Hash32) -> Option<(Hash32, Vec<u8>)>;
}
pub trait RecordsMut: Records {
    fn put(&mut self, key: Hash32, value: Vec<u8>) -> Result<()>;
    fn delete(&mut self, key: &Hash32);
}
/// The first byte of every record says whether it holds money. Much of
/// what follows is chosen by users; without that byte somebody could make
/// a record that [`held`] counts, and stop the ledger.
pub trait Mark: Encode + Decode {
    const MARK: u8 = 0;
}
impl Mark for Hash32 {}
impl Mark for u64 {}
impl Mark for Stop {}
/// A record from its bytes, as the ledger or a proof about it shows them.
pub fn decode<T: Mark>(bytes: &[u8]) -> Result<T> {
    match bytes.split_first() {
        Some((m, rest)) if *m == T::MARK => Ok(T::from_bytes(rest)?),
        _ => Err(CoreError::Invalid("selfname record").into()),
    }
}
pub(crate) fn read<T: Mark>(r: &impl Records, k: &Hash32) -> Result<Option<T>> {
    r.get(k).map(|b| decode(&b)).transpose()
}
pub(crate) fn write<T: Mark>(r: &mut impl RecordsMut, k: Hash32, v: &T) -> Result<()> {
    let mut o = vec![T::MARK];
    v.encode(&mut o);
    r.put(k, o)
}

type Read<T> = core::result::Result<T, CoreError>;

pub(crate) fn key(what: &str, parts: &[&[u8]]) -> Hash32 {
    Hash32(tagged_hash(&["selfname/key/", what].concat(), parts))
}
/// The bond's [`Bond`].
pub fn bond_key(bond: &Digest) -> Hash32 {
    key("bond", &[bond])
}
/// The note's [`Issued`]. It never changes while it exists, so it can be
/// proven to offline phones.
pub fn note_key(note: &Digest) -> Hash32 {
    key("note", &[note])
}
/// The note's [`Open`].
pub fn open_key(note: &Digest) -> Hash32 {
    key("open", &[note])
}
/// The `n`-th cut bond, from 0, as a [`Cut`]. Kept for good; phones carry
/// the secrets.
pub fn cut_key(n: u64) -> Hash32 {
    key("cut", &[&n.to_le_bytes()])
}
/// The one [`Stop`]; none while notes can be armed.
pub fn stop_key() -> Hash32 {
    key("stop", &[])
}
/// The one [`Meta`].
pub fn meta_key() -> Hash32 {
    key("meta", &[])
}
pub(crate) fn root_key(root: &Digest) -> Hash32 {
    key("root", &[root])
}
pub(crate) fn root_number(n: u64) -> Hash32 {
    key("root-number", &[&n.to_le_bytes()])
}
/// `R` or refund owner of a note on record.
pub(crate) fn used_key(d: &Digest) -> Hash32 {
    key("used", &[d])
}
pub(crate) fn free_key(n: u64) -> Hash32 {
    key("free", &[&n.to_le_bytes()])
}
pub(crate) fn first_claim(note: &Digest) -> Hash32 {
    key("first-claim", &[note])
}
/// The challenge of claim `n`, and the mark of a challenge that was used.
pub(crate) fn claim_number(note: &Digest, n: u32) -> Hash32 {
    key("claim", &[note, &n.to_le_bytes()])
}
pub(crate) fn claim_mark(note: &Digest, c: u128) -> Hash32 {
    key("claimed", &[note, &c.to_le_bytes()])
}
pub(crate) fn harmed_key(bond: &Digest, n: u32) -> Hash32 {
    key("harmed", &[bond, &n.to_le_bytes()])
}
/// The minute whose list is worked on.
pub(crate) fn minute_key() -> Hash32 {
    key("minute", &[])
}
/// Which old tags are deleted next: epoch and part.
pub(crate) fn sweep_key() -> Hash32 {
    key("sweep", &[])
}
/// A key that sorts after others with the same `list`.
fn listed(list: &Hash32, rest: &[u8; 24]) -> Hash32 {
    let mut k = [0; 32];
    let (a, b) = k.split_at_mut(8);
    a.copy_from_slice(&list.0[..8]);
    b.copy_from_slice(rest);
    Hash32(k)
}
pub(crate) fn same_list(a: &Hash32, b: &Hash32) -> bool {
    a.0[..8] == b.0[..8]
}
fn tag_list(epoch: u32, part: u8) -> Hash32 {
    key("tags", &[&epoch.to_le_bytes(), &[part]])
}
/// Start of the tags of an epoch whose first byte is `part`.
pub(crate) fn tags_from(epoch: u32, part: u8) -> Hash32 {
    listed(&tag_list(epoch, part), &[0; 24])
}
pub(crate) fn tag_key(epoch: u32, tag: &Digest) -> Hash32 {
    let mut rest = [0; 24];
    rest.copy_from_slice(&tag[..24]);
    listed(&tag_list(epoch, tag[0]), &rest)
}

/// Work that is due at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Due {
    /// A bond that left or was cut is taken out of the tree.
    Leave = 0,
    /// A bond is old enough for the tree.
    Mature = 1,
    /// The first claim of a note is paid.
    Pay = 2,
    /// The claim time of a note is over.
    Close = 3,
    /// Harmed claimants of a cut bond.
    Harmed = 4,
}
impl Due {
    fn from_u8(n: u8) -> Option<Self> {
        [
            Self::Leave,
            Self::Mature,
            Self::Pay,
            Self::Close,
            Self::Harmed,
        ]
        .into_iter()
        .find(|d| *d as u8 == n)
    }
}
pub(crate) const MINUTE_MS: u64 = 60_000;
fn due_list(minute: u64) -> Hash32 {
    key("due", &[&minute.to_le_bytes()])
}
/// Sorted by time, then kind. The value is the id.
pub(crate) fn due_key(at_ms: u64, due: Due, id: &Digest) -> Hash32 {
    let mut rest = [0; 24];
    let within = (at_ms % MINUTE_MS) as u16;
    rest[..2].copy_from_slice(&within.to_be_bytes());
    rest[2] = due as u8;
    rest[3..].copy_from_slice(&id[..21]);
    listed(&due_list(at_ms / MINUTE_MS), &rest)
}
/// The earliest work of a minute: its key, time, kind and id.
pub(crate) fn first_due(
    r: &impl Records,
    minute: u64,
) -> Result<Option<(Hash32, u64, Due, Digest)>> {
    let from = listed(&due_list(minute), &[0; 24]);
    let Some((k, id)) = r.next(&from).filter(|(k, _)| same_list(k, &from)) else {
        return Ok(None);
    };
    let within = u16::from_be_bytes([k.0[8], k.0[9]]);
    let due = Due::from_u8(k.0[10]).ok_or(Error::Storage)?;
    let id = decode::<Hash32>(&id)?.0;
    let at = minute * MINUTE_MS + u64::from(within);
    Ok(Some((k, at, due, id)))
}

macro_rules! plain {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident: $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Default, PartialEq, Eq)]
        pub struct $name { $($(#[$fm])* pub $f: $t),* }
        impl Mark for $name {}
        impl Encode for $name {
            fn encode(&self, o: &mut Vec<u8>) { $(self.$f.encode(o);)* }
        }
        impl Decode for $name {
            const MAX_BYTES: usize = 0 $(+ <$t as Decode>::MAX_BYTES)*;
            fn decode(r: &mut Reader<'_>) -> Read<Self> {
                Ok(Self { $($f: Decode::decode(r)?),* })
            }
        }
    };
}
plain!(
    /// Counters.
    Meta {
        /// Places of the tree ever used.
        places: u64,
        /// Of those, given back and waiting for another bond.
        free: u64,
        /// Bonds that have a place or wait for one.
        seats: u64,
        /// Bond roots recorded so far, and the oldest still on record.
        roots: u64,
        oldest_root: u64,
        /// Bonds ever cut, see [`cut_key`].
        cuts: u64,
    }
);
plain!(
    /// A cut bond. The secret is public from then on.
    Cut { at_ms: u64, bond: Hash32, s: Hash32 }
);
plain!(
    /// A bond root. Until `replaced_ms` plus [`crate::rules::ROOT_LIFE_MS`]
    /// a note may be armed under it.
    RootRecord { number: u64, replaced_ms: u64 }
);
/// [`RootRecord::replaced_ms`] of the newest root.
pub(crate) const NEWEST: u64 = u64::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bond {
    pub owner: OwnerCommit,
    /// Zero once it was cut; what is left is in the flag.
    pub amount: u64,
    pub mature_ms: u64,
    pub position: Option<u64>,
    /// Asked to leave: withdrawal is possible after this. `u64::MAX` until
    /// the bond is out of the tree.
    pub leaving_ms: Option<u64>,
    /// Counts towards the tree's places: waiting for one or on one.
    pub(crate) seated: bool,
    pub flag: Option<Flag>,
}
/// State of a bond whose secret became known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    /// Money still here for harmed claimants.
    pub pool: u64,
    /// How many there are, the one that proved the copy first.
    pub harmed: u32,
    /// What all but the first ask for together.
    pub asked: u64,
    /// While paying: [`crate::rules::later_share`], and who is next.
    pub(crate) paying: Option<(u64, u32)>,
    pub closed: bool,
    /// Somebody else was shown under the emergency lock. What is left stays
    /// here for the release that ends the lock to decide.
    pub doubt: bool,
}
/// The note itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issued {
    pub record: NoteRecord,
    pub issued_ms: u64,
}
/// What changes about a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    /// Money still here: for the first claim, or for the refund.
    pub value: u64,
    pub claims: u32,
    /// Two receivers were shown under the emergency lock, and none before.
    /// The value stays here for the release that ends the lock to decide.
    pub doubt: bool,
    /// While cleaning up: claims whose records are gone.
    pub(crate) cleaned: u32,
}
/// A payment waiting for a pool address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Payout {
    pub into: Digest,
    pub amount: u64,
    pub blinding: [u8; 24],
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FirstClaim {
    /// Shown under the emergency lock.
    pub late: bool,
    pub c: u128,
    pub payout: Payout,
    /// The revealed values alone; that is all extraction needs.
    pub revealed: Vec<Digest>,
}

impl Mark for Bond {
    const MARK: u8 = 1;
}
impl Mark for Open {
    const MARK: u8 = 2;
}
impl Mark for Issued {}
impl Mark for Payout {}
impl Mark for FirstClaim {}
impl Encode for Bond {
    fn encode(&self, o: &mut Vec<u8>) {
        self.owner.encode(o);
        self.amount.encode(o);
        self.mature_ms.encode(o);
        put_option(o, &self.position);
        put_option(o, &self.leaving_ms);
        o.push(u8::from(self.seated));
        put_option(o, &self.flag);
    }
}
impl Decode for Bond {
    const MAX_BYTES: usize = 128 + Flag::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            owner: Decode::decode(r)?,
            amount: r.u64()?,
            mature_ms: r.u64()?,
            position: r.option()?,
            leaving_ms: r.option()?,
            seated: r.bool()?,
            flag: r.option()?,
        })
    }
}
impl Encode for Flag {
    fn encode(&self, o: &mut Vec<u8>) {
        self.pool.encode(o);
        self.harmed.encode(o);
        self.asked.encode(o);
        put_option(o, &self.paying.map(|p| p.0));
        self.paying.map_or(0, |p| p.1).encode(o);
        o.push(u8::from(self.closed));
        o.push(u8::from(self.doubt));
    }
}
impl Decode for Flag {
    const MAX_BYTES: usize = 8 + 4 + 8 + 9 + 4 + 2;
    fn decode(r: &mut Reader<'_>) -> Read<Self> {
        let (pool, harmed, asked, share) = (r.u64()?, r.u32()?, r.u64()?, r.option::<u64>()?);
        let next = r.u32()?;
        Ok(Self {
            pool,
            harmed,
            asked,
            paying: share.map(|s| (s, next)),
            closed: r.bool()?,
            doubt: r.bool()?,
        })
    }
}
impl Encode for Issued {
    fn encode(&self, o: &mut Vec<u8>) {
        self.record.encode(o);
        self.issued_ms.encode(o);
    }
}
impl Decode for Issued {
    const MAX_BYTES: usize = NoteRecord::MAX_BYTES + 8;
    fn decode(r: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            record: Decode::decode(r)?,
            issued_ms: r.u64()?,
        })
    }
}
impl Encode for Open {
    fn encode(&self, o: &mut Vec<u8>) {
        self.value.encode(o);
        self.claims.encode(o);
        o.push(u8::from(self.doubt));
        self.cleaned.encode(o);
    }
}
impl Decode for Open {
    const MAX_BYTES: usize = 8 + 4 + 1 + 4;
    fn decode(r: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            value: r.u64()?,
            claims: r.u32()?,
            doubt: r.bool()?,
            cleaned: r.u32()?,
        })
    }
}
impl Encode for Payout {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.into);
        self.amount.encode(o);
        o.extend_from_slice(&self.blinding);
    }
}
impl Decode for Payout {
    const MAX_BYTES: usize = 32 + 8 + 24;
    fn decode(r: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            into: r.array()?,
            amount: r.u64()?,
            blinding: r.array()?,
        })
    }
}
impl Encode for FirstClaim {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(u8::from(self.late));
        o.extend_from_slice(&self.c.to_le_bytes());
        self.payout.encode(o);
        put_length(o, self.revealed.len());
        self.revealed.iter().for_each(|x| o.extend_from_slice(x));
    }
}
impl Decode for FirstClaim {
    const MAX_BYTES: usize = 1 + 16 + Payout::MAX_BYTES + 4 + 32 * PAIRS;
    fn decode(r: &mut Reader<'_>) -> Read<Self> {
        let late = r.bool()?;
        let (c, payout) = (u128::from_le_bytes(r.array()?), Decode::decode(r)?);
        let mut revealed = Vec::with_capacity(PAIRS);
        for _ in 0..r.length(PAIRS, "claim")? {
            revealed.push(r.array()?);
        }
        Ok(Self {
            late,
            c,
            payout,
            revealed,
        })
    }
}

/// All money according to the records. Must equal the module's bucket.
pub fn held<'a>(records: impl Iterator<Item = &'a [u8]>) -> Result<u128> {
    let mut total = 0u128;
    for b in records {
        match b.first() {
            Some(&Bond::MARK) => {
                let b: Bond = decode(b)?;
                total += u128::from(b.amount) + b.flag.map_or(0, |f| u128::from(f.pool));
            }
            Some(&Open::MARK) => total += u128::from(decode::<Open>(b)?.value),
            _ => {}
        }
    }
    Ok(total)
}
