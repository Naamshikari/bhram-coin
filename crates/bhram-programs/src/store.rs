//! Records in the module's table, and how to find them.

use bhram_vm::{Package, Value};
use std::collections::BTreeSet;
use crate::body::{get, put, record};
use bhram_core::encoding::{put_bytes, put_list};
use bhram_core::hash::tagged_hash;
use bhram_core::{Decode, Encode, Hash32, OwnerCommit, Reader, Result};
use bhram_ledger::module::Store;

/// First byte of every record.
pub mod tag {
    pub const PACKAGE: u8 = 1;
    pub const INFO: u8 = 2;
    pub const INSTANCE: u8 = 3;
    pub const ENTRY: u8 = 4;
    pub const ASSET: u8 = 5;
    pub const NOTE: u8 = 6;
    pub const USAGE: u8 = 7;
}
const STATE: usize = bhram_vm::MAX_STATE_BYTES as usize;

/// The tag byte, which must be the right one.
fn marked<const T: u8>(r: &mut Reader<'_>) -> Result<()> {
    if r.u8()? != T {
        return Err(bhram_core::CoreError::Invalid("record"));
    }
    Ok(())
}

record!(
    /// What a run must know before it loads the code.
    Info, 1024, {
        tag: () = |o, _| o.push(tag::INFO), marked::<{ tag::INFO }>;
        bytes: u32 = put, get;
        /// Largest encoded state.
        state_bytes: u32 = put, get;
        /// `fees::load_cost`.
        load: u64 = put, get;
        /// Assets each instance creates, and those it is given.
        own: u8 = put, get;
        create_cost: u64 = put, get;
        action_costs: Vec<u64> = |o, v| put_list(o, v), |r| r.list(bhram_vm::MAX_ACTIONS, "costs");
    }
);

/// Format of [`Contract`].
pub const CONTRACT_VERSION: u8 = 1;
/// Everybody runs the code. The only mode there is; 1 is kept for
/// contracts whose state is private and whose calls are proven.
pub const MODE_PUBLIC: u8 = 0;
/// It ended and holds nothing, but some of its map entries are still
/// there. Nobody can call it. Anybody can remove entries with
/// [`Step::Clear`](crate::Step); with the last one the record goes too.
pub const MODE_ENDED: u8 = 2;

record!(
    /// A contract instance.
    Contract, 1024 + 2 * STATE + 8 * bhram_vm::MAX_FIELDS, {
        tag: () = |o, _| o.push(tag::INSTANCE), marked::<{ tag::INSTANCE }>;
        version: u8 = put, get;
        mode: u8 = put, get;
        package: Hash32 = put, get;
        /// Id of each asset of the package.
        assets: Vec<Hash32> = |o, v| put_list(o, v), |r| r.list(bhram_vm::MAX_ASSETS, "assets");
        /// [`commitment`] of the next two.
        commitment: Hash32 = put, get;
        terms: Vec<u8> = |o, v| put_bytes(o, v), |r| r.bytes(STATE, "terms");
        state: Vec<u8> = |o, v| put_bytes(o, v), |r| r.bytes(STATE, "state");
        holds: Vec<u64> = |o, v| put_list(o, v), |r| r.list(bhram_vm::MAX_FIELDS, "holds");
        /// Goes up with every change.
        seq: u64 = put, get;
        /// Map entries it has.
        entries: u64 = put, get;
        /// Storage money, returned to `payer` when it closes.
        deposit: u64 = put, get;
        payer: OwnerCommit = put, get;
        /// Announced code and when.
        pending: Vec<Pending> = |o, v| put_list(o, v), |r| r.list(1, "pending");
    }
);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending {
    pub package: Hash32,
    pub at_ms: u64,
}
impl Encode for Pending {
    fn encode(&self, o: &mut Vec<u8>) {
        self.package.encode(o);
        self.at_ms.encode(o);
    }
}
impl Decode for Pending {
    const MAX_BYTES: usize = 40;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            package: get(r)?,
            at_ms: r.u64()?,
        })
    }
}

/// Commitment to a contract's data. The first byte names the format: 1
/// is SHA3-256 over the canonical encodings. A proven, private contract
/// will use another number here.
pub fn commitment(terms: &[u8], state: &[u8]) -> Hash32 {
    Hash32(tagged_hash("program-state", &[&[1], terms, state]))
}

record!(
    /// One map entry.
    MapEntry, 512 + bhram_vm::MAX_MAP_VALUE_BYTES as usize, {
        tag: () = |o, _| o.push(tag::ENTRY), marked::<{ tag::ENTRY }>;
        instance: Hash32 = put, get;
        map: u8 = put, get;
        key: Vec<u8> = |o, v| put_bytes(o, v), |r| r.bytes(bhram_vm::MAX_MAP_KEY_BYTES as usize, "key");
        value: Vec<u8> = |o, v| put_bytes(o, v), |r| r.bytes(bhram_vm::MAX_MAP_VALUE_BYTES as usize, "value");
        deposit: u64 = put, get;
        payer: OwnerCommit = put, get;
    }
);

record!(
    /// An asset some contract created. Never removed: its notes can
    /// outlive the contract.
    AssetRecord, 256, {
        tag: () = |o, _| o.push(tag::ASSET), marked::<{ tag::ASSET }>;
        issuer: Hash32 = put, get;
        symbol: Vec<u8> = |o, v| put_bytes(o, v), |r| r.bytes(bhram_vm::MAX_NAME_BYTES, "symbol");
        decimals: u8 = put, get;
        cap: u64 = put, get;
        supply: u64 = put, get;
    }
);

record!(
    /// An unspent note of a custom asset.
    AssetNote, 128, {
        tag: () = |o, _| o.push(tag::NOTE), marked::<{ tag::NOTE }>;
        asset: Hash32 = put, get;
        units: u64 = put, get;
        owner: OwnerCommit = put, get;
    }
);

record!(
    /// Work of programs in the current block.
    Usage, 32, {
        tag: () = |o, _| o.push(tag::USAGE), marked::<{ tag::USAGE }>;
        height: u64 = put, get;
        units: u32 = put, get;
    }
);

fn key(what: &str, parts: &[&[u8]]) -> Hash32 {
    Hash32(tagged_hash(what, parts))
}
/// 12 bytes that group records, then 20 of the record itself.
fn grouped(group: Hash32, own: Hash32) -> Hash32 {
    let mut k = [0u8; 32];
    for (i, (b, (g, o))) in k.iter_mut().zip(group.0.iter().zip(&own.0)).enumerate() {
        *b = if i < 12 { *g } else { *o };
    }
    Hash32(k)
}
pub fn package_key(hash: &Hash32) -> Hash32 {
    key("program-package-key", &[&hash.0])
}
pub fn info_key(hash: &Hash32) -> Hash32 {
    key("program-info-key", &[&hash.0])
}
pub fn asset_key(id: &Hash32) -> Hash32 {
    key("program-asset-key", &[&id.0])
}
pub fn usage_key() -> Hash32 {
    key("program-usage-key", &[])
}
/// Id, and place in the table, of the instance made by step `step` of a
/// transaction.
pub fn instance_id(tx: &[u8; 32], step: u32) -> Hash32 {
    key("program-instance", &[tx, &step.to_le_bytes()])
}
/// Id of the `index`-th asset of an instance.
pub fn asset_id(instance: &Hash32, index: u8) -> Hash32 {
    key("program-asset", &[&instance.0, &[index]])
}
fn entries_of(instance: &Hash32) -> Hash32 {
    key("program-entries", &[&instance.0])
}
pub fn entry_key(instance: &Hash32, map: u8, k: &[u8]) -> Hash32 {
    grouped(
        entries_of(instance),
        key("program-entry", &[&instance.0, &[map], k]),
    )
}
fn notes_group(owner: &OwnerCommit) -> Hash32 {
    key("program-notes", &[&owner.0])
}
/// Id, and place in the table, of the `n`-th asset note of a
/// transaction.
pub fn note_id(owner: &OwnerCommit, tx: &[u8; 32], n: u32) -> Hash32 {
    grouped(
        notes_group(owner),
        key("program-note", &[tx, &n.to_le_bytes()]),
    )
}

// ---- reading, for nodes and wallets ----

fn group(store: &Store, g: Hash32) -> impl Iterator<Item = (&Hash32, &[u8])> {
    group_from(store, g, grouped(g, Hash32::ZERO))
}
fn group_from(store: &Store, g: Hash32, from: Hash32) -> impl Iterator<Item = (&Hash32, &[u8])> {
    let inside = move |k: &Hash32| k.0.iter().zip(&g.0).take(12).all(|(a, b)| a == b);
    store.from(&from).take_while(move |(k, _)| inside(k))
}
pub fn package(store: &Store, hash: &Hash32) -> Option<Vec<u8>> {
    let b = store.get(&package_key(hash))?;
    b.split_first().map(|(_, b)| b.to_vec())
}
pub fn info(store: &Store, hash: &Hash32) -> Option<Info> {
    store.read(&info_key(hash)).ok().flatten()
}
pub fn contract(store: &Store, id: &Hash32) -> Option<Contract> {
    store.read(id).ok().flatten()
}
/// The keys in a contract's terms: its parties, who may know nothing of it
/// yet.
pub fn parties(store: &Store, id: &Hash32) -> Vec<OwnerCommit> {
    fn keys(v: &Value, out: &mut BTreeSet<OwnerCommit>) {
        match v {
            Value::Key(k) => {
                out.insert(OwnerCommit(*k));
            }
            Value::Struct(l) | Value::List(l) => l.iter().for_each(|v| keys(v, out)),
            _ => {}
        }
    }
    let terms = || {
        let c = contract(store, id)?;
        let p = Package::from_bytes(&package(store, &c.package)?).ok()?;
        p.decode_values(&p.terms, &c.terms).ok()
    };
    let mut out = BTreeSet::new();
    terms().iter().flatten().for_each(|v| keys(v, &mut out));
    out.into_iter().collect()
}
pub fn asset(store: &Store, id: &Hash32) -> Option<AssetRecord> {
    store.read(&asset_key(id)).ok().flatten()
}
/// Unspent asset notes of an owner, with their ids, in their order.
pub fn notes_of(store: &Store, owner: &OwnerCommit) -> Vec<(Hash32, AssetNote)> {
    notes_after(store, owner, None).collect()
}
/// The same, one by one, those after the given id. For pages: anybody can
/// send notes to an address, so it may have very many.
pub fn notes_after<'a>(
    store: &'a Store,
    owner: &OwnerCommit,
    after: Option<Hash32>,
) -> impl Iterator<Item = (Hash32, AssetNote)> + 'a {
    let (owner, g) = (*owner, notes_group(owner));
    let start = grouped(g, Hash32::ZERO);
    let from = after.map_or(start, |a| a.max(start));
    group_from(store, g, from)
        .filter(move |(k, _)| after.is_none_or(|a| **k > a))
        .filter_map(|(k, b)| Some((*k, AssetNote::from_bytes(b).ok()?)))
        .filter(move |(_, n)| n.owner == owner)
}
/// Map entries of an instance.
pub fn entries(store: &Store, instance: &Hash32) -> Vec<MapEntry> {
    group(store, entries_of(instance))
        .filter_map(|(_, b)| MapEntry::from_bytes(b).ok())
        .filter(|e| e.instance == *instance)
        .collect()
}
