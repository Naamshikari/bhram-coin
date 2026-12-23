//! An ordered map with a commitment.
//!
//! Entries fall into 4096 buckets by the first 12 bits of their key.
//! A bucket is a Merkle tree over its entries in key order; 64 buckets
//! make a group and 64 groups make the root, each a Merkle tree again.
//! A change re-hashes only the buckets and groups it touched, and an
//! entry can be proved with a few hundred bytes. Copies share memory.

use crate::error::{Error, Result};
use bhram_core::encoding::{put_bytes, put_length, put_list};
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_path, merkle_root, merkle_root_from_path};
use bhram_core::{CoreError, Decode, Encode, Hash32, NoteId, OwnerCommit, Reader};
use rpds::RedBlackTreeMapSync as Map;
use std::collections::BTreeSet;
use std::sync::Arc;

const BUCKETS: usize = 4096;
const GROUP: usize = 64;

/// A 32-byte id used as a key.
pub(crate) trait Key: Copy + Ord + Encode + Decode {
    fn raw(&self) -> &[u8; 32];
    fn from_raw(b: [u8; 32]) -> Self;
}
macro_rules! keys {
    ($($t:ident),*) => {$(impl Key for $t {
        fn raw(&self) -> &[u8; 32] { &self.0 }
        fn from_raw(b: [u8; 32]) -> Self { Self(b) }
    })*};
}
keys!(Hash32, NoteId, OwnerCommit);

#[derive(Clone)]
pub(crate) struct Table<K: Key, V> {
    map: Map<K, V>,
    sums: Arc<Vec<Hash32>>,
    groups: Arc<Vec<Hash32>>,
    dirty: BTreeSet<u16>,
}

fn bucket<K: Key>(k: &K) -> u16 {
    let [a, b, ..] = k.raw();
    u16::from_be_bytes([*a, *b]) >> 4
}
fn first_key<K: Key>(b: u16) -> K {
    let mut k = [0u8; 32];
    let [hi, lo] = (b << 4).to_be_bytes();
    let [x, y, ..] = &mut k;
    *x = hi;
    *y = lo;
    K::from_raw(k)
}

impl<K: Key, V: Encode + Decode + Clone> Table<K, V> {
    pub fn new() -> Self {
        let empty = merkle_root("table-bucket", &[]);
        let group = merkle_root("table-group", &[empty.0; GROUP]);
        Self {
            map: Map::new_sync(),
            sums: Arc::new(vec![empty; BUCKETS]),
            groups: Arc::new(vec![group; BUCKETS / GROUP]),
            dirty: BTreeSet::new(),
        }
    }
    pub fn get(&self, k: &K) -> Option<&V> {
        self.map.get(k)
    }
    pub fn contains(&self, k: &K) -> bool {
        self.map.contains_key(k)
    }
    pub fn insert(&mut self, k: K, v: V) {
        self.dirty.insert(bucket(&k));
        self.map.insert_mut(k, v);
    }
    pub fn remove(&mut self, k: &K) {
        self.dirty.insert(bucket(k));
        self.map.remove_mut(k);
    }
    /// What `before` has and this one lacks or has changed, and the other
    /// way round, by comparing every part that was touched since the last
    /// `root`. `before` must be the table as it was then.
    #[allow(clippy::type_complexity)]
    pub fn changes(&self, before: &Self) -> (Vec<(K, V)>, Vec<(K, V)>)
    where
        V: PartialEq,
    {
        let only = |a: &Map<K, V>, b: &Map<K, V>| -> Vec<(K, V)> {
            let touched = self.dirty.iter().flat_map(|at| {
                a.range(first_key::<K>(*at)..)
                    .take_while(|(k, _)| bucket(*k) == *at)
            });
            touched
                .filter(|(k, v)| b.get(*k) != Some(*v))
                .map(|(k, v)| (*k, v.clone()))
                .collect()
        };
        (only(&before.map, &self.map), only(&self.map, &before.map))
    }
    pub fn len(&self) -> usize {
        self.map.size()
    }
    pub fn from(&self, k: &K) -> impl Iterator<Item = (&K, &V)> {
        self.map.range(*k..)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.map.iter()
    }

    pub fn root(&mut self) -> Hash32 {
        let dirty = std::mem::take(&mut self.dirty);
        if !dirty.is_empty() {
            let sums = Arc::make_mut(&mut self.sums);
            for b in &dirty {
                if let Some(s) = sums.get_mut(usize::from(*b)) {
                    *s = merkle_root("table-bucket", &entries(&self.map, *b));
                }
            }
            let touched: BTreeSet<usize> = dirty.iter().map(|b| usize::from(*b) / GROUP).collect();
            let groups = Arc::make_mut(&mut self.groups);
            for (i, (group, members)) in groups.iter_mut().zip(sums.chunks(GROUP)).enumerate() {
                if touched.contains(&i) {
                    *group = merkle_root("table-group", &raw(members));
                }
            }
        }
        seal(
            self.map.size() as u64,
            &merkle_root("table-top", &raw(&self.groups)),
        )
    }

    /// Proof that the table holds `k` with its present value. Call
    /// `root` first: a proof is made against the last root.
    pub fn prove(&self, k: &K) -> Option<EntryProof> {
        if !self.dirty.is_empty() {
            return None;
        }
        self.map.get(k)?;
        let b = bucket(k);
        let index = self
            .map
            .range(first_key::<K>(b)..)
            .take_while(|(x, _)| *x < k)
            .count();
        let leaves = entries(&self.map, b);
        let at = usize::from(b);
        let members = self.sums.chunks(GROUP).nth(at / GROUP)?;
        Some(EntryProof {
            table_size: self.map.size() as u64,
            bucket_size: leaves.len() as u64,
            index: index as u64,
            bucket: merkle_path(&leaves, index).ok()?,
            group: merkle_path(&raw(members), at % GROUP).ok()?,
            top: merkle_path(&raw(&self.groups), at / GROUP).ok()?,
        })
    }
}

impl<K: Key, V: Encode + Decode + Clone> Table<K, V> {
    /// Everything in the corner of the table where `k` is or would be.
    pub fn prove_group(&self, k: &K) -> Option<GroupProof> {
        if !self.dirty.is_empty() {
            return None;
        }
        let b = bucket(k);
        let at = usize::from(b);
        let members = self.sums.chunks(GROUP).nth(at / GROUP)?;
        Some(GroupProof {
            table_size: self.map.size() as u64,
            entries: self
                .map
                .range(first_key::<K>(b)..)
                .take_while(|(x, _)| bucket(*x) == b)
                .map(|(x, v)| (Hash32(*x.raw()), v.to_bytes()))
                .collect(),
            group: merkle_path(&raw(members), at % GROUP).ok()?,
            top: merkle_path(&raw(&self.groups), at / GROUP).ok()?,
        })
    }
}

/// One corner of a table, complete. The number of its entries is part of
/// its hash, so none can be left out: this proves absence as well.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupProof {
    table_size: u64,
    entries: Vec<(Hash32, Vec<u8>)>,
    group: Vec<Hash32>,
    top: Vec<Hash32>,
}
/// Far above what a corner can hold by chance (an even 1/4096 of all).
const MAX_CORNER: usize = 4096;
const MAX_CORNER_VALUE: usize = 256;
impl GroupProof {
    pub fn find(&self, key: &[u8; 32]) -> Option<&[u8]> {
        let hit = self.entries.iter().find(|(k, _)| k.0 == *key)?;
        Some(&hit.1)
    }
    /// The table root under which the corner of `key` is exactly this.
    pub fn root(&self, key: &[u8; 32]) -> Result<Hash32> {
        let at = u64::from(bucket(&Hash32(*key)));
        let group = GROUP as u64;
        let leaves: Vec<_> = self.entries.iter().map(|(k, v)| entry(&k.0, v)).collect();
        let b = merkle_root("table-bucket", &leaves);
        let g = merkle_root_from_path("table-group", group, at % group, &b.0, &self.group)?;
        let groups = (BUCKETS / GROUP) as u64;
        let t = merkle_root_from_path("table-top", groups, at / group, &g.0, &self.top)?;
        Ok(seal(self.table_size, &t))
    }
}
impl Encode for GroupProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.table_size.encode(o);
        put_length(o, self.entries.len());
        for (k, v) in &self.entries {
            k.encode(o);
            put_bytes(o, v);
        }
        put_list(o, &self.group);
        put_list(o, &self.top);
    }
}
impl Decode for GroupProof {
    const MAX_BYTES: usize = 32 + MAX_CORNER * (36 + MAX_CORNER_VALUE) + 2 * (4 + 64 * 32);
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let table_size = r.u64()?;
        let mut entries = Vec::new();
        for _ in 0..r.length(MAX_CORNER, "corner")? {
            entries.push((Decode::decode(r)?, r.bytes(MAX_CORNER_VALUE, "record")?));
        }
        Ok(Self {
            table_size,
            entries,
            group: r.list(64, "path")?,
            top: r.list(64, "path")?,
        })
    }
}

fn raw(h: &[Hash32]) -> Vec<[u8; 32]> {
    h.iter().map(|h| h.0).collect()
}
fn entry(k: &[u8; 32], value: &[u8]) -> [u8; 32] {
    tagged_hash("table-entry", &[k, value])
}
fn entries<K: Key, V: Encode>(map: &Map<K, V>, b: u16) -> Vec<[u8; 32]> {
    map.range(first_key::<K>(b)..)
        .take_while(|(k, _)| bucket(*k) == b)
        .map(|(k, v)| entry(k.raw(), &v.to_bytes()))
        .collect()
}
fn seal(size: u64, top: &Hash32) -> Hash32 {
    Hash32(tagged_hash("table", &[&size.to_le_bytes(), &top.0]))
}

/// The way from one entry up to its table's root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryProof {
    table_size: u64,
    bucket_size: u64,
    index: u64,
    bucket: Vec<Hash32>,
    group: Vec<Hash32>,
    top: Vec<Hash32>,
}

impl EntryProof {
    /// The table root under which `key` has `value`.
    pub(crate) fn root(&self, key: &[u8; 32], value: &[u8]) -> Result<Hash32> {
        let at = u64::from(bucket(&Hash32(*key)));
        let group = GROUP as u64;
        let b = merkle_root_from_path(
            "table-bucket",
            self.bucket_size,
            self.index,
            &entry(key, value),
            &self.bucket,
        )?;
        let g = merkle_root_from_path("table-group", group, at % group, &b.0, &self.group)?;
        let groups = (BUCKETS / GROUP) as u64;
        let t = merkle_root_from_path("table-top", groups, at / group, &g.0, &self.top)?;
        Ok(seal(self.table_size, &t))
    }
}
impl Encode for EntryProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.table_size.encode(o);
        self.bucket_size.encode(o);
        self.index.encode(o);
        put_list(o, &self.bucket);
        put_list(o, &self.group);
        put_list(o, &self.top);
    }
}
impl Decode for EntryProof {
    const MAX_BYTES: usize = 24 + 3 * (4 + 64 * 32);
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            table_size: r.u64()?,
            bucket_size: r.u64()?,
            index: r.u64()?,
            bucket: r.list(64, "path")?,
            group: r.list(64, "path")?,
            top: r.list(64, "path")?,
        })
    }
}

impl<K: Key, V: Encode + Decode + Clone> Encode for Table<K, V> {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.map.size() as u64).encode(out);
        for (k, v) in self.map.iter() {
            k.encode(out);
            v.encode(out);
        }
    }
}

impl<K: Key, V: Encode + Decode + Clone> Table<K, V> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_depends_on_content_only() {
        let key = |i: u64| Hash32(tagged_hash("t", &[&i.to_le_bytes()]));
        let mut a = Table::<Hash32, u64>::new();
        let mut b = Table::<Hash32, u64>::new();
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
        assert_eq!(before.clone().root(), b.root());
        let bytes = b.to_bytes();
        assert_eq!(
            Table::<Hash32, u64>::read(&mut Reader::new(&bytes))
                .unwrap()
                .root(),
            b.root()
        );
    }
}
