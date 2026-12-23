//! The wallet's side of the private pool.
//!
//! The wallet asks for every payment of the pool, never for "its own", so
//! a node cannot tell which ones matter to it. The pool's record on chain
//! holds a running hash over all of them. The wallet takes nothing in
//! before its own hash is the same, so a node that leaves out, reorders or
//! alters a payment is found out.
use crate::error::{Result, WalletError};
use crate::model::*;
use crate::words::random;
use bhram_core::{Address, Amount, Decode, Encode, GenesisHash, Tx, TxIn, TxOut};
use bhram_private::body::{self, Compact, MIN_POOL_FEE_MICRO};
use bhram_private::state::Meta;
use bhram_private::{PoolAddress, PoolError, PoolWallet, SpendingKey, Terms};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

pub const FEE: u64 = MIN_POOL_FEE_MICRO;
/// Private notes one payment can use.
const MAX_NOTES: usize = 2;

/// Kept in the encrypted file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolState {
    /// `PoolWallet::to_bytes`, hex.
    #[serde(default)] pub saved: String,
    /// Payments of the pool taken in, and the block they were checked at.
    #[serde(default)] pub count: u64,
    #[serde(default)] pub height: u64,
    /// Those that touched this wallet. Time, height and, for incoming
    /// ones, the transaction id are as the node says; the amounts are not.
    #[serde(default)] pub history: Vec<TxFact>,
}

/// One payment as the node hands it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedItem { pub height: u64, pub time_ms: u64, pub tx: Id, pub raw: Vec<u8> }

/// The pool's proven record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record { pub height: u64, pub meta: Meta }

pub struct Pool { key: SpendingKey, genesis: GenesisHash, wallet: PoolWallet }

/// Payments being taken in, not checked yet.
pub struct Round { w: PoolWallet, known: BTreeMap<Id, u64>, fresh: Vec<TxFact>, last: u64, own: Vec<(Id, Vec<u8>)> }

impl Round {
    pub fn count(&self) -> u64 { self.w.payments() }
    pub fn add(&mut self, i: &FeedItem) -> Result<()> {
        if i.height < self.last { return Err(bad("private payments out of order")); }
        self.last = i.height;
        let c = Compact::from_bytes(&i.raw).map_err(|_| bad("a private payment that cannot be read"))?;
        self.w.apply_compact(&c);
        let gone: Vec<(Id, u64)> = c.nullifiers.iter().filter_map(|n| self.known.remove_entry(&Id(*n))).collect();
        let sent = gone.iter().map(|n| n.1).fold(0, u64::saturating_add);
        let mut received = 0u64;
        if self.w.notes().count() != self.known.len() {
            for n in self.w.notes() {
                if self.known.insert(Id(n.nullifier), n.secret.value).is_none() { received = received.saturating_add(n.secret.value); }
            }
        }
        if sent == 0 && received == 0 { return Ok(()); }
        // The same bytes are the same payment, whatever id is claimed.
        let id = self.own.iter().find(|(_, raw)| *raw == i.raw).map_or(i.tx, |(id, _)| *id);
        self.fresh.push(TxFact { id, height: i.height, time_ms: i.time_ms,
            kind: if sent > 0 { "private_send" } else { "private_received" }.into(),
            spent: gone.into_iter().map(|n| n.0).collect(), created: vec![], received: 0, sent: 0,
            private_received: received, private_sent: sent, fee: 0, contracts: vec![], with: vec![] });
        Ok(())
    }
}

/// Where private money goes.
pub enum Dest<'a> { Private(&'a str), Own, Public(&'a str) }

fn pool(e: PoolError) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn bad(w: &str) -> WalletError { WalletError::BadNode(w.into()) }
fn amount(v: u64) -> Result<Amount> { Amount::from_micro(v).map_err(|_| WalletError::BadAmount("more than can ever exist")) }

pub fn valid_address(a: &str) -> bool { a.parse::<PoolAddress>().is_ok() }

impl Pool {
    pub fn open(key: SpendingKey, genesis: GenesisHash, st: &PoolState, restored: Option<u64>) -> Self {
        // Damaged, missing or in an older form: read the pool again from the
        // start. The wait belongs to a restore and not to that.
        let saved = hex::decode(&st.saved).ok().map(Zeroizing::new)
            .and_then(|b| PoolWallet::from_bytes(&b, key.viewing_key().clone()).ok())
            .filter(|w| w.payments() == st.count);
        let mut wallet = saved.unwrap_or_else(|| match restored {
            None => PoolWallet::for_new_keys(key.viewing_key().clone()),
            Some(_) => PoolWallet::new(key.viewing_key().clone()),
        });
        if let Some(t) = restored.filter(|t| *t > 0) { wallet.restored_at(t); }
        Self { key, genesis, wallet }
    }
    pub fn address(&self) -> String { self.key.address().to_string() }
    pub fn count(&self) -> u64 { self.wallet.payments() }
    pub fn reload(&mut self, st: &PoolState, restored: Option<u64>) {
        if st.count != self.count() { *self = Self::open(self.key.clone(), self.genesis, st, restored); }
    }
    /// The first refresh after a restore has seen a block of this time.
    pub fn restored_at(&mut self, at_ms: u64) { self.wallet.restored_at(at_ms); }

    /// Private notes by nullifier, the one-time id a payment uses up.
    pub fn notes(&self) -> Vec<NoteFact> {
        self.wallet.notes().map(|n| NoteFact { id: Id(n.nullifier), value: n.secret.value, height: 0, lock: None,
            owner: None, proven: true }).collect()
    }

    /// For keys made after `record` was read: nothing earlier can be
    /// theirs, so reading starts there instead of at the first payment.
    pub fn start_at(&mut self, record: &Record, st: &mut PoolState) {
        self.wallet = PoolWallet::starting_at(self.key.viewing_key().clone(), &record.meta);
        self.write(st, record.height);
    }
    fn write(&self, st: &mut PoolState, height: u64) {
        st.saved = hex::encode(self.wallet.to_bytes().as_slice());
        st.count = self.count();
        st.height = height;
    }

    /// Start taking in payments. Nothing counts before `finish`.
    /// `mine`: this wallet's undecided transactions, as (id, bytes in hex).
    pub fn round<'a>(&self, height: u64, mine: impl Iterator<Item = (Id, &'a str)>) -> Round {
        let w = self.wallet.clone();
        Round { known: w.notes().map(|n| (Id(n.nullifier), n.secret.value)).collect(), w, fresh: Vec::new(), last: height,
            own: mine.filter_map(|(id, raw)| Some((id, compact_of(raw)?))).collect() }
    }

    /// Keep the round if, and only if, it is exactly what leads to the
    /// proven record.
    pub fn finish(&mut self, r: Round, record: &Record, st: &mut PoolState) -> Result<usize> {
        if r.last > record.height || !r.w.agrees(&record.meta) {
            return Err(bad("its list of private payments does not match the chain's record"));
        }
        self.wallet = r.w;
        let n = r.fresh.len();
        st.history.extend(r.fresh);
        let extra = st.history.len().saturating_sub(HISTORY_KEEP);
        st.history.drain(..extra);
        self.write(st, record.height);
        Ok(n)
    }

    /// Which notes pay `need`, fee included.
    pub fn choose(&self, need: u64, held: &BTreeSet<Id>) -> Result<Vec<NoteFact>> {
        let skip: BTreeSet<[u8; 32]> = held.iter().map(|i| i.0).collect();
        let free: Vec<NoteFact> = self.notes().into_iter().filter(|n| !held.contains(&n.id)).collect();
        let total = free.iter().map(|n| n.value).fold(0, u64::saturating_add);
        if total < need {
            return Err(WalletError::Insufficient { available: crate::amount::format(total), needed: crate::amount::format(need) });
        }
        let Some(c) = self.wallet.choose(amount(need)?, &skip) else {
            return Err(WalletError::TooManyNotes { max: crate::amount::format(self.max(held)) });
        };
        let ids: Vec<Id> = c.iter().map(|n| Id(n.nullifier)).collect();
        Ok(free.into_iter().filter(|n| ids.contains(&n.id)).collect())
    }

    /// Two smallest free notes, to be made one.
    pub fn smallest(&self, held: &BTreeSet<Id>) -> Result<Vec<NoteFact>> {
        let mut free: Vec<_> = self.wallet.notes().filter(|n| !held.contains(&Id(n.nullifier))).collect();
        // Both must lie in the same tree.
        free.sort_by_key(|n| (n.tree, n.secret.value, n.nullifier));
        let pair = free.windows(MAX_NOTES).filter(|w| matches!(w, [a, b] if a.tree == b.tree))
            .min_by_key(|w| w.iter().map(|n| n.secret.value).fold(0, u64::saturating_add))
            .ok_or_else(|| WalletError::NotAllowed("there is nothing to combine".into()))?;
        let ids: Vec<Id> = pair.iter().map(|n| Id(n.nullifier)).collect();
        Ok(self.notes().into_iter().filter(|n| ids.contains(&n.id)).collect())
    }

    /// The most one private payment can carry.
    pub fn max(&self, held: &BTreeSet<Id>) -> u64 {
        let mut by_tree: BTreeMap<u32, Vec<u64>> = Default::default();
        for n in self.wallet.notes().filter(|n| !held.contains(&Id(n.nullifier))) {
            by_tree.entry(n.tree).or_default().push(n.secret.value);
        }
        by_tree.values_mut().map(|v| {
            v.sort_unstable_by(|a, b| b.cmp(a));
            v.iter().take(MAX_NOTES).copied().fold(0, u64::saturating_add)
        }).max().unwrap_or(0).saturating_sub(FEE)
    }

    /// A payment out of private notes, proof included. Slow.
    pub fn sign(&self, notes: &[NoteFact], to: &Dest<'_>, value: u64, fee: u64, valid_until_ms: u64) -> Result<Signed> {
        let terms = Terms { network: self.genesis, fee: amount(fee)?, valid_until: valid_until_ms };
        let ids: Vec<[u8; 32]> = notes.iter().map(|n| n.id.0).collect();
        let entropy = Zeroizing::new(random::<32>()?);
        let private = |to: &PoolAddress| self.wallet.transfer(&self.key, &terms, to, amount(value)?, &ids, &entropy).map_err(pool);
        let tx = match to {
            Dest::Private(t) => private(&t.parse().map_err(|_| WalletError::BadAddress("not a private address".into()))?)?,
            Dest::Own => private(&self.key.address())?,
            Dest::Public(t) => {
                let owner = t.parse::<Address>().map_err(|e| WalletError::BadAddress(e.to_string()))?.commit();
                self.wallet.unshield(&self.key, &terms, vec![TxOut { value: amount(value)?, owner, lock: None }], &ids, &entropy)
                    .map_err(pool)?
            }
        };
        checked(&tx, &self.genesis, &ids)
    }
}

/// Move public notes into the pool, to this wallet's own private address.
/// The owner still has to sign.
pub fn shield(key: &SpendingKey, genesis: GenesisHash, inputs: Vec<TxIn>, change: Vec<TxOut>,
    value: u64, fee: u64, valid_until_ms: u64) -> Result<Tx> {
    let terms = Terms { network: genesis, fee: amount(fee)?, valid_until: valid_until_ms };
    bhram_private::shield(key, &terms, inputs, change, &key.address(), amount(value)?, &random()?).map_err(pool)
}

/// Our own work, read back with the rules every node uses.
fn checked(tx: &Tx, genesis: &GenesisHash, ids: &[[u8; 32]]) -> Result<Signed> {
    let bytes = tx.to_bytes();
    let tx = Tx::from_bytes(&bytes).map_err(|_| WalletError::Internal("the private payment cannot be read back"))?;
    tx.check(genesis).map_err(|_| WalletError::Internal("the private payment breaks a rule"))?;
    let (body, _) = body::parse(&tx).map_err(|_| WalletError::Internal("the private payment breaks a rule"))?;
    if ids.iter().any(|i| !body.nullifiers.contains(i)) { return Err(WalletError::Internal("it spends other notes")); }
    Ok(Signed { id: Id(tx.hash().0), bytes })
}

fn compact_of(raw: &str) -> Option<Vec<u8>> {
    let tx = Tx::from_bytes(&hex::decode(raw).ok()?).ok()?;
    Some(Compact::of(&body::parse(&tx).ok()?.0).to_bytes())
}

pub fn record(height: u64, value: &[u8]) -> Result<Record> {
    Ok(Record { height, meta: Meta::from_bytes(value).map_err(|_| bad("a pool record that cannot be read"))? })
}
