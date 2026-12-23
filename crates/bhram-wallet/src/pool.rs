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
use bhram_private::body::{self, Compact, FEE_STEPS};
use bhram_private::state::Meta;
use bhram_private::{PoolAddress, PoolError, PoolWallet, SpendingKey, Terms};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

/// The lowest fee; `PoolState::fee` is the present one.
pub const FEE: u64 = FEE_STEPS[0];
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
    /// The fee the chain asks for at that block.
    #[serde(default)] pub fee: u64,
}
impl PoolState {
    /// The same for every wallet, or the fee would tell them apart.
    pub fn fee(&self) -> u64 { self.fee.max(FEE) }
    /// What another payment of the same notes must pay to take the place of
    /// one that waits.
    pub fn fee_over(&self, waiting: u64) -> Result<u64> {
        FEE_STEPS.into_iter().find(|f| *f > waiting && *f >= self.fee())
            .ok_or(WalletError::NotAllowed("this payment already pays the highest fee; wait until it is through or its time is over".into()))
    }
}
/// The end of a private payment made now; no wallet chooses its own.
pub fn end_ms(chain_ms: u64) -> u64 { Terms::at(GenesisHash([0; 32]), Amount::ZERO, chain_ms).valid_until_ms() }
/// For comparing on both screens before a payment.
pub fn check_number(address: &str) -> Result<String> {
    address.parse::<PoolAddress>().map(|a| a.check_number()).map_err(|_| WalletError::BadAddress("not a private address".into()))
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
        // A module paid it in, so no transaction of the pool shows it. It
        // gets an id of its own, or two of them would look like one.
        let id = if id == Id([0; 32]) { Id(bhram_core::hash::tagged_hash("wallet-pool-deposit", &[&self.w.payments().to_le_bytes(), &i.raw])) } else { id };
        self.fresh.push(TxFact { id, height: i.height, time_ms: i.time_ms, refused: false, inside: 0,
            kind: if sent > 0 { "private_send" } else { "private_received" }.into(),
            spent: gone.into_iter().map(|n| n.0).collect(), created: vec![], received: 0, sent: 0,
            private_received: received, private_sent: sent, fee: 0, contracts: vec![], with: vec![] });
        Ok(())
    }
}

/// Where private money goes.
pub enum Dest<'a> { Private(&'a str), Own, Public(&'a str) }

fn pool(e: PoolError) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn soon() -> WalletError { WalletError::NotAllowed("some of this private money arrived a moment ago; it can be used in about a minute".into()) }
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
        self.write(st, record);
    }
    fn write(&self, st: &mut PoolState, record: &Record) {
        st.saved = hex::encode(self.wallet.to_bytes().as_slice());
        st.count = self.count();
        st.height = record.height;
        st.fee = record.meta.fee().micro();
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
    pub fn finish(&mut self, mut r: Round, record: &Record, st: &mut PoolState) -> Result<usize> {
        if r.last > record.height || !r.w.settle(&record.meta) {
            return Err(bad("its list of private payments does not match the chain's record"));
        }
        self.wallet = r.w;
        let n = r.fresh.len();
        st.history.extend(r.fresh);
        let extra = st.history.len().saturating_sub(HISTORY_KEEP);
        st.history.drain(..extra);
        self.write(st, record);
        Ok(n)
    }

    /// Which notes pay `need`, fee included.
    pub fn choose(&self, need: u64, fee: u64, held: &BTreeSet<Id>) -> Result<Vec<NoteFact>> {
        let skip: BTreeSet<[u8; 32]> = held.iter().map(|i| i.0).collect();
        let free: Vec<NoteFact> = self.notes().into_iter().filter(|n| !held.contains(&n.id)).collect();
        let sum = |l: &mut dyn Iterator<Item = u64>| l.fold(0, u64::saturating_add);
        let total = sum(&mut free.iter().map(|n| n.value));
        if total < need {
            return Err(WalletError::Insufficient { available: crate::amount::format(total), needed: crate::amount::format(need) });
        }
        if sum(&mut self.wallet.ready().filter(|n| !skip.contains(&n.nullifier)).map(|n| n.secret.value)) < need { return Err(soon()); }
        let Some(c) = self.wallet.choose(amount(need)?, &skip) else {
            return Err(WalletError::TooManyNotes { max: crate::amount::format(self.max(held, fee)) });
        };
        let ids: Vec<Id> = c.iter().map(|n| Id(n.nullifier)).collect();
        Ok(free.into_iter().filter(|n| ids.contains(&n.id)).collect())
    }

    /// Two smallest free notes, to be made one.
    pub fn smallest(&self, held: &BTreeSet<Id>) -> Result<Vec<NoteFact>> {
        let mut free: Vec<_> = self.wallet.ready().filter(|n| !held.contains(&Id(n.nullifier))).collect();
        // Both must lie in the same tree.
        free.sort_by_key(|n| (n.tree, n.secret.value, n.nullifier));
        let pair = free.windows(MAX_NOTES).filter(|w| matches!(w, [a, b] if a.tree == b.tree))
            .min_by_key(|w| w.iter().map(|n| n.secret.value).fold(0, u64::saturating_add))
            .ok_or_else(|| WalletError::NotAllowed("there is nothing to combine".into()))?;
        let ids: Vec<Id> = pair.iter().map(|n| Id(n.nullifier)).collect();
        Ok(self.notes().into_iter().filter(|n| ids.contains(&n.id)).collect())
    }

    /// The most one private payment can carry.
    pub fn max(&self, held: &BTreeSet<Id>, fee: u64) -> u64 {
        let mut by_tree: BTreeMap<u32, Vec<u64>> = Default::default();
        for n in self.wallet.ready().filter(|n| !held.contains(&Id(n.nullifier))) {
            by_tree.entry(n.tree).or_default().push(n.secret.value);
        }
        by_tree.values_mut().map(|v| {
            v.sort_unstable_by(|a, b| b.cmp(a));
            v.iter().take(MAX_NOTES).copied().fold(0, u64::saturating_add)
        }).max().unwrap_or(0).saturating_sub(fee)
    }

    /// A payment out of private notes, proof included. Slow.
    pub fn sign(&self, notes: &[NoteFact], to: &Dest<'_>, value: u64, fee: u64, chain_ms: u64) -> Result<Signed> {
        let terms = Terms::at(self.genesis, amount(fee)?, chain_ms);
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
    value: u64, fee: u64, chain_ms: u64) -> Result<Tx> {
    let terms = Terms::at(genesis, amount(fee)?, chain_ms);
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
