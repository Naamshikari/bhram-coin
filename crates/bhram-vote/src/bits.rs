//! What a member has not echoed in a stream: one bit for each place.
//! Place = number of the payment in its stream, from 0, whatever packet
//! it came in. So a place is never empty.

use crate::map::{Map, MapKey, MapProof};
use alloc::{boxed::Box, collections::BTreeMap, sync::Arc, vec::Vec};
use bhram_core::{CoreError, Decode, Encode, Hash32, Reader};

/// Places in one chunk, the piece that is shown to others.
const CHUNK: u32 = 2_048;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct ChunkKey(u32);
impl MapKey for ChunkKey {
    fn bits(&self) -> [u8; 32] {
        // Turned round, so that the first chunks do not share a long way.
        let mut k = [0; 32];
        for (to, from) in k.iter_mut().zip(self.0.reverse_bits().to_be_bytes()) {
            *to = from;
        }
        k
    }
}
/// 2,048 bits.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Chunk([u8; 256]);
impl Chunk {
    const EMPTY: Self = Self([0; 256]);
    fn at(place: u32) -> (usize, u8) {
        let at = place % CHUNK;
        (
            usize::try_from(at / 8).unwrap_or(usize::MAX),
            1u8.checked_shl(at % 8).unwrap_or(0),
        )
    }
    pub(crate) fn has(&self, place: u32) -> bool {
        let (at, mask) = Self::at(place);
        self.0.get(at).is_some_and(|b| b & mask != 0)
    }
    fn set(&mut self, place: u32, on: bool) {
        let (at, mask) = Self::at(place);
        if let Some(b) = self.0.get_mut(at) {
            *b = if on { *b | mask } else { *b & !mask };
        }
    }
}
impl Encode for Chunk {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}
impl Decode for Chunk {
    const MAX_BYTES: usize = 256;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        r.array().map(Self)
    }
}

/// So many ones from this place on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Run {
    pub from: u32,
    pub ones: u32,
}
impl Encode for Run {
    fn encode(&self, out: &mut Vec<u8>) {
        self.from.encode(out);
        self.ones.encode(out);
    }
}
impl Decode for Run {
    const MAX_BYTES: usize = 8;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            from: r.u32()?,
            ones: r.u32()?,
        })
    }
}
/// Bits as they travel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Piece {
    Run(Run),
    /// A whole chunk, where many runs would be longer.
    Raw {
        chunk: u32,
        bits: Box<Chunk>,
    },
}
/// More runs than this in one chunk are longer than the chunk itself.
const MANY: usize = 29;
impl Encode for Piece {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Run(r) => {
                out.push(0);
                r.encode(out);
            }
            Self::Raw { chunk, bits } => {
                out.push(1);
                chunk.encode(out);
                bits.encode(out);
            }
        }
    }
}
impl Decode for Piece {
    const MAX_BYTES: usize = 261;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        match r.u8()? {
            0 => Decode::decode(r).map(Self::Run),
            1 => Ok(Self::Raw {
                chunk: r.u32()?,
                bits: Box::new(Decode::decode(r)?),
            }),
            _ => Err(CoreError::Invalid("bits")),
        }
    }
}
/// Ones at these places, in ascending order.
fn pieces(places: &[u32]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for one in places.chunk_by(|a, b| a / CHUNK == b / CHUNK) {
        let mut short = runs(one.iter().copied());
        if short.len() > MANY {
            let mut bits = Chunk::EMPTY;
            for p in one {
                bits.set(*p, true);
            }
            let chunk = one.first().map_or(0, |p| p / CHUNK);
            let bits = Box::new(bits);
            out.push(Piece::Raw { chunk, bits });
            continue;
        }
        // A run may go on over the border of two chunks.
        if let (Some(Piece::Run(last)), Some(first)) = (out.last_mut(), short.first().copied()) {
            if last.from.checked_add(last.ones) == Some(first.from) {
                last.ones = last.ones.saturating_add(first.ones);
                short.remove(0);
            }
        }
        out.extend(short.into_iter().map(Piece::Run));
    }
    out
}
fn runs(places: impl IntoIterator<Item = u32>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for from in places {
        match out.last_mut() {
            Some(r) if r.from.checked_add(r.ones) == Some(from) => {
                r.ones = r.ones.saturating_add(1)
            }
            _ => out.push(Run { from, ones: 1 }),
        }
    }
    out
}

/// 1: not echoed. Copies share what did not change.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Bits(Map<ChunkKey, Chunk, true>);

impl Bits {
    pub fn root(&self) -> Hash32 {
        self.0.root()
    }
    pub fn has(&self, place: u32) -> bool {
        self.0
            .get(&ChunkKey(place / CHUNK))
            .is_some_and(|c| c.has(place))
    }
    /// Changes all these places; each chunk is hashed once.
    pub(crate) fn set(&mut self, places: impl IntoIterator<Item = u32>, on: impl Fn(bool) -> bool) {
        let mut new: BTreeMap<u32, Chunk> = BTreeMap::new();
        for p in places {
            let n = p / CHUNK;
            let c = new
                .entry(n)
                .or_insert_with(|| self.0.get(&ChunkKey(n)).cloned().unwrap_or(Chunk::EMPTY));
            c.set(p, on(c.has(p)));
        }
        for (n, c) in new {
            if c == Chunk::EMPTY {
                self.0.remove(&ChunkKey(n));
            } else {
                self.0.insert(ChunkKey(n), c);
            }
        }
    }
    /// All ones, in order.
    fn ones(&self) -> Vec<u32> {
        self.changed(&Self::default())
    }
    /// Places where the two differ, in order.
    pub(crate) fn changed(&self, old: &Self) -> Vec<u32> {
        let mut chunks: Vec<u32> = self.0.iter().map(|(k, _)| k.0).collect();
        chunks.extend(old.0.iter().map(|(k, _)| k.0));
        chunks.sort_unstable();
        chunks.dedup();
        let mut out = Vec::new();
        for n in chunks {
            let of = |b: &Self| b.0.get(&ChunkKey(n)).cloned().unwrap_or(Chunk::EMPTY);
            let (a, b) = (of(self), of(old));
            if a == b {
                continue;
            }
            let first = n.saturating_mul(CHUNK);
            let end = first.saturating_add(CHUNK);
            out.extend((first..end).filter(|p| a.has(*p) != b.has(*p)));
        }
        out
    }
    /// How many ones.
    pub fn count(&self) -> usize {
        let ones = |c: &Chunk| c.0.iter().map(|b| b.count_ones() as usize).sum::<usize>();
        self.0.iter().map(|(_, c)| ones(c)).sum()
    }
    pub fn runs(&self) -> Vec<Run> {
        runs(self.ones())
    }
    pub fn pieces(&self) -> Vec<Piece> {
        pieces(&self.ones())
    }
    /// Turns over the places of these pieces. They have to be in order,
    /// below `end`, and at most `most` places.
    pub(crate) fn turn(&self, pieces: &[Piece], end: u32, most: usize) -> bhram_core::Result<Self> {
        const BAD: CoreError = CoreError::Invalid("bits");
        let mut next = 0u32;
        let mut places: Vec<u32> = Vec::new();
        for p in pieces {
            let (from, stop) = match p {
                Piece::Run(r) => (r.from, r.from.checked_add(r.ones).ok_or(BAD)?),
                Piece::Raw { chunk, .. } => {
                    let from = chunk.checked_mul(CHUNK).ok_or(BAD)?;
                    (from, from.checked_add(CHUNK).ok_or(BAD)?)
                }
            };
            let long = usize::try_from(stop.saturating_sub(from)).unwrap_or(usize::MAX);
            let fits = match p {
                Piece::Run(_) => places.len().saturating_add(long) <= most && stop <= end,
                Piece::Raw { .. } => true,
            };
            if from < next || long == 0 || !fits {
                return Err(BAD);
            }
            next = stop;
            match p {
                Piece::Run(_) => places.extend(from..stop),
                Piece::Raw { bits, .. } => places.extend((from..stop).filter(|p| bits.has(*p))),
            }
            if places.len() > most || places.last().is_some_and(|p| *p >= end) {
                return Err(BAD);
            }
        }
        let mut new = self.clone();
        new.set(places, |was| !was);
        Ok(new)
    }
    pub(crate) fn show(&self, place: u32) -> Shown {
        let key = ChunkKey(place / CHUNK);
        Shown {
            chunk: self.0.get(&key).cloned(),
            path: self.0.prove(&key),
        }
    }
}

/// The same as a plain list, as votes keep them: 4 bytes for each one,
/// where [`Bits`] can take hundreds.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Left {
    root: Hash32,
    /// Ascending.
    ones: Arc<Vec<u32>>,
}
impl Default for Left {
    fn default() -> Self {
        Self::from(&Bits::default())
    }
}
impl From<&Bits> for Left {
    fn from(b: &Bits) -> Self {
        Self {
            root: b.root(),
            ones: Arc::new(b.ones()),
        }
    }
}
impl Left {
    pub fn root(&self) -> Hash32 {
        self.root
    }
    pub fn has(&self, place: u32) -> bool {
        self.ones.binary_search(&place).is_ok()
    }
    pub fn count(&self) -> usize {
        self.ones.len()
    }
    pub(crate) fn bits(&self) -> Bits {
        let mut b = Bits::default();
        b.set(self.ones.iter().copied(), |_| true);
        b
    }
    /// Places where the two differ, in order.
    pub(crate) fn changed(&self, old: &Self) -> Vec<u32> {
        if self.root == old.root {
            return Vec::new();
        }
        let mine = self.ones.iter().filter(|p| !old.has(**p));
        let theirs = old.ones.iter().filter(|p| !self.has(**p));
        let mut out: Vec<u32> = mine.chain(theirs).copied().collect();
        out.sort_unstable();
        out
    }
    pub(crate) fn pieces(&self) -> Vec<Piece> {
        pieces(&self.ones)
    }
    pub(crate) fn pieces_since(&self, old: &Self) -> Vec<Piece> {
        pieces(&self.changed(old))
    }
    /// See [`Bits::turn`].
    pub(crate) fn turn(&self, pieces: &[Piece], end: u32, most: usize) -> bhram_core::Result<Self> {
        if pieces.is_empty() {
            return Ok(self.clone());
        }
        Ok(Self::from(&self.bits().turn(pieces, end, most)?))
    }
}

/// Proof of one bit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Shown {
    /// `None`: all 0.
    chunk: Option<Chunk>,
    path: MapProof,
}
impl Shown {
    pub(crate) fn is_zero(&self, root: &Hash32, place: u32) -> bool {
        let bytes = self.chunk.as_ref().map(Encode::to_bytes);
        self.path
            .verify(root, &ChunkKey(place / CHUNK), bytes.as_deref())
            && !self.chunk.as_ref().is_some_and(|c| c.has(place))
    }
}
impl Encode for Shown {
    fn encode(&self, out: &mut Vec<u8>) {
        bhram_core::encoding::put_option(out, &self.chunk);
        self.path.encode(out);
    }
}
impl Decode for Shown {
    const MAX_BYTES: usize = 257 + MapProof::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            chunk: r.option()?,
            path: Decode::decode(r)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    proptest! {
        #[test]
        fn like_a_set_of_places(
            a in proptest::collection::btree_set(0u32..9_000, 0..60),
            b in proptest::collection::btree_set(0u32..9_000, 0..60),
        ) {
            let make = |s: &BTreeSet<u32>| {
                let mut b = Bits::default();
                b.set(s.iter().copied(), |_| true);
                b
            };
            let (x, y) = (make(&a), make(&b));
            prop_assert_eq!(x.ones(), a.iter().copied().collect::<Vec<_>>());
            prop_assert_eq!(&Bits::default().turn(&x.pieces(), 9_000, 9_000).unwrap(), &x);
            let (p, q) = (Left::from(&x), Left::from(&y));
            prop_assert_eq!(&p.turn(&q.pieces_since(&p), 9_000, 9_000).unwrap(), &q);
            prop_assert_eq!(q.changed(&p), y.changed(&x));
            prop_assert_eq!((&q.bits(), q.count()), (&y, y.count()));
            for p in (0..9_000).step_by(97).chain(a.iter().copied()) {
                prop_assert_eq!(x.show(p).is_zero(&x.root(), p), !a.contains(&p));
                prop_assert_eq!(x.has(p), a.contains(&p));
            }
        }
    }
    #[test]
    fn bad_pieces_are_refused() {
        let run = |from, ones| Piece::Run(Run { from, ones });
        let raw = |chunk| Piece::Raw {
            chunk,
            bits: Box::new(Chunk([255; 256])),
        };
        let bad: [&[Piece]; 6] = [
            &[run(0, 0)],
            &[run(9, 1), run(2, 1)],
            &[run(0, 3), run(2, 1)],
            &[run(u32::MAX, 1)],
            &[raw(0), run(7, 1)],
            &[raw(u32::MAX)],
        ];
        for p in bad {
            assert!(Bits::default().turn(p, 9_000, 9_000).is_err(), "{p:?}");
        }
        for (end, most, good) in [(100, 49, false), (49, 100, false), (50, 50, true)] {
            assert_eq!(Bits::default().turn(&[run(0, 50)], end, most).is_ok(), good);
        }
        for (end, most, good) in [
            (2_047, 9_000, false),
            (2_048, 2_047, false),
            (2_048, 2_048, true),
        ] {
            assert_eq!(Bits::default().turn(&[raw(0)], end, most).is_ok(), good);
        }
    }
    /// No bit costs more than one run.
    #[test]
    fn every_one_costs_nine_bytes_at_most() {
        for step in [1, 2, 3, 60, 70, 71, 256] {
            let mut b = Bits::default();
            b.set((0..4_096).map(|n| n * step), |_| true);
            let bytes: usize = b.pieces().iter().map(|p| p.to_bytes().len()).sum();
            assert_eq!(b.count(), 4_096);
            assert!(bytes <= 9 * 4_096, "{step}: {bytes}");
            let back = Bits::default().turn(&b.pieces(), 1 << 20, 4_096);
            assert_eq!(back.unwrap(), b);
        }
    }
}
