//! A map that is cheap to copy (copies share what did not change) and
//! has a root: one can show what it says about a key, also that it says
//! nothing.
//!
//! It is a binary tree over the bits of the key. A branch with one entry
//! is that entry, an empty branch is 32 zero bytes, so the same entries
//! always give the same tree. A change touches one path only.

use crate::types::{NoteKey, PaymentId};
use alloc::{sync::Arc, vec::Vec};
use bhram_core::encoding::{put_length, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, Hash32, OwnerCommit, Reader};

pub trait MapKey: Copy + PartialEq {
    fn bits(&self) -> [u8; 32];
}
impl MapKey for NoteKey {
    fn bits(&self) -> [u8; 32] {
        self.0 .0
    }
}
impl MapKey for PaymentId {
    fn bits(&self) -> [u8; 32] {
        self.0 .0
    }
}
impl MapKey for OwnerCommit {
    fn bits(&self) -> [u8; 32] {
        self.0
    }
}

const EMPTY: [u8; 32] = [0; 32];
const DEPTH: usize = 256;

fn right(key: &[u8; 32], depth: usize) -> bool {
    let byte = key.get(depth / 8).copied().unwrap_or(0);
    byte.checked_shl((depth % 8) as u32).unwrap_or(0) & 0x80 != 0
}
fn value_hash(bytes: &[u8]) -> [u8; 32] {
    tagged_hash("map-value", &[bytes])
}
fn leaf_hash(key: &[u8; 32], value: &[u8; 32]) -> [u8; 32] {
    tagged_hash("map-leaf", &[key, value])
}
fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    tagged_hash("map-node", &[left, right])
}

type Link<K, V> = Option<Arc<Node<K, V>>>;
#[derive(Clone, PartialEq, Eq, Debug)]
enum Node<K, V> {
    Leaf {
        key: K,
        value: V,
        hash: [u8; 32],
    },
    Fork {
        left: Link<K, V>,
        right: Link<K, V>,
        hash: [u8; 32],
    },
}
fn hash_of<K, V>(link: &Link<K, V>) -> [u8; 32] {
    match link.as_deref() {
        None => EMPTY,
        Some(Node::Leaf { hash, .. } | Node::Fork { hash, .. }) => *hash,
    }
}

/// Without `HASHED` it has no root and costs no hashes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Map<K, V, const HASHED: bool> {
    root: Link<K, V>,
    len: usize,
}
impl<K, V, const HASHED: bool> Default for Map<K, V, HASHED> {
    fn default() -> Self {
        Self { root: None, len: 0 }
    }
}

impl<K: MapKey, V: Clone + Encode, const HASHED: bool> Map<K, V, HASHED> {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn root(&self) -> Hash32 {
        Hash32(hash_of(&self.root))
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        let bits = key.bits();
        let mut link = &self.root;
        for depth in 0..=DEPTH {
            match link.as_deref()? {
                Node::Leaf { key: k, value, .. } => return (k == key).then_some(value),
                Node::Fork { left, right: r, .. } => {
                    link = if right(&bits, depth) { r } else { left };
                }
            }
        }
        None
    }
    pub fn contains(&self, key: &K) -> bool {
        self.get(key).is_some()
    }
    pub fn insert(&mut self, key: K, value: V) {
        if !self.contains(&key) {
            self.len = self.len.saturating_add(1);
        }
        let hash = if HASHED {
            leaf_hash(&key.bits(), &value_hash(&value.to_bytes()))
        } else {
            EMPTY
        };
        let leaf = Arc::new(Node::Leaf { key, value, hash });
        self.root = Some(Self::put(&self.root, 0, &key.bits(), leaf));
    }
    fn fork(left: Link<K, V>, right: Link<K, V>) -> Arc<Node<K, V>> {
        let hash = if HASHED {
            node_hash(&hash_of(&left), &hash_of(&right))
        } else {
            EMPTY
        };
        Arc::new(Node::Fork { left, right, hash })
    }
    fn put(
        link: &Link<K, V>,
        depth: usize,
        bits: &[u8; 32],
        leaf: Arc<Node<K, V>>,
    ) -> Arc<Node<K, V>> {
        let next = depth.saturating_add(1);
        match link {
            None => leaf,
            Some(old) => match &**old {
                Node::Leaf { key, .. } if key.bits() == *bits || depth >= DEPTH => leaf,
                Node::Leaf { key, .. } => {
                    let (a, b) = (right(&key.bits(), depth), right(bits, depth));
                    match (a, b) {
                        (false, true) => Self::fork(Some(old.clone()), Some(leaf)),
                        (true, false) => Self::fork(Some(leaf), Some(old.clone())),
                        (false, false) => Self::fork(Some(Self::put(link, next, bits, leaf)), None),
                        (true, true) => Self::fork(None, Some(Self::put(link, next, bits, leaf))),
                    }
                }
                Node::Fork { left, right: r, .. } => {
                    if right(bits, depth) {
                        Self::fork(left.clone(), Some(Self::put(r, next, bits, leaf)))
                    } else {
                        Self::fork(Some(Self::put(left, next, bits, leaf)), r.clone())
                    }
                }
            },
        }
    }
    pub fn remove(&mut self, key: &K) {
        if self.contains(key) {
            self.len = self.len.saturating_sub(1);
            self.root = Self::cut(&self.root, 0, &key.bits());
        }
    }
    fn cut(link: &Link<K, V>, depth: usize, bits: &[u8; 32]) -> Link<K, V> {
        let Some(Node::Fork { left, right: r, .. }) = link.as_deref() else {
            return None;
        };
        let next = depth.saturating_add(1);
        let (left, r) = if right(bits, depth) {
            (left.clone(), Self::cut(r, next, bits))
        } else {
            (Self::cut(left, next, bits), r.clone())
        };
        match (&left, &r) {
            (None, None) => None,
            (Some(one), None) | (None, Some(one)) if matches!(**one, Node::Leaf { .. }) => {
                Some(one.clone())
            }
            _ => Some(Self::fork(left, r)),
        }
    }
    /// In the order of the keys' bits.
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            todo: self.root.iter().collect(),
        }
    }
    /// What the map says about `key`, for somebody who has the root.
    pub fn prove(&self, key: &K) -> MapProof {
        let bits = key.bits();
        let mut sides = Vec::new();
        let mut link = &self.root;
        for depth in 0..=DEPTH {
            match link.as_deref() {
                None => break,
                Some(Node::Leaf { key: k, value, .. }) => {
                    let other = (k != key)
                        .then(|| (Hash32(k.bits()), Hash32(value_hash(&value.to_bytes()))));
                    return MapProof { sides, other };
                }
                Some(Node::Fork { left, right: r, .. }) => {
                    let (on, off) = if right(&bits, depth) {
                        (r, left)
                    } else {
                        (left, r)
                    };
                    sides.push(Hash32(hash_of(off)));
                    link = on;
                }
            }
        }
        MapProof { sides, other: None }
    }
}

pub struct Iter<'a, K, V> {
    todo: Vec<&'a Arc<Node<K, V>>>,
}
impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> {
        while let Some(node) = self.todo.pop() {
            match &**node {
                Node::Leaf { key, value, .. } => return Some((key, value)),
                Node::Fork { left, right, .. } => {
                    self.todo.extend(right.iter().chain(left.iter()));
                }
            }
        }
        None
    }
}

impl<K: MapKey + Encode, V: Clone + Encode, const HASHED: bool> Encode for Map<K, V, HASHED> {
    fn encode(&self, out: &mut Vec<u8>) {
        put_length(out, self.len);
        for (k, v) in self.iter() {
            k.encode(out);
            v.encode(out);
        }
    }
}
impl<K: MapKey + Decode, V: Clone + Encode + Decode, const HASHED: bool> Decode
    for Map<K, V, HASHED>
{
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let n = r.length(usize::MAX, "map")?;
        let mut out = Self::default();
        let mut last: Option<[u8; 32]> = None;
        for _ in 0..n {
            let (k, v) = (K::decode(r)?, V::decode(r)?);
            if last.is_some_and(|l| l >= k.bits()) {
                return Err(CoreError::Invalid("order"));
            }
            last = Some(k.bits());
            out.insert(k, v);
        }
        Ok(out)
    }
}

/// See [`Map::prove`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MapProof {
    /// Neighbours on the way down, from the top.
    sides: Vec<Hash32>,
    /// The map has no such key, and at its place stands this one: key
    /// and hash of its value.
    other: Option<(Hash32, Hash32)>,
}
impl MapProof {
    /// The map with this root has `value` (as bytes) at `key`; `None`:
    /// it has nothing there.
    pub fn verify<K: MapKey>(&self, root: &Hash32, key: &K, value: Option<&[u8]>) -> bool {
        let bits = key.bits();
        let mut hash = match (value, &self.other) {
            (Some(v), None) => leaf_hash(&bits, &value_hash(v)),
            (None, None) => EMPTY,
            (None, Some((k, v))) => {
                let same_way = |d| right(&k.0, d) == right(&bits, d);
                if k.0 == bits || !(0..self.sides.len()).all(same_way) {
                    return false;
                }
                leaf_hash(&k.0, &v.0)
            }
            (Some(_), Some(_)) => return false,
        };
        for (depth, side) in self.sides.iter().enumerate().rev() {
            hash = if right(&bits, depth) {
                node_hash(&side.0, &hash)
            } else {
                node_hash(&hash, &side.0)
            };
        }
        hash == root.0
    }
}
impl Encode for MapProof {
    fn encode(&self, out: &mut Vec<u8>) {
        put_list(out, &self.sides);
        put_option(out, &self.other.map(|(k, v)| crate::codec::Two(k, v)));
    }
}
impl Decode for MapProof {
    const MAX_BYTES: usize = 4 + 32 * DEPTH + 65;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let sides = r.list(DEPTH, "map path")?;
        let other: Option<crate::codec::Two<Hash32, Hash32>> = r.option()?;
        Ok(Self {
            sides,
            other: other.map(|t| (t.0, t.1)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    proptest! {
        /// Against an ordinary map: the same content, one root per
        /// content whatever the way to it, old copies stay as they were,
        /// and every proof says the truth and nothing else.
        #[test]
        fn like_an_ordinary_map(steps in proptest::collection::vec((0u8..40, any::<bool>(), any::<u8>()), 1..80)) {
            // Keys with long common beginnings.
            let key = |n: u8| {
                let mut k = [0u8; 32];
                k[n as usize % 3] = n / 8;
                k[31] = n;
                NoteKey(Hash32(k))
            };
            let mut map: Map<NoteKey, u8, true> = Map::default();
            let mut plain: BTreeMap<NoteKey, u8> = BTreeMap::new();
            for (n, put, v) in steps {
                let (copy, before) = (map.clone(), map.root());
                if put {
                    map.insert(key(n), v);
                    plain.insert(key(n), v);
                } else {
                    map.remove(&key(n));
                    plain.remove(&key(n));
                }
                prop_assert_eq!(copy.root(), before);
            }
            let all: Vec<_> = map.iter().map(|(k, v)| (*k, *v)).collect();
            prop_assert_eq!(&all, &plain.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>());
            let mut again: Map<NoteKey, u8, true> = Map::default();
            for (k, v) in all.iter().rev() {
                again.insert(*k, *v);
            }
            prop_assert_eq!(&again, &map);
            prop_assert_eq!(&Map::from_bytes(&map.to_bytes()).unwrap(), &map);
            for n in 0..40 {
                let p = MapProof::from_bytes(&map.prove(&key(n)).to_bytes()).unwrap();
                let v = plain.get(&key(n)).map(|v| [*v]);
                let root = map.root();
                prop_assert!(p.verify(&root, &key(n), v.as_ref().map(|v| &v[..])));
                prop_assert!(!p.verify(&root, &key(n), Some(&[v.map_or(1, |v| v[0] ^ 1)])));
                if v.is_some() {
                    prop_assert!(!p.verify(&root, &key(n), None));
                }
            }
        }
    }
}
