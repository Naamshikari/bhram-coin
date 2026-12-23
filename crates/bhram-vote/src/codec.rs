//! Maps and sets in the one encoding: a count, then the entries in
//! strictly ascending order.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::encoding::put_length;
use bhram_core::{CoreError, Decode, Encode, Reader, Result};

/// The count is bounded by the input: every entry has a byte or more.
fn length(r: &mut Reader<'_>) -> Result<usize> {
    let n = r.length(usize::MAX, "map")?;
    if n > r.remaining() {
        return Err(CoreError::Truncated);
    }
    Ok(n)
}
pub(crate) fn put_map<K: Encode, V: Encode>(out: &mut Vec<u8>, map: &BTreeMap<K, V>) {
    put_length(out, map.len());
    for (k, v) in map {
        k.encode(out);
        v.encode(out);
    }
}
pub(crate) fn map<K: Decode + Ord, V: Decode>(r: &mut Reader<'_>) -> Result<BTreeMap<K, V>> {
    let mut out = BTreeMap::new();
    for _ in 0..length(r)? {
        let (k, v) = (K::decode(r)?, V::decode(r)?);
        if out.last_key_value().is_some_and(|(last, _)| *last >= k) {
            return Err(CoreError::Invalid("order"));
        }
        out.insert(k, v);
    }
    Ok(out)
}
pub(crate) fn put_set<K: Encode>(out: &mut Vec<u8>, set: &BTreeSet<K>) {
    put_length(out, set.len());
    for k in set {
        k.encode(out);
    }
}
pub(crate) fn set<K: Decode + Ord>(r: &mut Reader<'_>) -> Result<BTreeSet<K>> {
    let mut out = BTreeSet::new();
    for _ in 0..length(r)? {
        let k = K::decode(r)?;
        if out.last().is_some_and(|last| *last >= k) {
            return Err(CoreError::Invalid("order"));
        }
        out.insert(k);
    }
    Ok(out)
}
/// The same bytes as the value itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Shared<T>(pub Arc<T>);
impl<T: Encode> Encode for Shared<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
    }
}
impl<T: Decode> Decode for Shared<T> {
    const MAX_BYTES: usize = T::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        T::decode(r).map(|v| Self(Arc::new(v)))
    }
}
/// A list as one value of a map.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct List<T>(pub Vec<T>);
impl<T> Default for List<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
impl<T: Encode> Encode for List<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        put_length(out, self.0.len());
        for v in &self.0 {
            v.encode(out);
        }
    }
}
impl<T: Decode> Decode for List<T> {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.list(usize::MAX, "list").map(Self)
    }
}
/// Two values, one after the other.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Two<A, B>(pub A, pub B);
impl<A: Encode, B: Encode> Encode for Two<A, B> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
        self.1.encode(out);
    }
}
impl<A: Decode, B: Decode> Decode for Two<A, B> {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(A::decode(r)?, B::decode(r)?))
    }
}
