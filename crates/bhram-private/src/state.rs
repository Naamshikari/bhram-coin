//! The pool's part of the ledger: tree frontier, recent roots, spent
//! nullifiers and the turnstile balance, as plain records in a key-value
//! store. Deterministic; no clock, no randomness.
//!
//! Order of use for one transaction: [`check`] (cheap), then
//! [`Checked::verify`] (the proof), then [`apply`] (writes). Each step
//! takes what only the one before can make, so nothing reaches the tree
//! without its proof.
//!
//! The rule for the tree: a note commitment gets in either as the output
//! of a proven transaction, or through [`deposit_public`], which is told
//! the owner and a public value, computes the commitment itself and adds
//! exactly that value to the balance. Nothing here accepts a commitment
//! made elsewhere: its value would be known to nobody but its maker, and
//! could be more than was paid.

use crate::body::{self, Body, Compact, Moves, FEE_STEPS};
use crate::circuit::DEPTH;
use crate::error::PoolError;
use crate::hash::Digest;
use crate::second::{self, Accepted};
use crate::tree::{empty, Frontier};
use bhram_core::hash::tagged_hash;
use bhram_core::params::{MAX_TX_LIFE_MS, SUPPLY_CAP_MICRO};
use bhram_core::{Amount, CoreError, Decode, Encode, Hash32, Reader, Tx, TxHash};

/// The first block of each minute of block time makes the root before it
/// usable: the *anchor*. Payments can be made from no other root, so all
/// that are made within a minute show the same one, and none shows when its
/// wallet last looked.
pub const ANCHOR_MS: u64 = 60_000;
/// How many past anchors are accepted. With at most one a minute this is
/// more than the day a payment may wait.
pub const ROOT_WINDOW: u32 = 1536;
const _: () = assert!(ROOT_WINDOW as u64 * ANCHOR_MS > MAX_TX_LIFE_MS);
/// Payments ends lie on full hours.
pub const END_MS: u64 = 60 * 60 * 1_000;

/// Proven payments one block has room for.
pub const PAYMENTS_PER_BLOCK: u64 = 15;

/// The pool's rules, both verifiers included. Raise it with every change
/// of behaviour. A stop holds for the version that caused it and all before:
/// the corrected one runs again once the network's rules name it.
pub const VERSION: u16 = 5;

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
    /// The tree as payments are made from it now, see [`ANCHOR_MS`].
    pub anchor_tree: u32,
    pub anchor: Frontier,
    /// Payments so far, in all trees.
    pub payments: u64,
    /// Running hash of all of them, see [`body::Compact::chain`].
    pub feed: Digest,
    /// Which of [`FEE_STEPS`] payments made now should pay.
    pub fee_step: u8,
    /// Minute, height and number of payments when the anchor was last set.
    pub minute: u64,
    pub since_height: u64,
    pub since_payments: u64,
}
impl Meta {
    /// What every wallet pays now. Four times as much after a minute in
    /// which three quarters of the places were taken, a step less after one
    /// with under a quarter, so whoever wants to keep others out by taking
    /// all places pays 64 times the lowest fee for each of them.
    pub fn fee(&self) -> Amount {
        let step = FEE_STEPS.get(usize::from(self.fee_step));
        Amount::from_micro(*step.unwrap_or(&FEE_STEPS[0])).unwrap_or(Amount::ZERO)
    }
}
impl Encode for Frontier {
    fn encode(&self, o: &mut Vec<u8>) {
        self.count.encode(o);
        for d in self.left.iter().chain([&self.root]) {
            o.extend_from_slice(d);
        }
    }
}
impl Decode for Frontier {
    const MAX_BYTES: usize = 4 + 32 * (DEPTH + 1);
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        let mut f = Self {
            count: r.u32()?,
            ..Self::default()
        };
        for d in f.left.iter_mut().chain([&mut f.root]) {
            *d = r.array()?;
        }
        Ok(f)
    }
}
impl Encode for Meta {
    fn encode(&self, o: &mut Vec<u8>) {
        self.tree.encode(o);
        self.frontier.encode(o);
        self.balance.encode(o);
        self.roots.encode(o);
        self.anchor_tree.encode(o);
        self.anchor.encode(o);
        self.payments.encode(o);
        o.extend_from_slice(&self.feed);
        o.push(self.fee_step);
        self.minute.encode(o);
        self.since_height.encode(o);
        self.since_payments.encode(o);
    }
}
impl Decode for Meta {
    const MAX_BYTES: usize = 2 * (4 + Frontier::MAX_BYTES) + 6 * 8 + 32 + 1;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            tree: r.u32()?,
            frontier: Decode::decode(r)?,
            balance: r.u64()?,
            roots: r.u64()?,
            anchor_tree: r.u32()?,
            anchor: Decode::decode(r)?,
            payments: r.u64()?,
            feed: r.array()?,
            fee_step: r.u8()?,
            minute: r.u64()?,
            since_height: r.u64()?,
            since_payments: r.u64()?,
        })
    }
}

/// Written once, when the two verifiers disagreed about a proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    /// [`VERSION`] then.
    pub version: u16,
    pub height: u64,
    /// The transaction with the disputed proof.
    pub dispute: TxHash,
    pub accepted: Accepted,
}
impl Encode for Stop {
    fn encode(&self, o: &mut Vec<u8>) {
        self.version.encode(o);
        self.height.encode(o);
        o.extend_from_slice(&self.dispute.0);
        o.push(self.accepted as u8);
    }
}
impl Decode for Stop {
    const MAX_BYTES: usize = 2 + 8 + 32 + 1;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            version: r.u16()?,
            height: r.u64()?,
            dispute: TxHash(r.array()?),
            accepted: match r.u8()? {
                1 => Accepted::First,
                2 => Accepted::Second,
                _ => return Err(CoreError::Invalid("verifier")),
            },
        })
    }
}
/// Where the ledger keeps the [`Stop`]; no record while the pool runs.
pub fn stop_key() -> Hash32 {
    Hash32(tagged_hash("pool-stopped", &[]))
}
/// The stop in force, if any.
pub fn stopped(store: &impl Store) -> Result<Option<Stop>, PoolError> {
    let stop = store
        .get(&stop_key())
        .map(|b| Stop::from_bytes(b).map_err(|_| PoolError::State))
        .transpose()?;
    Ok(stop.filter(|s| s.version >= VERSION))
}
/// Refuses while the pool is stopped.
pub(crate) fn running(store: &impl Store) -> Result<(), PoolError> {
    match stopped(store)? {
        None => Ok(()),
        Some(_) => Err(PoolError::Stopped),
    }
}
/// Nothing goes in or out by proof any more. The rest of the ledger, the
/// tree and the balance stay as they are, and so do [`deposit_public`]
/// and [`on_block`], which rest on no proof.
#[cfg_attr(not(feature = "ledger"), allow(dead_code))]
pub(crate) fn stop(
    store: &mut impl Store,
    height: u64,
    dispute: TxHash,
    accepted: Accepted,
) -> Result<(), PoolError> {
    let stop = Stop {
        version: VERSION,
        height,
        dispute,
        accepted,
    };
    store.put(stop_key(), stop.to_bytes())
}

/// Where the ledger keeps the pool's [`Meta`] record. A wallet asks for
/// this record with a proof against a final header and compares it with
/// [`crate::PoolWallet::agrees`].
pub fn meta_key() -> Hash32 {
    Hash32(tagged_hash("pool-meta", &[]))
}
fn nullifier_key(n: &Digest) -> Hash32 {
    Hash32(tagged_hash("pool-nullifier", &[n]))
}
fn root_key(tree: u32, root: &Digest) -> Hash32 {
    Hash32(tagged_hash("pool-root", &[&tree.to_le_bytes(), root]))
}
fn deposit_key(number: u64) -> Hash32 {
    Hash32(tagged_hash("pool-deposit", &[&number.to_le_bytes()]))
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
pub(crate) fn mark_spent(store: &mut impl Store, number: &Digest) -> Result<(), PoolError> {
    store.put(nullifier_key(number), Vec::new())
}
pub fn knows_root(store: &impl Store, tree: u32, root: &Digest) -> bool {
    // The empty tree holds no note, so it is always safe: a first deposit
    // has nothing else to point at.
    (tree == 0 && *root == empty()[DEPTH]) || store.get(&root_key(tree, root)).is_some()
}

/// A transaction that passed [`check`]; its proof is still to be seen.
#[derive(Debug, Clone)]
pub struct Checked<'a> {
    tx: &'a Tx,
    body: Body,
    moves: Moves,
}
/// A transaction whose proof holds. Only [`Checked::verify`] makes one:
///
/// ```compile_fail,E0451
/// use bhram_private::{body::Moves, state::Verified, Compact};
/// use bhram_core::Amount;
/// fn forge(payment: Compact) -> Verified {
///     let none = Moves { into_pool: Amount::ZERO, out_of_pool: Amount::ZERO };
///     Verified { payment, moves: none }
/// }
/// ```
///
/// and nobody outside can put a commitment into a tree by hand:
///
/// ```compile_fail,E0624
/// bhram_private::tree::Frontier::default().append([7; 32]);
/// ```
#[derive(Debug, Clone)]
pub struct Verified {
    payment: Compact,
    moves: Moves,
}

/// Everything about a transaction that can be refused without looking at
/// the proof.
pub fn check<'a>(store: &impl Store, tx: &'a Tx) -> Result<Checked<'a>, PoolError> {
    running(store)?;
    let (body, moves) = body::parse(tx)?;
    if !knows_root(store, body.tree, &body.root) {
        return Err(PoolError::UnknownRoot);
    }
    if body.nullifiers.iter().any(|n| is_spent(store, n)) {
        return Err(PoolError::Spent);
    }
    balance_after(meta(store)?.balance, &moves)?;
    Ok(Checked { tx, body, moves })
}

impl Checked<'_> {
    pub fn moves(&self) -> Moves {
        self.moves
    }
    /// The expensive part: both verifiers.
    pub fn verify(self) -> Result<Verified, PoolError> {
        let statement = body::statement(self.tx, &self.body, &self.moves);
        second::verify(&statement, &body::proof(self.tx)?)?;
        Ok(Verified {
            payment: Compact::of(&self.body),
            moves: self.moves,
        })
    }
}

pub(crate) fn balance_after(balance: u64, moves: &Moves) -> Result<u64, PoolError> {
    balance
        .checked_add(moves.into_pool.micro())
        .filter(|b| *b <= SUPPLY_CAP_MICRO)
        .and_then(|b| b.checked_sub(moves.out_of_pool.micro()))
        .ok_or(PoolError::Turnstile)
}

/// Write the effects of a proven transaction. Everything a transaction
/// can cause to fail does so before the first write; a store that cannot
/// write is an error of the node.
pub fn apply(store: &mut impl Store, proven: &Verified) -> Result<(), PoolError> {
    let nullifiers = &proven.payment.nullifiers;
    if nullifiers[0] == nullifiers[1] || nullifiers.iter().any(|n| is_spent(store, n)) {
        return Err(PoolError::Spent);
    }
    add_leaves(store, &proven.payment, &proven.moves)?;
    for n in nullifiers {
        mark_spent(store, n)?;
    }
    Ok(())
}

/// Pay a public `value` into a private note, for other ledger modules (a
/// refund, for instance). `owner` is the owner part of an address and
/// `blinding` 24 bytes chosen by the receiver or taken from public data:
/// neither has to be secret, because spending takes the owner's keys and
/// the nullifier does not show which note was spent. The amount and the
/// owner part are visible to everyone.
///
/// The caller must move the same `value` into the pool's bucket. The
/// result is what nodes serve to wallets for this step.
#[cfg_attr(not(feature = "ledger"), allow(dead_code))]
pub(crate) fn deposit_public(
    store: &mut impl Store,
    owner: &Digest,
    value: Amount,
    blinding: &[u8; 24],
) -> Result<Compact, PoolError> {
    if value.is_zero() {
        return Err(PoolError::Rule("nothing is paid into the pool"));
    }
    let payment = Compact::public(owner, value, blinding);
    let moves = Moves {
        into_pool: value,
        out_of_pool: Amount::ZERO,
    };
    let number = meta(store)?.payments;
    add_leaves(store, &payment, &moves)?;
    let record = [owner.as_slice(), &value.micro().to_le_bytes(), blinding].concat();
    store.put(deposit_key(number), record)?;
    Ok(payment)
}
/// Payment `number` of the pool, counted from 0, if it is a public deposit.
/// No transaction of the pool shows it, so whoever lists the payments for
/// wallets looks here; one left out would stop every wallet from following.
pub fn public_deposit(store: &impl Store, number: u64) -> Option<Compact> {
    let (owner, rest) = store.get(&deposit_key(number))?.split_first_chunk()?;
    let (value, blinding) = rest.split_first_chunk()?;
    let value = Amount::from_micro(u64::from_le_bytes(*value)).ok()?;
    Some(Compact::public(owner, value, blinding.try_into().ok()?))
}

/// The only place that writes to the tree or the balance. Called for what
/// a proof has shown ([`apply`], [`crate::pay::enter`]) and for
/// [`deposit_public`].
pub(crate) fn add_leaves(
    store: &mut impl Store,
    payment: &Compact,
    moves: &Moves,
) -> Result<(), PoolError> {
    let mut m = meta(store)?;
    m.balance = balance_after(m.balance, moves)?;
    // Capacity is even and every step adds two, so both go into the same
    // tree.
    if m.frontier.is_full() {
        m.tree = m.tree.checked_add(1).ok_or(PoolError::State)?;
        m.frontier = Frontier::default();
    }
    if !payment.commitments.iter().all(|c| m.frontier.append(*c)) {
        return Err(PoolError::State);
    }
    m.payments = m.payments.checked_add(1).ok_or(PoolError::State)?;
    m.feed = payment.chain(&m.feed);
    if m.frontier.is_full() {
        // The last root of a tree stays valid for ever: its notes can be
        // shown in no other.
        store.put(root_key(m.tree, &m.frontier.root), Vec::new())?;
    }
    store.put(meta_key(), m.to_bytes())
}

/// Once per block, before its transactions. The first block of a minute
/// makes the present root the anchor, forgets the one that leaves the window
/// and sets the fee by how full the blocks since the last one were.
pub fn on_block(store: &mut impl Store, height: u64, time_ms: u64) -> Result<(), PoolError> {
    let mut m = meta(store)?;
    let minute = time_ms / ANCHOR_MS;
    if minute <= m.minute {
        return Ok(());
    }
    let room = height
        .saturating_sub(m.since_height)
        .saturating_mul(PAYMENTS_PER_BLOCK);
    let taken = m
        .payments
        .saturating_sub(m.since_payments)
        .saturating_mul(4);
    if taken >= room.saturating_mul(3) {
        m.fee_step = m.fee_step.saturating_add(1).min(FEE_STEPS.len() as u8 - 1);
    } else if taken < room {
        m.fee_step = m.fee_step.saturating_sub(1);
    }
    (m.minute, m.since_height, m.since_payments) = (minute, height, m.payments);
    if m.anchor_tree != m.tree || m.anchor != m.frontier {
        let slot = ring_key((m.roots % u64::from(ROOT_WINDOW)) as u32);
        let old = store
            .get(&slot)
            .map(|b| <[u8; 32]>::try_from(b).map(Hash32))
            .transpose()
            .map_err(|_| PoolError::State)?;
        if let Some(old) = old {
            store.delete(&old);
        }
        if m.frontier.is_full() {
            // Recorded for ever already; do not put it in the ring.
            store.delete(&slot);
        } else {
            let key = root_key(m.tree, &m.frontier.root);
            store.put(key, Vec::new())?;
            store.put(slot, key.0.to_vec())?;
        }
        (m.anchor_tree, m.anchor) = (m.tree, m.frontier.clone());
        m.roots = m.roots.checked_add(1).ok_or(PoolError::State)?;
    }
    store.put(meta_key(), m.to_bytes())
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

#[cfg(test)]
mod tests;
