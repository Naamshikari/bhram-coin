//! Marks by era (E1 to E4 in docs/VOTE-ENGINE.md): what was spent long
//! ago leaves memory, and nothing old becomes valid again.

use crate::codec::Two;
use crate::map::{Map, MapProof};
use crate::types::{Epoch, Era, Mark, NoteKey, Spend, State};
use alloc::vec::Vec;
use bhram_core::encoding::{put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{Decode, Encode, Hash32, Reader};

type Tree = Map<NoteKey, Mark, true>;

/// The marks as one record has them.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Marks {
    pub era: Era,
    /// Of this era, of the one before, and of the one before that. The
    /// third only serves what was begun at the end of an era.
    trees: [Tree; 3],
    /// Over the roots of all closed eras.
    chain: Hash32,
}
/// A mark, and in which era's tree it stands.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Known {
    pub era: Era,
    pub mark: Mark,
}
/// What a mark was before a record changed it. `None`: not known.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Was(pub Option<Known>);
impl Encode for Was {
    fn encode(&self, out: &mut Vec<u8>) {
        put_option(out, &self.0.clone().map(|k| Two(k.era, k.mark)));
    }
}
impl Decode for Was {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let k: Option<Two<Era, Mark>> = r.option()?;
        Ok(Self(k.map(|Two(era, mark)| Known { era, mark })))
    }
}

impl Marks {
    pub fn get(&self, note: &NoteKey) -> Option<Known> {
        self.trees.iter().enumerate().find_map(|(back, t)| {
            let era = self.era.checked_sub(u64::try_from(back).ok()?)?;
            let mark = t.get(note)?.clone();
            Some(Known { era, mark })
        })
    }
    pub fn len(&self) -> usize {
        self.trees
            .iter()
            .fold(0usize, |a, t| a.saturating_add(t.len()))
    }
    pub fn set(&mut self, note: NoteKey, mark: Mark) {
        let [open, ..] = &mut self.trees;
        open.insert(note, mark);
    }
    /// E1: the open tree is closed; every held note goes on into the new
    /// one. Returns the root of the closed era.
    pub fn next_era<'a>(&mut self, held: impl Iterator<Item = &'a NoteKey>) -> Hash32 {
        let carried: Vec<(NoteKey, Mark)> = held
            .filter_map(|n| Some((*n, self.get(n)?.mark)))
            .collect();
        let [open, last, _] = core::mem::take(&mut self.trees);
        let root = open.root();
        self.trees = [Tree::default(), open, last];
        self.chain = chain(&self.chain, &root);
        self.era = self.era.saturating_add(1);
        for (n, m) in carried {
            self.set(n, m);
        }
        root
    }
    pub fn tree(&self, era: Era) -> Option<&Tree> {
        let back = usize::try_from(self.era.checked_sub(era)?).ok()?;
        self.trees.get(back)
    }
    fn roots(&self) -> [Hash32; 2] {
        let [open, last, _] = &self.trees;
        [open.root(), last.root()]
    }
    /// The half of a record's id that speaks for the marks.
    pub fn id(&self) -> Hash32 {
        id(self.era, &self.roots(), &self.chain)
    }
    pub fn all_roots(&self, out: &mut Vec<u8>) {
        self.era.encode(out);
        for t in &self.trees {
            t.root().encode(out);
        }
        self.chain.encode(out);
    }
}
pub(crate) fn chain(before: &Hash32, root: &Hash32) -> Hash32 {
    Hash32(tagged_hash("vote-eras", &[&before.0, &root.0]))
}
fn id(era: Era, [open, last]: &[Hash32; 2], chain: &Hash32) -> Hash32 {
    let era = era.to_le_bytes();
    Hash32(tagged_hash(
        "vote-marks",
        &[&era, &open.0, &last.0, &chain.0],
    ))
}
impl Encode for Marks {
    fn encode(&self, out: &mut Vec<u8>) {
        self.era.encode(out);
        for t in &self.trees {
            t.encode(out);
        }
        self.chain.encode(out);
    }
}
impl Decode for Marks {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            era: r.u64()?,
            trees: [
                Decode::decode(r)?,
                Decode::decode(r)?,
                Decode::decode(r)?,
            ],
            chain: Decode::decode(r)?,
        })
    }
}

/// What a record says about one note (E2), for somebody who has only the
/// record's id.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MarkProof {
    era: Era,
    roots: [Hash32; 2],
    chain: Hash32,
    pub(crate) rest: Hash32,
    open: MapProof,
    last: MapProof,
}
impl MarkProof {
    pub(crate) fn build(marks: &Marks, rest: Hash32, note: &NoteKey) -> Self {
        let [open, last, _] = &marks.trees;
        Self {
            era: marks.era,
            roots: marks.roots(),
            chain: marks.chain,
            rest,
            open: open.prove(note),
            last: last.prove(note),
        }
    }
    /// `mark`: what it says; `None`: it does not know the note. Then the
    /// payment's own claim counts (E4).
    pub fn verify(&self, record: &Hash32, note: &NoteKey, mark: Option<&Mark>) -> bool {
        let bytes = mark.map(Encode::to_bytes);
        let bytes = bytes.as_deref();
        let [open, last] = &self.roots;
        let marks = id(self.era, &self.roots, &self.chain);
        let says = self.open.verify(open, note, bytes) && (mark.is_some() || self.nothing(note))
            || self.open.verify(open, note, None) && self.last.verify(last, note, bytes);
        record_id(&marks, &self.rest) == *record && says
    }
    fn nothing(&self, note: &NoteKey) -> bool {
        let [_, last] = &self.roots;
        self.last.verify(last, note, None)
    }
    /// The era of the record, for E4.
    pub fn era(&self) -> Era {
        self.era
    }
}
impl Encode for MarkProof {
    fn encode(&self, out: &mut Vec<u8>) {
        let [open, last] = &self.roots;
        self.era.encode(out);
        for h in [open, last, &self.chain, &self.rest] {
            h.encode(out);
        }
        self.open.encode(out);
        self.last.encode(out);
    }
}
impl Decode for MarkProof {
    const MAX_BYTES: usize = 136 + 2 * MapProof::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            era: r.u64()?,
            roots: [Decode::decode(r)?, Decode::decode(r)?],
            chain: Decode::decode(r)?,
            rest: Decode::decode(r)?,
            open: Decode::decode(r)?,
            last: Decode::decode(r)?,
        })
    }
}
pub(crate) fn record_id(marks: &Hash32, rest: &Hash32) -> Hash32 {
    Hash32(tagged_hash("vote-record", &[&marks.0, &rest.0]))
}

/// Proof of a claim (E3): a path in each closed era, from the one before
/// `until` downwards. It ends at the era that has the mark, or at the
/// era in which the note was made.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ClaimProof(pub Vec<MapProof>);
impl Encode for ClaimProof {
    fn encode(&self, out: &mut Vec<u8>) {
        put_list(out, &self.0);
    }
}
impl Decode for ClaimProof {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        r.list(usize::MAX, "eras").map(Self)
    }
}
impl ClaimProof {
    /// `roots` of all closed eras; `born`: era in which the note was
    /// made, if the rules know it.
    pub(crate) fn holds(
        &self,
        roots: &[Hash32],
        spend: &Spend,
        until: Era,
        born: Option<Era>,
    ) -> bool {
        // Claims nothing, and counts as version 0 where it matters.
        if until == 0 {
            return self.0.is_empty();
        }
        let nothing = Mark {
            version: spend.version,
            state: State::Nothing,
        };
        let nothing = nothing.to_bytes();
        let mut paths = self.0.iter();
        for era in (born.unwrap_or(0)..until).rev() {
            let root = usize::try_from(era).ok().and_then(|e| roots.get(e));
            let (Some(root), Some(path)) = (root, paths.next()) else {
                return false;
            };
            if path.verify(root, &spend.note, None) {
                continue;
            }
            return path.verify(root, &spend.note, Some(&nothing)) && paths.next().is_none();
        }
        spend.version == 0 && paths.next().is_none()
    }
}

/// Era of a record.
pub(crate) fn era_of(record: Epoch, records: u64) -> Era {
    record.checked_div(records).unwrap_or(0)
}
