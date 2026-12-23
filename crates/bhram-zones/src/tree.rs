//! The coins of a zone in one hash tree, whole or cut down to the parts
//! one step touches.
//!
//! The main network keeps only the root. A step brings the opened parts
//! of the tree with it; every member checks that they hash to the root it
//! knows, changes them himself and gets the next root. What was not
//! opened is a bare hash ([`Link::Cut`]): touching it is an error, never
//! a guess.
//!
//! One form for one set of notes: a branch with nothing but one single
//! note under it does not exist, the note moves up. So whoever replays
//! all steps gets the same root as a member who saw only opened parts.
use bhram_core::error::Result as CoreResult;
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, Hash32, Note, NoteId, Reader};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeError {
    /// No such note.
    Unknown,
    /// This number is taken already.
    Taken,
    /// The step did not open the part it needs.
    NotOpened,
}

#[derive(Debug, Clone)]
enum Link {
    Empty,
    Note(Arc<Note>, Hash32),
    /// Something is here and was not opened.
    Cut(Hash32),
    Branch(Arc<(Link, Link)>, Hash32),
}

/// See the module text. Copying one is free.
#[derive(Debug, Clone)]
pub struct Tree(Link);

const DEPTH: usize = 256;

fn bit(id: &NoteId, depth: usize) -> bool {
    id.0.get(depth / 8)
        .is_some_and(|b| (b >> (7 - depth % 8)) & 1 == 1)
}

impl Link {
    fn note(n: Arc<Note>) -> Self {
        let h = Hash32(tagged_hash("zone-leaf", &[&n.to_bytes()]));
        Link::Note(n, h)
    }
    fn branch(l: Link, r: Link) -> Self {
        let h = Hash32(tagged_hash("zone-branch", &[&l.hash().0, &r.hash().0]));
        Link::Branch(Arc::new((l, r)), h)
    }
    fn hash(&self) -> Hash32 {
        match self {
            Link::Empty => Hash32::default(),
            Link::Note(_, h) | Link::Cut(h) | Link::Branch(_, h) => *h,
        }
    }
    /// Two notes under one place, going down until they part.
    fn part(depth: usize, a: Link, b: Link, ia: &NoteId, ib: &NoteId) -> Result<Link, TreeError> {
        if depth >= DEPTH {
            return Err(TreeError::Taken);
        }
        Ok(match (bit(ia, depth), bit(ib, depth)) {
            (false, true) => Link::branch(a, b),
            (true, false) => Link::branch(b, a),
            (false, false) => Link::branch(Self::part(depth + 1, a, b, ia, ib)?, Link::Empty),
            (true, true) => Link::branch(Link::Empty, Self::part(depth + 1, a, b, ia, ib)?),
        })
    }
    fn insert(&self, depth: usize, new: Arc<Note>) -> Result<Link, TreeError> {
        match self {
            Link::Empty => Ok(Link::note(new)),
            Link::Cut(_) => Err(TreeError::NotOpened),
            Link::Note(old, _) => {
                if old.id == new.id {
                    return Err(TreeError::Taken);
                }
                let (io, inew) = (old.id, new.id);
                Self::part(depth, self.clone(), Link::note(new), &io, &inew)
            }
            Link::Branch(b, _) => Ok(if bit(&new.id, depth) {
                Link::branch(b.0.clone(), b.1.insert(depth + 1, new)?)
            } else {
                Link::branch(b.0.insert(depth + 1, new)?, b.1.clone())
            }),
        }
    }
    fn remove(&self, depth: usize, id: &NoteId) -> Result<(Link, Arc<Note>), TreeError> {
        match self {
            Link::Empty => Err(TreeError::Unknown),
            Link::Cut(_) => Err(TreeError::NotOpened),
            Link::Note(n, _) if n.id == *id => Ok((Link::Empty, n.clone())),
            Link::Note(..) => Err(TreeError::Unknown),
            Link::Branch(b, _) => {
                let (l, r, gone) = if bit(id, depth) {
                    let (r, gone) = b.1.remove(depth + 1, id)?;
                    (b.0.clone(), r, gone)
                } else {
                    let (l, gone) = b.0.remove(depth + 1, id)?;
                    (l, b.1.clone(), gone)
                };
                let link = match (&l, &r) {
                    (Link::Empty, Link::Empty) => Link::Empty,
                    (Link::Empty, Link::Note(..)) => r,
                    (Link::Note(..), Link::Empty) => l,
                    // A note would have to move up, a branch not: he who
                    // cut it must say which it is.
                    (Link::Empty, Link::Cut(_)) | (Link::Cut(_), Link::Empty) => {
                        return Err(TreeError::NotOpened)
                    }
                    _ => Link::branch(l, r),
                };
                Ok((link, gone))
            }
        }
    }
    fn find(&self, depth: usize, id: &NoteId) -> Result<Option<&Arc<Note>>, TreeError> {
        match self {
            Link::Empty => Ok(None),
            Link::Cut(_) => Err(TreeError::NotOpened),
            Link::Note(n, _) => Ok((n.id == *id).then_some(n)),
            Link::Branch(b, _) => {
                let side = if bit(id, depth) { &b.1 } else { &b.0 };
                side.find(depth + 1, id)
            }
        }
    }
    fn each<'a>(&'a self, out: &mut Vec<&'a Note>) {
        match self {
            Link::Note(n, _) => out.push(n),
            Link::Branch(b, _) => {
                b.0.each(out);
                b.1.each(out);
            }
            Link::Empty | Link::Cut(_) => {}
        }
    }
    /// Is everything here among `keys`, so that it may all go? Stops at
    /// the first note that is not.
    fn may_vanish(&self, keys: &BTreeSet<NoteId>) -> bool {
        match self {
            Link::Empty => true,
            Link::Note(n, _) => keys.contains(&n.id),
            Link::Cut(_) => false,
            Link::Branch(b, _) => b.0.may_vanish(keys) && b.1.may_vanish(keys),
        }
    }
    fn close(&self) -> Link {
        match self {
            Link::Empty => Link::Empty,
            other => Link::Cut(other.hash()),
        }
    }
    /// Show what kind of thing is here, not what is below.
    fn peek(&self) -> Link {
        match self {
            Link::Branch(b, h) => Link::Branch(Arc::new((b.0.close(), b.1.close())), *h),
            other => other.clone(),
        }
    }
    fn open(&self, depth: usize, keys: &BTreeSet<NoteId>, here: &[NoteId]) -> Link {
        let Link::Branch(b, h) = self else {
            return self.clone();
        };
        // `here` is sorted, so the zeros of this bit come first.
        let (l, r) = here.split_at(here.partition_point(|k| !bit(k, depth)));
        let side = |mine: &Link, keys_here: &[NoteId], other: &Link, other_keys: &[NoteId]| {
            if !keys_here.is_empty() {
                mine.open(depth + 1, keys, keys_here)
            } else if !other_keys.is_empty() && other.may_vanish(keys) {
                mine.peek()
            } else {
                mine.close()
            }
        };
        let left = side(&b.0, l, &b.1, r);
        let right = side(&b.1, r, &b.0, l);
        Link::Branch(Arc::new((left, right)), *h)
    }
    fn read(r: &mut Reader<'_>, depth: usize) -> CoreResult<Link> {
        Ok(match r.u8()? {
            0 => Link::Empty,
            1 => Link::note(Arc::new(Decode::decode(r)?)),
            2 => {
                let h = Hash32::decode(r)?;
                // Nothing is `Empty`, never a cut.
                if h == Hash32::default() {
                    return Err(CoreError::Invalid("cut of nothing"));
                }
                Link::Cut(h)
            }
            3 if depth < DEPTH => {
                let left = Self::read(r, depth + 1)?;
                Link::branch(left, Self::read(r, depth + 1)?)
            }
            _ => return Err(CoreError::Invalid("zone tree")),
        })
    }
}

impl Tree {
    pub fn new() -> Self {
        Tree(Link::Empty)
    }
    /// All zeros for an empty zone.
    pub fn root(&self) -> Hash32 {
        self.0.hash()
    }
    pub fn is_empty(&self) -> bool {
        matches!(self.0, Link::Empty)
    }
    pub fn insert(&mut self, n: Note) -> Result<(), TreeError> {
        self.0 = self.0.insert(0, Arc::new(n))?;
        Ok(())
    }
    pub fn remove(&mut self, id: &NoteId) -> Result<Note, TreeError> {
        let (link, n) = self.0.remove(0, id)?;
        self.0 = link;
        Ok(Arc::unwrap_or_clone(n))
    }
    pub fn get(&self, id: &NoteId) -> Result<Option<&Note>, TreeError> {
        Ok(self.0.find(0, id)?.map(AsRef::as_ref))
    }
    /// Every note that is not cut away. Linear.
    pub fn notes(&self) -> Vec<&Note> {
        let mut out = Vec::new();
        self.0.each(&mut out);
        out
    }
    /// The same tree with only the places of `keys` opened: enough to
    /// look for each, to take it out, or to put it in.
    pub fn opened(&self, keys: &BTreeSet<NoteId>) -> Tree {
        if keys.is_empty() {
            return Tree(self.0.close());
        }
        let list: Vec<NoteId> = keys.iter().copied().collect();
        Tree(self.0.open(0, keys, &list))
    }
}
impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}
impl Encode for Tree {
    fn encode(&self, o: &mut Vec<u8>) {
        fn put(l: &Link, o: &mut Vec<u8>) {
            match l {
                Link::Empty => o.push(0),
                Link::Note(n, _) => {
                    o.push(1);
                    n.encode(o);
                }
                Link::Cut(h) => {
                    o.push(2);
                    h.encode(o);
                }
                Link::Branch(b, _) => {
                    o.push(3);
                    put(&b.0, o);
                    put(&b.1, o);
                }
            }
        }
        put(&self.0, o);
    }
}
impl Decode for Tree {
    const MAX_BYTES: usize = bhram_core::params::MAX_MODULE_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        Link::read(r, 0).map(Tree)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_core::{Amount, OwnerCommit};

    fn note(i: u64) -> Note {
        // Few different first bytes, so that long shared beginnings occur.
        let mut id = tagged_hash("test", &[&i.to_le_bytes()]);
        id[0] &= 3;
        id[1] = 0;
        Note {
            id: NoteId(id),
            value: Amount::from_micro(i + 1).unwrap(),
            owner: OwnerCommit([7; 32]),
            lock: None,
        }
    }
    fn tree(of: impl Iterator<Item = u64>) -> Tree {
        let mut t = Tree::new();
        for i in of {
            t.insert(note(i)).unwrap();
        }
        t
    }

    #[test]
    fn one_set_of_notes_has_one_root() {
        let up = tree(0..200);
        let down = tree((0..200).rev());
        assert_eq!(up.root(), down.root());
        let mut more = tree(0..300);
        for i in 200..300 {
            assert_eq!(more.remove(&note(i).id).unwrap(), note(i));
        }
        assert_eq!(more.root(), up.root());
        for i in 0..200 {
            more.remove(&note(i).id).unwrap();
        }
        assert!(more.is_empty());
        assert_eq!(more.root(), Hash32::default());
        assert_eq!(more.remove(&note(1).id), Err(TreeError::Unknown));
        assert_eq!(up.clone().insert(note(5)), Err(TreeError::Taken));
    }

    /// Every step on the opened part gives the root of the whole.
    #[test]
    fn a_cut_tree_answers_like_the_whole() {
        for size in [0u64, 1, 2, 3, 5, 17, 120] {
            for first in 0..size.min(9) {
                let whole = tree(0..size);
                let out: Vec<u64> = (first..size).step_by(3).collect();
                let new: Vec<u64> = (1_000..1_004).collect();
                let keys = out.iter().chain(&new).map(|i| note(*i).id).collect();
                let bytes = whole.opened(&keys).to_bytes();
                let mut part = Tree::from_bytes(&bytes).unwrap();
                assert_eq!(part.root(), whole.root());
                let mut whole = whole;
                for t in [&mut part, &mut whole] {
                    // In and out again must also work.
                    for i in &new {
                        assert_eq!(t.get(&note(*i).id), Ok(None));
                        t.insert(note(*i)).unwrap();
                        t.remove(&note(*i).id).unwrap();
                    }
                    for i in &out {
                        t.remove(&note(*i).id).unwrap();
                    }
                    for i in &new {
                        t.insert(note(*i)).unwrap();
                    }
                }
                assert_eq!(part.root(), whole.root(), "{size} {first}");
            }
        }
    }

    #[test]
    fn what_was_not_opened_cannot_be_touched() {
        let whole = tree(0..100);
        let keys = BTreeSet::from([note(3).id]);
        let mut part = whole.opened(&keys);
        assert!(part.get(&note(3).id).unwrap().is_some());
        let shut = (0..100)
            .filter(|i| part.get(&note(*i).id) == Err(TreeError::NotOpened))
            .count();
        assert!(shut > 90, "{shut}");
        let other = (0..100).find(|i| part.get(&note(*i).id).is_err());
        let other = note(other.unwrap()).id;
        assert_eq!(part.remove(&other), Err(TreeError::NotOpened));
        assert_eq!(Tree::from_bytes(&[2; 33]).unwrap().root(), Hash32([2; 32]));
        let mut nothing = vec![2];
        nothing.extend([0; 32]);
        assert!(Tree::from_bytes(&nothing).is_err());
        // Deeper than any two numbers can agree.
        assert!(Tree::from_bytes(&[3; 5_000]).is_err());
    }
}
