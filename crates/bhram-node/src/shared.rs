//! State that the voting thread, the network and the API all look at.
use crate::app::record;
use crate::pool::{Added, Entry, Pool, Refusal};
use crate::modules;
use crate::warnings;
use bhram_core::*;
use std::collections::HashMap;
use std::result::Result;
use crate::ballots::Ballots;
use bhram_consensus::Stored;
use bhram_ledger::{
    Beside, Error as LedgerError, Genesis, Ledger, Parent, Receipt, RecordBody, ValidatorSet,
};
use std::sync::Arc;
use bhram_consensus::sync::verify_run;
use bhram_ledger::Module;
use bhram_net::Network;
use bhram_private::error::PoolError;
use bhram_private::module::{is_disagreement, PrivatePool};
use bhram_private::Dispute;
use bhram_store::{Store, StoreError};
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use tokio::sync::mpsc;

/// Why the node stopped taking part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    DiskFull,
    Failed(String),
}
/// What the voting thread last said about itself.
#[derive(Clone, Debug, Default)]
pub struct Voting {
    pub asking_peers: bool,
    /// It signs nothing up to one round past this place, nor in round 0
    /// of the height after it.
    pub mute: (u64, Option<u32>),
    pub round: u32,
}

impl Voting {
    /// Would it vote now, while `height` is being decided?
    pub fn may_sign(&self, height: u64) -> bool {
        let (h, r) = self.mute;
        match height.checked_sub(h) {
            None => false,
            Some(0) => u64::from(self.round) > r.map_or(0, |r| u64::from(r).saturating_add(1)),
            Some(1) => self.round > 0,
            Some(_) => true,
        }
    }
}

pub struct Shared {
    pub genesis: Genesis,
    pub store: Store,
    /// Cheap to clone: the maps inside are shared.
    ledger: RwLock<Ledger>,
    pool: Mutex<Pool>,
    ballots: Mutex<Ballots>,
    refused: Mutex<LruCache<TxHash, String>>,
    /// Payments a record booked, as they were sent. In memory only.
    signed: Mutex<LruCache<TxHash, Arc<Tx>>>,
    net: OnceLock<Network>,
    pub feed: crate::events::Feed,
    pub trouble: Mutex<Option<Trouble>>,
    pub voting: Mutex<Voting>,
    pub voter: Option<OwnerCommit>,
    /// The last warnings in the log: of the lock, and of the own bond in
    /// this epoch.
    warned: Mutex<(Option<bhram_rpc::LockNotice>, Option<u64>)>,
    /// Tells the voting thread that there is something new.
    wake: OnceLock<mpsc::Sender<()>>,
}

fn for_private_pool(tx: &Tx) -> bool {
    matches!(&tx.payload, Payload::Module { kind, .. } if PrivatePool.kinds().contains(kind))
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub enum OpenError {
    Store(StoreError),
    Chain(String),
}
impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(e) => e.fmt(f),
            Self::Chain(e) => write!(f, "the stored chain is damaged: {e}"),
        }
    }
}
impl std::error::Error for OpenError {}
impl From<StoreError> for OpenError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}
fn chain(e: impl std::fmt::Display) -> OpenError {
    OpenError::Chain(e.to_string())
}

/// What a final block needs beside it.
fn with(body: Option<Arc<RecordBody>>) -> Beside {
    Beside {
        body,
        ..Beside::default()
    }
}

/// The state after the newest stored block: a saved state if there is a
/// good one, then every later block run again.
pub fn rebuild(genesis: &Genesis, store: &Store) -> Result<Ledger, OpenError> {
    let mut ledger = modules::new_ledger(genesis).map_err(chain)?;
    if let Some((h, bytes)) = store.checkpoint()? {
        let block = store.block(h)?.map(|b| Stored::read(&b.block));
        match block {
            Some(Ok((b, _))) => match Ledger::restore_with(genesis, modules::all(), &bytes, &b.header) {
                Ok(l) => ledger = l,
                Err(e) => tracing::warn!(error = %e, "saved state not used, replaying blocks"),
            },
            _ => tracing::warn!("saved state without its block, replaying"),
        }
    }
    let tip = store.tip()?.map_or(0, |t| t.height);
    let from = ledger.height().saturating_add(1);
    if tip >= from {
        tracing::info!(from, to = tip, "running stored blocks");
    }
    for h in from..=tip {
        let b = store
            .block(h)?
            .ok_or_else(|| chain(format!("block {h} is missing")))?;
        let (b, body) = Stored::read(&b.block).map_err(chain)?;
        ledger
            .apply_block(&b, Parent::Proven, &with(body))
            .map_err(|e| chain(format!("block {h}: {e}")))?;
    }
    Ok(ledger)
}

/// Takes blocks in order, verifies them against the state before and
/// stores them: the same rules as for blocks from the network. Used for
/// restoring a backup. Blocks without a certificate of their own wait
/// for the next one that has it and proves them all.
pub struct Import<'a> {
    ledger: Ledger,
    store: &'a Store,
    waiting: Vec<(Block, Option<Arc<RecordBody>>)>,
}
impl<'a> Import<'a> {
    pub fn new(ledger: Ledger, store: &'a Store) -> Self {
        Self {
            ledger,
            store,
            waiting: Vec::new(),
        }
    }
    pub fn push(&mut self, block: &[u8], commit: Option<&[u8]>) -> Result<(), String> {
        self.waiting.push(Stored::read(block).map_err(|e| e.to_string())?);
        let Some(commit) = commit else {
            if u64::try_from(self.waiting.len()).is_ok_and(|n| n >= bhram_store::COMMIT_EVERY) {
                return Err("too many blocks in a row without a certificate".into());
            }
            return Ok(());
        };
        let commit = Commit::from_bytes(commit).map_err(|e| e.to_string())?;
        let run = std::mem::take(&mut self.waiting);
        let next = self.ledger.height().saturating_add(1);
        let set = self
            .ledger
            .validators_at(next)
            .filter(|_| run.first().is_some_and(|(b, _)| b.header.height == next))
            .ok_or("the block does not follow the one before")?;
        let headers: Vec<_> = run.iter().map(|(b, _)| b.header.clone()).collect();
        verify_run(&self.ledger.genesis_hash(), &set, &commit, &headers)
            .map_err(|e| e.to_string())?;
        for (b, body) in &run {
            let own = (b.header.height == commit.height).then_some(&commit);
            let (next, receipt) = self.ledger.after_block(b, Parent::Proven, &with(body.clone())).map_err(|e| e.to_string())?;
            let mut f = record(b, own, &receipt, &self.ledger, &next);
            f.index = modules::index(self.store, b, &next).map_err(|e| e.to_string())?;
            self.store.append(&f).map_err(|e| e.to_string())?;
            self.ledger = next;
        }
        Ok(())
    }
    /// Nothing may be left over.
    pub fn finish(self) -> Result<Ledger, String> {
        if self.waiting.is_empty() {
            Ok(self.ledger)
        } else {
            Err("the last block has no certificate".into())
        }
    }
}

/// Answer to someone handing us a transaction.
#[derive(Debug)]
pub enum Taken {
    /// Waiting; `new` if it was not here before.
    Pending { new: bool },
    /// In this block, or by votes and in none yet.
    Final { height: Option<u64> },
    /// Not possible in the present state. Honest nodes can disagree
    /// about that for a moment.
    Refused(String),
    /// Broken in itself: bad signature, bad shape, another network.
    Broken(String),
    /// Depends on a payment that is still waiting.
    NotYet,
    Full,
}

impl Shared {
    pub fn open(
        genesis: Genesis,
        store: Store,
        voter: Option<OwnerCommit>,
        feed: bool,
    ) -> Result<Self, OpenError> {
        let ledger = rebuild(&genesis, &store)?;
        if let Some(s) = modules::pool_stop(&ledger) {
            modules::tell_pool_stop(&s);
        }
        Ok(Self {
            genesis,
            store,
            ledger: RwLock::new(ledger),
            pool: Mutex::default(),
            ballots: Mutex::default(),
            refused: Mutex::new(LruCache::new(
                NonZeroUsize::new(20_000).unwrap_or(NonZeroUsize::MIN),
            )),
            signed: Mutex::new(LruCache::new(
                NonZeroUsize::new(4_096).unwrap_or(NonZeroUsize::MIN),
            )),
            net: OnceLock::new(),
            feed: crate::events::Feed::new(feed),
            trouble: Mutex::default(),
            voting: Mutex::default(),
            voter,
            warned: Mutex::default(),
            wake: OnceLock::new(),
        })
    }
    pub fn connect(&self, net: Network, wake: mpsc::Sender<()>) {
        let _ = self.net.set(net);
        let _ = self.wake.set(wake);
    }
    pub fn net(&self) -> Option<&Network> {
        self.net.get()
    }
    pub fn ledger(&self) -> Ledger {
        self.ledger
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
    pub fn pool(&self) -> MutexGuard<'_, Pool> {
        locked(&self.pool)
    }
    pub fn ballots(&self) -> MutexGuard<'_, Ballots> {
        locked(&self.ballots)
    }
    pub fn refusal(&self, h: &TxHash) -> Option<String> {
        locked(&self.refused).get(h).cloned()
    }
    pub fn signed(&self, h: &TxHash) -> Option<Arc<Tx>> {
        locked(&self.signed).get(h).cloned()
    }
    pub fn refuse(&self, h: &TxHash, why: String) {
        self.pool().remove(h);
        locked(&self.refused).put(*h, why);
    }
    pub fn storage_failed(&self, e: &StoreError) {
        *locked(&self.trouble) = Some(match e {
            StoreError::DiskFull => Trouble::DiskFull,
            other => Trouble::Failed(other.to_string()),
        });
    }
    pub fn trouble(&self) -> Option<Trouble> {
        locked(&self.trouble).clone()
    }
    /// The validator set that decided a past height.
    pub fn set_at(&self, height: u64) -> Result<Option<ValidatorSet>, String> {
        if let Some(b) = self.store.set_at(height).map_err(|e| e.to_string())? {
            return ValidatorSet::from_bytes(&b)
                .map(Some)
                .map_err(|e| e.to_string());
        }
        let l = modules::new_ledger(&self.genesis).map_err(|e| e.to_string())?;
        Ok(l.validators_at(1).map(|s| s.as_ref().clone()))
    }
    pub fn poke(&self) {
        if let Some(w) = self.wake.get() {
            // A full queue means it is about to look anyway.
            let _ = w.try_send(());
        }
    }

    /// Check a transaction and put it in the waiting room. Takes about
    /// a millisecond; call it off the async threads.
    pub fn take(&self, raw: &[u8], quiet: bool) -> (Option<TxHash>, Taken) {
        let tx = match Tx::from_bytes(raw) {
            Ok(tx) => tx,
            Err(e) => return (None, Taken::Broken(format!("not a transaction: {e}"))),
        };
        let hash = tx.hash();
        let done = |t| (Some(hash), t);
        if let Ok(Some((height, _))) = self.store.find_tx(&hash.0) {
            return done(Taken::Final { height: Some(height) });
        }
        // Known already, whatever its signatures: the id covers
        // everything but them.
        let waiting = self.pool().get(&hash).map(|e| e.quiet);
        if waiting.is_some_and(|was_quiet| !was_quiet || quiet) {
            return done(Taken::Pending { new: false });
        }
        if let Some(why) = self.refusal(&hash) {
            return done(Taken::Refused(why));
        }
        let ledger = self.ledger();
        if self.ballots().is_paid(&hash).is_some() {
            return done(Taken::Final { height: None });
        }
        // From a wallet. What comes from others still has to be passed on, for
        // the vote to see both.
        if quiet && self.ballots().rival(&tx) {
            return done(Taken::Refused("another payment already spends these coins".into()));
        }
        match self.check(&ledger, &tx) {
            Ok(()) => {}
            Err(LedgerError::UnknownNote(id)) => {
                // Final in between: ask again.
                if let Ok(Some((height, _))) = self.store.find_tx(&hash.0) {
                    return done(Taken::Final { height: Some(height) });
                }
                let parent_waits = self
                    .pool()
                    .all()
                    .iter()
                    .any(|e| e.tx.output_notes().iter().any(|n| n.id == id));
                return done(if parent_waits {
                    Taken::NotYet
                } else {
                    Taken::Refused(LedgerError::UnknownNote(id).to_string())
                });
            }
            Err(LedgerError::Core(e)) => return done(Taken::Broken(e.to_string())),
            Err(e) => {
                if is_disagreement(&e) {
                    self.dispute(&tx);
                }
                return done(Taken::Refused(e.to_string()));
            }
        }
        let voted = (tx.last_epoch > 0).then(|| Arc::new(tx.clone()));
        let added = self.pool().add(tx, quiet);
        done(match added {
            Ok(Added::New | Added::Published) => {
                if let Some(tx) = voted {
                    let mut b = self.ballots();
                    b.add(&tx);
                    // Not before it left its quiet first leg.
                    if !quiet {
                        b.queue.push(tx);
                    }
                }
                self.poke();
                Taken::Pending { new: true }
            }
            Ok(Added::Known) => Taken::Pending { new: false },
            Err(Refusal::Conflict) => {
                Taken::Refused("another waiting payment already spends these coins".into())
            }
            Err(Refusal::Full) => Taken::Full,
        })
    }

    /// Every rule that can be asked now. A payment may stand on others that
    /// are final or waiting here.
    fn check(&self, l: &Ledger, tx: &Tx) -> Result<(), LedgerError> {
        let made = |n: &NoteId| self.ballots().made(n);
        let known = |n: &NoteId| l.note(n);
        match l.voted(tx, known) {
            Err(LedgerError::UnknownNote(_)) => l.check_payment(tx, &made, false).map(|_| ()),
            _ => l.check_tx(tx),
        }
    }

    /// The two verifiers of the private pool disagree about this
    /// payment. The proof of that goes to everyone; once it is in a
    /// block, the pool stops at every node alike.
    pub fn dispute(&self, payment: &Tx) {
        tracing::error!(payment = %payment.hash(), "the two verifiers of the private pool disagree");
        let Some(tx) = Dispute::about(payment) else {
            return;
        };
        if let Err(e) = self.ledger().check_tx(&tx) {
            tracing::error!(error = %e, "the dispute is not valid here");
            return;
        }
        let raw = tx.to_bytes();
        if self.pool().add(tx, false) == Ok(Added::New) {
            let _ = self.net().map(|n| n.broadcast_tx(&raw));
            self.poke();
        }
    }

    /// Into the log: news about the lock at once, the own bond once an
    /// epoch.
    fn warn(&self, l: &Ledger) {
        let mut w = locked(&self.warned);
        let lock = warnings::lock(l);
        if lock != w.0 {
            if let Some(n) = &lock {
                tracing::error!("{}", warnings::lock_text(n));
            }
            w.0 = lock;
        }
        if w.1 != Some(l.epoch()) {
            w.1 = Some(l.epoch());
            let need = self.voter.and_then(|v| crate::api::own_need(l, &v));
            if let Some(t) = need.as_ref().and_then(warnings::bond_text) {
                tracing::warn!("{t}");
            }
        }
    }

    /// Called right after a block is stored.
    pub fn became_final(&self, block: &Block, receipt: &Receipt, ledger: &Ledger) {
        *self
            .ledger
            .write()
            .unwrap_or_else(PoisonError::into_inner) = ledger.clone();
        self.warn(ledger);
        let mut gone: Vec<(Entry, String)> = Vec::new();
        let stop = modules::pool_stop(ledger);
        if let Some(s) = stop.filter(|s| s.height == ledger.height()) {
            modules::tell_pool_stop(&s);
        }
        {
            let mut pool = self.pool();
            for tx in &block.txs {
                pool.remove(&tx.hash());
            }
            let ballots = self.ballots();
            if !receipt.paid.is_empty() {
                let known: HashMap<TxHash, &Arc<Tx>> =
                    ballots.paid.iter().map(|t| (t.hash(), t)).collect();
                let mut signed = locked(&self.signed);
                for t in &receipt.paid {
                    let waits = || pool.get(&t.hash).map(|e| e.tx.clone());
                    if let Some(tx) = known.get(&t.hash).map(|t| (*t).clone()).or_else(waits) {
                        signed.put(t.hash, tx);
                    }
                    pool.remove(&t.hash);
                }
            }
            // Waiting payments that can no longer happen.
            for e in pool.all() {
                let late = (e.tx.valid_until != 0 && e.tx.valid_until <= ledger.height())
                    || (e.tx.last_epoch > 0 && e.tx.last_epoch < ledger.vote_epoch());
                let gone_note = |i: &TxIn| {
                    ledger.note(&i.note).is_none() && ballots.made(&i.note).is_none()
                };
                let spent = e.tx.inputs.iter().any(gone_note);
                let stopped = stop.is_some() && for_private_pool(&e.tx);
                if late || spent || stopped {
                    pool.remove(&e.hash);
                    let why = if late {
                        LedgerError::Expired.to_string()
                    } else if stopped {
                        PoolError::Stopped.to_string()
                    } else {
                        "its coins were spent by another payment".into()
                    };
                    gone.push((e, why));
                }
            }
        }
        let mut refused = locked(&self.refused);
        for (e, why) in gone {
            refused.put(e.hash, why);
        }
    }
}
