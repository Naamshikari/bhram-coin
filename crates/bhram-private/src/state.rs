//! The pool's part of the ledger: tree frontier, recent roots, spent
//! nullifiers and the turnstile balance, as plain records in a key-value
//! store. Deterministic; no clock, no randomness.
//!
//! Order of use for one transaction: [`check`] (cheap), [`verify`] (the
//! proof), [`apply`] (writes). Nothing is written before the proof holds.

use crate::body::{self, Body, Moves};
use crate::circuit::DEPTH;
use crate::error::PoolError;
use crate::hash::Digest;
use crate::proof;
use crate::tree::{empty, Frontier};
use bhram_core::hash::tagged_hash;
use bhram_core::params::SUPPLY_CAP_MICRO;
use bhram_core::{CoreError, Decode, Encode, Hash32, Reader, Tx};

/// How many past roots are accepted: one per block that changed the
/// pool, so at least an hour and a half at full speed.
pub const ROOT_WINDOW: u32 = 4096;

pub trait Store {
    fn get(&self, key: &Hash32) -> Option<&[u8]>;
    fn put(&mut self, key: Hash32, value: Vec<u8>) -> Result<(), PoolError>;
    fn delete(&mut self, key: &Hash32);
}

/// The one record that is not a set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Meta {
    pub tree: u32,
    pub frontier: Frontier,
    /// Money in the pool: everything paid in less everything paid out.
    pub balance: u64,
    /// Roots recorded so far.
    pub roots: u64,
    /// The last root recorded.
    pub last_root: Digest,
}
impl Encode for Meta {
    fn encode(&self, o: &mut Vec<u8>) {
        self.tree.encode(o);
        self.frontier.count.encode(o);
        for d in &self.frontier.left {
            o.extend_from_slice(d);
        }
        o.extend_from_slice(&self.frontier.root);
        self.balance.encode(o);
        self.roots.encode(o);
        o.extend_from_slice(&self.last_root);
    }
}
impl Decode for Meta {
    const MAX_BYTES: usize = 4 + 4 + 32 * (DEPTH + 2) + 16;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        let tree = r.u32()?;
        let count = r.u32()?;
        let mut left = [[0; 32]; DEPTH];
        for d in &mut left {
            *d = r.array()?;
        }
        Ok(Self {
            tree,
            frontier: Frontier {
                count,
                left,
                root: r.array()?,
            },
            balance: r.u64()?,
            roots: r.u64()?,
            last_root: r.array()?,
        })
    }
}

fn meta_key() -> Hash32 {
    Hash32(tagged_hash("pool-meta", &[]))
}
fn nullifier_key(n: &Digest) -> Hash32 {
    Hash32(tagged_hash("pool-nullifier", &[n]))
}
fn root_key(tree: u32, root: &Digest) -> Hash32 {
    Hash32(tagged_hash("pool-root", &[&tree.to_le_bytes(), root]))
}
fn ring_key(slot: u32) -> Hash32 {
    Hash32(tagged_hash("pool-ring", &[&slot.to_le_bytes()]))
}

pub fn meta(store: &impl Store) -> Result<Meta, PoolError> {
    match store.get(&meta_key()) {
        None => Ok(Meta::default()),
        Some(bytes) => Meta::from_bytes(bytes).map_err(|_| PoolError::State),
    }
}
pub fn is_spent(store: &impl Store, nullifier: &Digest) -> bool {
    store.get(&nullifier_key(nullifier)).is_some()
}
pub fn knows_root(store: &impl Store, tree: u32, root: &Digest) -> bool {
    // The empty tree holds no note, so it is always safe: a first deposit
    // has nothing else to point at.
    // The newest root is not on record until the next block begins.
    (tree == 0 && *root == empty()[DEPTH])
        || store.get(&root_key(tree, root)).is_some()
        || meta(store).is_ok_and(|m| m.tree == tree && m.frontier.root == *root)
}

/// Everything about a transaction that can be refused without looking at
/// the proof.
pub fn check(store: &impl Store, tx: &Tx) -> Result<(Body, Moves), PoolError> {
    let (body, moves) = body::parse(tx)?;
    if !knows_root(store, body.tree, &body.root) {
        return Err(PoolError::UnknownRoot);
    }
    if body.nullifiers.iter().any(|n| is_spent(store, n)) {
        return Err(PoolError::Spent);
    }
    balance_after(meta(store)?.balance, &moves)?;
    Ok((body, moves))
}

fn balance_after(balance: u64, moves: &Moves) -> Result<u64, PoolError> {
    balance
        .checked_add(moves.into_pool.micro())
        .filter(|b| *b <= SUPPLY_CAP_MICRO)
        .and_then(|b| b.checked_sub(moves.out_of_pool.micro()))
        .ok_or(PoolError::Turnstile)
}

/// The expensive part.
pub fn verify(tx: &Tx, body: &Body, moves: &Moves) -> Result<(), PoolError> {
    proof::verify(&body::statement(tx, body, moves), &body.proof)
}

/// Write the effects of a transaction that [`check`] and [`verify`]
/// accepted. Everything a transaction can cause to fail does so before
/// the first write; a store that cannot write is an error of the node.
pub fn apply(store: &mut impl Store, body: &Body, moves: &Moves) -> Result<(), PoolError> {
    if body.nullifiers[0] == body.nullifiers[1]
        || body.nullifiers.iter().any(|n| is_spent(store, n))
    {
        return Err(PoolError::Spent);
    }
    let mut m = meta(store)?;
    m.balance = balance_after(m.balance, moves)?;
    // Capacity is even and every transaction adds two, so both go into
    // the same tree.
    if m.frontier.is_full() {
        m.tree = m.tree.checked_add(1).ok_or(PoolError::State)?;
        m.frontier = Frontier::default();
    }
    if !body.commitments.iter().all(|c| m.frontier.append(*c)) {
        return Err(PoolError::State);
    }
    for n in &body.nullifiers {
        store.put(nullifier_key(n), Vec::new())?;
    }
    if m.frontier.is_full() {
        // The last root of a tree stays valid for ever: its notes can be
        // shown in no other.
        store.put(root_key(m.tree, &m.frontier.root), Vec::new())?;
    }
    store.put(meta_key(), m.to_bytes())?;
    Ok(())
}

/// Once per block, before its transactions: make the root the last block
/// left behind usable, and forget the one that leaves the window.
pub fn on_block(store: &mut impl Store) -> Result<(), PoolError> {
    let mut m = meta(store)?;
    if m.frontier.count == 0 || m.last_root == m.frontier.root {
        return Ok(());
    }
    let slot = ring_key((m.roots % u64::from(ROOT_WINDOW)) as u32);
    let old = store
        .get(&slot)
        .map(|b| <[u8; 32]>::try_from(b).map(Hash32))
        .transpose()
        .map_err(|_| PoolError::State)?;
    if let Some(old) = old {
        store.delete(&old);
    }
    if !m.frontier.is_full() {
        let key = root_key(m.tree, &m.frontier.root);
        store.put(key, Vec::new())?;
        store.put(slot, key.0.to_vec())?;
    } else {
        // Recorded for ever already; do not put it in the ring.
        store.delete(&slot);
    }
    m.last_root = m.frontier.root;
    m.roots = m.roots.checked_add(1).ok_or(PoolError::State)?;
    store.put(meta_key(), m.to_bytes())?;
    Ok(())
}

/// In memory, for wallets that follow the pool and for tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryStore(pub std::collections::BTreeMap<Hash32, Vec<u8>>);
impl Store for MemoryStore {
    fn get(&self, key: &Hash32) -> Option<&[u8]> {
        self.0.get(key).map(Vec::as_slice)
    }
    fn put(&mut self, key: Hash32, value: Vec<u8>) -> Result<(), PoolError> {
        self.0.insert(key, value);
        Ok(())
    }
    fn delete(&mut self, key: &Hash32) {
        self.0.remove(key);
    }
}
