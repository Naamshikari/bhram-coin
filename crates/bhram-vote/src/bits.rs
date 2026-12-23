//! What a member has not echoed in a stream: one bit for each place.
//! Place = packet number * 256 + position in the packet.

use crate::map::{Map, MapKey, MapProof};
use crate::vote::MAX_PACKET;
use alloc::{collections::BTreeMap, vec::Vec};
use bhram_core::{CoreError, Decode, Encode, Hash32, Reader};

/// Places in one chunk, the piece that is shown to others.
const CHUNK: u32 = 2_048;

/// Place of a payment in its stream.
pub fn place(number: usize, index: usize) -> Option<u32> {
    let n = number.checked_mul(MAX_PACKET)?.checked_add(index)?;
    u32::try_from(n).ok()
}

/// The other way round: packet number and position.
pub(crate) fn split(place: u32) -> (usize, usize) {
    let p = usize::try_from(place).unwrap_or(usize::MAX);
    (p / MAX_PACKET, p % MAX_PACKET)
}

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
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Chunk([u8; 256]);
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
    pub fn runs(&self) -> Vec<Run> {
        runs(self.ones())
    }
    pub fn runs_since(&self, old: &Self) -> Vec<Run> {
        runs(self.changed(old))
    }
    /// Turns over the places of these runs. They have to be in the one
    /// form [`Bits::runs`] gives, below `end`, and at most `most` places.
    pub(crate) fn turn(&self, runs: &[Run], end: u32, most: usize) -> bhram_core::Result<Self> {
        const BAD: CoreError = CoreError::Invalid("runs");
        let mut next = 0u32;
        let mut sum = 0usize;
        for (i, r) in runs.iter().enumerate() {
            let stop = r.from.checked_add(r.ones).ok_or(BAD)?;
            let apart = i == 0 || r.from > next;
            sum = sum.saturating_add(usize::try_from(r.ones).unwrap_or(usize::MAX));
            if r.ones == 0 || !apart || stop > end || sum > most {
                return Err(BAD);
            }
            next = stop;
        }
        let mut new = self.clone();
        let places = runs
            .iter()
            .flat_map(|r| r.from..r.from.saturating_add(r.ones));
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
            prop_assert_eq!(&Bits::default().turn(&x.runs(), 9_000, 9_000).unwrap(), &x);
            prop_assert_eq!(&x.turn(&y.runs_since(&x), 9_000, 9_000).unwrap(), &y);
            for p in (0..9_000).step_by(97).chain(a.iter().copied()) {
                prop_assert_eq!(x.show(p).is_zero(&x.root(), p), !a.contains(&p));
                prop_assert_eq!(x.has(p), a.contains(&p));
            }
        }
    }
    #[test]
    fn runs_have_one_form() {
        let bad: [&[Run]; 4] = [
            &[Run { from: 0, ones: 0 }],
            &[Run { from: 0, ones: 2 }, Run { from: 2, ones: 1 }],
            &[Run { from: 9, ones: 1 }, Run { from: 2, ones: 1 }],
            &[Run {
                from: u32::MAX,
                ones: 1,
            }],
        ];
        for r in bad {
            assert!(Bits::default().turn(r, 100, 100).is_err());
        }
        let r = [Run { from: 0, ones: 50 }];
        assert!(Bits::default().turn(&r, 100, 49).is_err());
        assert!(Bits::default().turn(&r, 49, 100).is_err());
        assert!(Bits::default().turn(&r, 50, 50).is_ok());
    }
}
