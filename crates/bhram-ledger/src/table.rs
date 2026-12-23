//! An ordered map with a commitment: a binary hash tree in which every
//! copy shares what it has in common with the others.
//!
//! A fork stands at the first bit in which the keys below it differ, so
//! a table of `n` random keys is about `log2 n` forks deep and never more
//! than 256. A change makes new forks only on the way to its key and
//! re-hashes only those: what a block costs depends on what it changes,
//! not on how much there is.
//!
//! - entry: `tagged_hash("table-entry", [key, tagged_hash("table-value", [value])])`
//! - fork: `tagged_hash("table-fork", [bit, left, right])`
//! - root: `tagged_hash("table", [size as u64, top])`; 32 zero bytes stand
//!   for the top of an empty table
//!
//! A key's own bits lead from the top to the only entry it could be. If
//! that is another key, it is not in the table. So one way down proves
//! that something is there, or that it is not, whatever else there is.

use crate::error::{Error, Result};
use bhram_core::encoding::{put_bytes, put_length};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, Hash32, NoteId, OwnerCommit, Reader};
use std::sync::{Arc, OnceLock};

/// A 32-byte id used as a key.
pub(crate) trait Key: Copy + Ord + Encode + Decode {
    fn raw(&self) -> &[u8; 32];
}
macro_rules! keys {
    ($($t:ident),*) => {$(impl Key for $t {
        fn raw(&self) -> &[u8; 32] { &self.0 }
    })*};
}
keys!(Hash32, NoteId, OwnerCommit);

/// Bit `n` of a key, the highest of the first byte being bit 0.
fn bit(key: &[u8; 32], n: u8) -> bool {
    key.get(usize::from(n >> 3))
        .is_some_and(|b| b << (n & 7) & 0x80 != 0)
}
/// The first bit in which two keys differ.
fn differ(a: &[u8; 32], b: &[u8; 32]) -> Option<u8> {
    (0u8..32).zip(a.iter().zip(b)).find_map(|(i, (a, b))| {
        let n = u8::try_from((a ^ b).leading_zeros()).ok()?;
        (n < 8).then_some(i << 3 | n)
    })
}

fn value_hash(value: &[u8]) -> [u8; 32] {
    tagged_hash("table-value", &[value])
}
fn entry_hash(key: &[u8; 32], value: &[u8; 32]) -> [u8; 32] {
    tagged_hash("table-entry", &[key, value])
}
fn fork_hash(at: u8, left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    tagged_hash("table-fork", &[&[at], left, right])
}
fn seal(size: u64, top: &[u8; 32]) -> Hash32 {
    Hash32(tagged_hash("table", &[&size.to_le_bytes(), top]))
}

#[derive(Clone)]
enum Kind<K, V> {
    Entry(K, V),
    /// Below it all keys agree up to bit `at`; those with a 0 there are
    /// on the left.
    Fork {
        at: u8,
        left: Link<K, V>,
        right: Link<K, V>,
    },
}
#[derive(Clone)]
struct Node<K, V> {
    kind: Kind<K, V>,
    /// Worked out when it is first asked for.
    hash: OnceLock<[u8; 32]>,
}
type Link<K, V> = Arc<Node<K, V>>;

fn link<K, V>(kind: Kind<K, V>) -> Link<K, V> {
    Arc::new(Node {
        kind,
        hash: OnceLock::new(),
    })
}

fn all<K: Copy, V: Clone>(n: &Link<K, V>, out: &mut Vec<(K, V)>) {
    out.extend(Iter { next: vec![n.as_ref()] }.map(|(k, v)| (*k, v.clone())));
}
fn compare<K: Key, V: Encode + Clone + PartialEq>(
    a: &Link<K, V>,
    b: &Link<K, V>,
    old: &mut Vec<(K, V)>,
    new: &mut Vec<(K, V)>,
) {
    if Arc::ptr_eq(a, b) {
        return;
    }
    let zero = [0; 32];
    let (ka, kb) = (*a.nearest(&zero).0, *b.nearest(&zero).0);
    // Where the two parts have their first fork, 256 for a single entry.
    let at = |n: &Link<K, V>| match &n.kind {
        Kind::Fork { at, .. } => u16::from(*at),
        Kind::Entry(..) => 256,
    };
    let apart = differ(ka.raw(), kb.raw()).map_or(256, u16::from);
    match (&a.kind, &b.kind) {
        (Kind::Entry(_, x), Kind::Entry(_, y)) if apart == 256 && x == y => {}
        (Kind::Fork { left: al, right: ar, .. }, Kind::Fork { left: bl, right: br, .. })
            if at(a) == at(b) && apart >= at(a) =>
        {
            compare(al, bl, old, new);
            compare(ar, br, old, new);
        }
        // All of `b` is on one side of the first fork of `a`.
        (Kind::Fork { at: n, left, right }, _) if at(a) < at(b) && apart >= at(a) => {
            let (side, other) = if bit(kb.raw(), *n) { (right, left) } else { (left, right) };
            all(other, old);
            compare(side, b, old, new);
        }
        (_, Kind::Fork { at: n, left, right }) if at(b) < at(a) && apart >= at(b) => {
            let (side, other) = if bit(ka.raw(), *n) { (right, left) } else { (left, right) };
            all(other, new);
            compare(a, side, old, new);
        }
        _ => {
            all(a, old);
            all(b, new);
        }
    }
}

impl<K: Key, V: Encode + Clone> Node<K, V> {
    fn hash(&self) -> &[u8; 32] {
        self.hash.get_or_init(|| match &self.kind {
            Kind::Entry(k, v) => entry_hash(k.raw(), &value_hash(&v.to_bytes())),
            Kind::Fork { at, left, right } => fork_hash(*at, left.hash(), right.hash()),
        })
    }
    /// The only entry `key` could be.
    fn nearest(&self, key: &[u8; 32]) -> (&K, &V) {
        let mut n = self;
        loop {
            match &n.kind {
                Kind::Entry(k, v) => return (k, v),
                Kind::Fork { at, left, right } => n = if bit(key, *at) { right } else { left },
            }
        }
    }
    /// `new` is where `key` first differs from the nearest entry; `None`
    /// if that is the key itself.
    fn put(this: &mut Link<K, V>, key: K, value: V, new: Option<u8>) {
        let below = match &this.kind {
            Kind::Fork { at, .. } => new.is_none_or(|n| *at < n),
            Kind::Entry(..) => false,
        };
        if below {
            let node = Arc::make_mut(this);
            node.hash = OnceLock::new();
            if let Kind::Fork { at, left, right } = &mut node.kind {
                let side = if bit(key.raw(), *at) { right } else { left };
                Self::put(side, key, value, new);
            }
            return;
        }
        let entry = link(Kind::Entry(key, value));
        *this = match new {
            None => entry,
            Some(at) => {
                let old = this.clone();
                let (left, right) = if bit(key.raw(), at) {
                    (old, entry)
                } else {
                    (entry, old)
                };
                link(Kind::Fork { at, left, right })
            }
        };
    }
    /// `key` is somewhere below, and `this` is a fork.
    fn cut(this: &mut Link<K, V>, key: &[u8; 32]) {
        let node = Arc::make_mut(this);
        node.hash = OnceLock::new();
        let Kind::Fork { at, left, right } = &mut node.kind else {
            return;
        };
        let (side, other) = if bit(key, *at) {
            (right, left)
        } else {
            (left, right)
        };
        if matches!(side.kind, Kind::Entry(..)) {
            let other = other.clone();
            *this = other;
        } else {
            Self::cut(side, key);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Table<K: Key, V> {
    top: Option<Link<K, V>>,
    size: usize,
}

impl<K: Key, V: Encode + Decode + Clone> Table<K, V> {
    pub fn new() -> Self {
        Self { top: None, size: 0 }
    }
    pub fn get(&self, k: &K) -> Option<&V> {
        let (found, v) = self.top.as_ref()?.nearest(k.raw());
        (found == k).then_some(v)
    }
    pub fn contains(&self, k: &K) -> bool {
        self.get(k).is_some()
    }
    pub fn insert(&mut self, k: K, v: V) {
        let Some(top) = &mut self.top else {
            self.top = Some(link(Kind::Entry(k, v)));
            self.size = 1;
            return;
        };
        let new = differ(top.nearest(k.raw()).0.raw(), k.raw());
        Node::put(top, k, v, new);
        self.size = self.size.saturating_add(usize::from(new.is_some()));
    }
    pub fn remove(&mut self, k: &K) {
        if !self.contains(k) {
            return;
        }
        match &mut self.top {
            Some(top) if matches!(top.kind, Kind::Fork { .. }) => Node::cut(top, k.raw()),
            top => *top = None,
        }
        self.size = self.size.saturating_sub(1);
    }
    /// What `before` has and this one lacks or has changed, and the other
    /// way round. Parts the two share are skipped, so it costs what changed.
    #[allow(clippy::type_complexity)]
    pub fn changes(&self, before: &Self) -> (Vec<(K, V)>, Vec<(K, V)>)
    where
        V: PartialEq,
    {
        let (mut old, mut new) = (Vec::new(), Vec::new());
        match (&before.top, &self.top) {
            (Some(a), Some(b)) => compare(a, b, &mut old, &mut new),
            (a, b) => {
                a.iter().for_each(|a| all(a, &mut old));
                b.iter().for_each(|b| all(b, &mut new));
            }
        }
        (old, new)
    }

    pub fn len(&self) -> usize {
        self.size
    }
    /// All entries in key order.
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            next: self.top.iter().map(AsRef::as_ref).collect(),
        }
    }
    /// Entries from `k` on, in key order.
    pub fn from(&self, k: &K) -> Iter<'_, K, V> {
        let mut next = Vec::new();
        let Some(top) = &self.top else {
            return Iter { next };
        };
        let new = differ(top.nearest(k.raw()).0.raw(), k.raw());
        let mut n = top.as_ref();
        loop {
            match &n.kind {
                Kind::Fork { at, left, right } if new.is_none_or(|new| *at < new) => {
                    n = if bit(k.raw(), *at) {
                        right
                    } else {
                        next.push(right.as_ref());
                        left
                    };
                }
                // Everything here is on one side of `k`, or is `k`.
                _ => {
                    if new.is_none_or(|new| !bit(k.raw(), new)) {
                        next.push(n);
                    }
                    return Iter { next };
                }
            }
        }
    }

    pub fn root(&self) -> Hash32 {
        let top = self.top.as_ref().map_or([0; 32], |t| *t.hash());
        seal(self.size as u64, &top)
    }

    /// Proof that the table holds `k` with its present value.
    pub fn prove(&self, k: &K) -> Option<EntryProof> {
        self.contains(k).then(|| self.way(k.raw()))
    }
    /// Proof of what the table says about `k`, also if it is not there.
    pub fn look_up(&self, k: &K) -> LookUp {
        let found = match self.top.as_ref().map(|t| t.nearest(k.raw())) {
            None => Found::Empty,
            Some((x, v)) if x == k => Found::Value(v.to_bytes()),
            Some((x, v)) => Found::Other(Hash32(*x.raw()), Hash32(value_hash(&v.to_bytes()))),
        };
        LookUp {
            way: self.way(k.raw()),
            found,
        }
    }
    fn way(&self, key: &[u8; 32]) -> EntryProof {
        let mut forks = Vec::new();
        let mut n = self.top.as_deref();
        while let Some(Kind::Fork { at, left, right }) = n.map(|n| &n.kind) {
            let (go, other) = if bit(key, *at) {
                (right, left)
            } else {
                (left, right)
            };
            forks.push(Fork {
                at: *at,
                other: Hash32(*other.hash()),
            });
            n = Some(go);
        }
        EntryProof {
            size: self.size as u64,
            forks,
        }
    }

    pub fn read(r: &mut Reader) -> Result<Self> {
        let mut t = Self::new();
        let n = u64::decode(r)?;
        let mut last: Option<K> = None;
        for _ in 0..n {
            let k = K::decode(r)?;
            if last.is_some_and(|l| l >= k) {
                return Err(Error::Core(CoreError::Invalid("table order")));
            }
            last = Some(k);
            t.insert(k, V::decode(r)?);
        }
        Ok(t)
    }
}
impl<K: Key, V: Encode + Decode + Clone> Encode for Table<K, V> {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.size as u64).encode(out);
        for (k, v) in self.iter() {
            k.encode(out);
            v.encode(out);
        }
    }
}

pub(crate) struct Iter<'a, K, V> {
    /// What is still to come, the next on top.
    next: Vec<&'a Node<K, V>>,
}
impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match &self.next.pop()?.kind {
                Kind::Entry(k, v) => return Some((k, v)),
                Kind::Fork { left, right, .. } => {
                    self.next.push(right);
                    self.next.push(left);
                }
            }
        }
    }
}
// ---- proofs ----

/// A fork on the way to a key, and the hash of the side not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fork {
    at: u8,
    other: Hash32,
}
impl Encode for Fork {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(self.at);
        self.other.encode(o);
    }
}
impl Decode for Fork {
    const MAX_BYTES: usize = 33;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            at: r.u8()?,
            other: Decode::decode(r)?,
        })
    }
}
/// One for every bit of a key; about 30 in a table of a billion.
const MAX_FORKS: usize = 256;

/// The way from the top of a table down to one key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryProof {
    size: u64,
    /// From the top; `at` goes up.
    forks: Vec<Fork>,
}
impl EntryProof {
    /// The table root under which `key` has `value`.
    pub(crate) fn root(&self, key: &[u8; 32], value: &[u8]) -> Result<Hash32> {
        self.root_over(key, entry_hash(key, &value_hash(value)))
    }
    /// The root if the way of `key` ends at an entry with this hash.
    fn root_over(&self, key: &[u8; 32], entry: [u8; 32]) -> Result<Hash32> {
        let mut pairs = self.forks.windows(2);
        let down = pairs.all(|w| matches!(w, [a, b] if a.at < b.at));
        if !down || self.forks.len() as u64 >= self.size {
            return Err(Error::Core(CoreError::Rule("no way through a table")));
        }
        let top = self.forks.iter().rev().fold(entry, |h, f| {
            if bit(key, f.at) {
                fork_hash(f.at, &f.other.0, &h)
            } else {
                fork_hash(f.at, &h, &f.other.0)
            }
        });
        Ok(seal(self.size, &top))
    }
}
impl Encode for EntryProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.size.encode(o);
        put_length(o, self.forks.len());
        self.forks.iter().for_each(|f| f.encode(o));
    }
}
impl Decode for EntryProof {
    const MAX_BYTES: usize = 12 + MAX_FORKS * Fork::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            size: r.u64()?,
            forks: r.list(MAX_FORKS, "forks")?,
        })
    }
}

/// What stands where the way of a key ends.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Found {
    Empty,
    /// Another key and the hash of its value.
    Other(Hash32, Hash32),
    Value(Vec<u8>),
}
/// What a table says about one key, or that it says nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LookUp {
    way: EntryProof,
    found: Found,
}
/// Only small records are looked up this way.
const MAX_FOUND: usize = 256;
impl LookUp {
    /// The table root under which this is the answer for `key`, and the
    /// answer.
    pub fn root(&self, key: &[u8; 32]) -> Result<(Hash32, Option<&[u8]>)> {
        match &self.found {
            Found::Value(v) => Ok((self.way.root(key, v)?, Some(v))),
            Found::Other(k, v) if k.0 != *key => {
                Ok((self.way.root_over(key, entry_hash(&k.0, &v.0))?, None))
            }
            Found::Empty if self.way.size == 0 && self.way.forks.is_empty() => {
                Ok((seal(0, &[0; 32]), None))
            }
            _ => Err(Error::Core(CoreError::Rule("this proves nothing"))),
        }
    }
}
impl Encode for LookUp {
    fn encode(&self, o: &mut Vec<u8>) {
        self.way.encode(o);
        match &self.found {
            Found::Empty => o.push(0),
            Found::Other(k, v) => {
                o.push(1);
                k.encode(o);
                v.encode(o);
            }
            Found::Value(v) => {
                o.push(2);
                put_bytes(o, v);
            }
        }
    }
}
impl Decode for LookUp {
    const MAX_BYTES: usize = EntryProof::MAX_BYTES + 5 + MAX_FOUND;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            way: Decode::decode(r)?,
            found: match r.u8()? {
                0 => Found::Empty,
                1 => Found::Other(Decode::decode(r)?, Decode::decode(r)?),
                2 => Found::Value(r.bytes(MAX_FOUND, "record")?),
                _ => return Err(CoreError::Invalid("look-up")),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    type T = Table<Hash32, u64>;
    fn key(i: u64) -> Hash32 {
        Hash32(tagged_hash("t", &[&i.to_le_bytes()]))
    }
    /// Keys that share long beginnings as well as random ones.
    fn odd_key(n: u64) -> Hash32 {
        let mut k = if n % 3 == 0 { [0; 32] } else { key(n % 7).0 };
        k[31] = n as u8;
        k[(n % 32) as usize] ^= (n >> 8) as u8;
        Hash32(k)
    }

    /// Against the ordinary map, with old copies kept all the way.
    #[test]
    fn it_is_an_ordered_map_and_copies_do_not_change() {
        let (mut t, mut m) = (T::new(), BTreeMap::new());
        let mut kept = Vec::new();
        let mut n = 1u64;
        for i in 0..6_000u64 {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(i | 1);
            let k = odd_key(n >> 40);
            if n >> 20 & 3 == 0 {
                t.remove(&k);
                m.remove(&k);
            } else {
                t.insert(k, i);
                m.insert(k, i);
            }
            assert_eq!((t.len(), t.get(&k)), (m.len(), m.get(&k)));
            let from = odd_key(n >> 13 & 0xffff);
            assert!(t.from(&from).take(5).eq(m.range(from..).take(5)));
            if i % 97 == 0 {
                for (old, before, _) in kept.iter().rev().take(3) {
                    let only = |a: &BTreeMap<Hash32, u64>, b: &BTreeMap<Hash32, u64>| {
                        let gone = a.iter().filter(|(k, v)| b.get(k) != Some(v));
                        gone.map(|(k, v)| (*k, *v)).collect::<Vec<_>>()
                    };
                    let (mut gone, mut come) = t.changes(old);
                    gone.sort_unstable();
                    come.sort_unstable();
                    assert_eq!((gone, come), (only(before, &m), only(&m, before)));
                }
            }
            if i % 500 == 0 {
                kept.push((t.clone(), m.clone(), t.root()));
            }
        }
        for (t, m, root) in kept {
            assert!(t.iter().eq(m.iter()));
            assert_eq!(t.root(), root);
        }
        for k in m.keys() {
            t.remove(k);
        }
        assert_eq!((t.len(), t.root()), (0, T::new().root()));
    }

    #[test]
    fn root_depends_on_content_only() {
        let (mut a, mut b) = (T::new(), T::new());
        for i in 0..5_000 {
            a.insert(key(i), i);
            if i % 97 == 0 {
                a.root();
            }
        }
        for i in (0..6_000).rev() {
            b.insert(key(i), i);
        }
        b.root();
        for i in 5_000..6_000 {
            b.remove(&key(i));
        }
        assert_eq!(a.root(), b.root());
        let before = a.clone();
        a.insert(key(3), 4);
        assert_ne!(a.root(), b.root());
        assert_eq!(before.root(), b.root());
        let back = T::read(&mut Reader::new(&b.to_bytes())).unwrap();
        assert_eq!(back.root(), b.root());
    }

    #[test]
    fn both_proofs_say_what_is_there_and_nothing_else() {
        let mut t = T::new();
        for n in 0..200u64 {
            let (k, gone) = (odd_key(n * 257), odd_key(n * 257 + 1));
            t.remove(&gone);
            let look = LookUp::from_bytes(&t.look_up(&gone).to_bytes()).unwrap();
            assert_eq!(look.root(&gone.0).unwrap(), (t.root(), None));
            assert!(t.prove(&gone).is_none());

            t.insert(k, n);
            let v = n.to_le_bytes();
            let p = EntryProof::from_bytes(&t.prove(&k).unwrap().to_bytes()).unwrap();
            assert_eq!(p.root(&k.0, &v).unwrap(), t.root());
            assert!(p.root(&k.0, &[9]).is_ok_and(|r| r != t.root()), "value");
            assert!(p.root(&key(n).0, &v).is_ok_and(|r| r != t.root()), "key");
            let look = t.look_up(&k);
            assert_eq!(look.root(&k.0).unwrap(), (t.root(), Some(&v[..])));
            // A liar hides the record: nothing there, or another one.
            let hides = |lie: LookUp| matches!(lie.root(&k.0), Ok((r, None)) if r == t.root());
            for found in [Found::Empty, Found::Other(k, Hash32(value_hash(&v)))] {
                let way = look.way.clone();
                assert!(!hides(LookUp { way, found }));
            }
            for (x, v) in t.iter().filter(|(x, _)| **x != k).take(20) {
                for way in [t.look_up(&k).way, t.look_up(x).way] {
                    let found = Found::Other(*x, Hash32(value_hash(&v.to_le_bytes())));
                    assert!(!hides(LookUp { way, found }));
                }
            }
        }
    }

    /// Attack L1. Counts hashes, not time, so a busy computer does not
    /// matter.
    #[test]
    fn one_change_costs_about_the_same_in_a_large_table() {
        fn open(n: &Node<Hash32, u64>) -> usize {
            match &n.kind {
                _ if n.hash.get().is_some() => 0,
                Kind::Entry(..) => 1,
                Kind::Fork { left, right, .. } => 1 + open(left) + open(right),
            }
        }
        let work = |n: u64| {
            let mut t = T::new();
            (0..n).for_each(|i| t.insert(key(i), i));
            t.root();
            let one = |i| {
                let mut t = t.clone();
                t.insert(key(i), i + 1);
                open(t.top.as_ref().unwrap())
            };
            (0..100).map(one).sum::<usize>() / 100
        };
        let (small, large) = (work(1_000), work(200_000));
        assert!((8..16).contains(&small), "{small} hashes");
        assert!((15..26).contains(&large), "{large} hashes");
    }
}
