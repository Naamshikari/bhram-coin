//! State that the voting thread, the network and the API all look at.
use crate::app::record;
use crate::pool::{used, Added, Entry, Pool, Refusal, Used};
use crate::modules;
use crate::warnings;
use bhram_core::*;
use std::result::Result;
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_ledger::{Error as LedgerError, Genesis, Ledger, ModuleId, Parent, ValidatorSet};
use bhram_consensus::sync::verify_run;
use bhram_ledger::Module;
use bhram_net::Network;
use bhram_private::error::PoolError;
use crate::modules::is_disagreement;
use bhram_private::module::PrivatePool;
use bhram_private::state::is_spent;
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
    /// Why a payment that had been checked and waited here cannot happen.
    /// The id leaves out signatures and proof, so a copy with bad ones must
    /// never get in here: it would block the good one. Only payments that
    /// passed `Ledger::check_tx` do. An entry only refuses; every payment is
    /// checked in full, again, by each block that takes it.
    refused: Mutex<LruCache<TxHash, String>>,
    net: OnceLock<Network>,
    pieces: OnceLock<crate::pieces::Pieces>,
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

const TWICE: &str = "another waiting payment already spends these coins";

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

/// The state after the newest stored block: a saved state if there is a
/// good one, then every later block run again.
pub fn rebuild(genesis: &Genesis, store: &Store) -> Result<Ledger, OpenError> {
    let mut ledger = modules::new_ledger(genesis).map_err(chain)?;
    if let Some((h, bytes)) = store.checkpoint()? {
        let block = store.block(h)?.map(|b| Block::from_bytes(&b.block));
        match block {
            Some(Ok(b)) => match Ledger::restore_with(genesis, modules::all(), &bytes, &b.header) {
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
        let b = Block::from_bytes(&b.block).map_err(chain)?;
        ledger
            .apply_block(&b, Parent::Proven)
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
    waiting: Vec<Block>,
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
        self.waiting.push(Block::from_bytes(block).map_err(|e| e.to_string())?);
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
            .filter(|_| run.first().is_some_and(|b| b.header.height == next))
            .ok_or("the block does not follow the one before")?;
        let headers: Vec<_> = run.iter().map(|b| b.header.clone()).collect();
        verify_run(&self.ledger.genesis_hash(), &set, &commit, &headers)
            .map_err(|e| e.to_string())?;
        for b in &run {
            let own = (b.header.height == commit.height).then_some(&commit);
            let (next, receipt) = self.ledger.after_block(b, Parent::Proven).map_err(|e| e.to_string())?;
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
    Final { height: u64 },
    /// Not possible in the present state. Honest nodes can disagree
    /// about that for a moment.
    Refused(String),
    /// Broken in itself: bad signature, bad shape, another network, a false
    /// proof. It was so at every height, so no honest node passes it on.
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
            refused: Mutex::new(LruCache::new(
                NonZeroUsize::new(20_000).unwrap_or(NonZeroUsize::MIN),
            )),
            net: OnceLock::new(),
            pieces: OnceLock::new(),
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
    pub fn keep_pieces(&self, p: crate::pieces::Pieces) {
        let _ = self.pieces.set(p);
    }
    pub fn pieces(&self) -> Option<&crate::pieces::Pieces> {
        self.pieces.get()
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
    pub fn refusal(&self, h: &TxHash) -> Option<String> {
        locked(&self.refused).get(h).cloned()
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
            return done(Taken::Final { height });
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
        // Before the proof is checked: that costs far more.
        if self.pool().room_for(&tx, &used(&tx)).is_err() {
            return done(Taken::Refused(TWICE.into()));
        }
        let ledger = self.ledger();
        match ledger.check_tx(&tx) {
            Ok(()) => {}
            Err(LedgerError::UnknownNote(id)) => {
                // Final in between: ask again.
                if let Ok(Some((height, _))) = self.store.find_tx(&hash.0) {
                    return done(Taken::Final { height });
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
            Err(LedgerError::Proof(why)) => return done(Taken::Broken(why)),
            // Some of these rules depend on the last block, which differs
            // between honest nodes.
            Err(LedgerError::Core(e)) => {
                return done(match tx.check(&ledger.genesis_hash()) {
                    Err(e) => Taken::Broken(e.to_string()),
                    Ok(()) => Taken::Refused(e.to_string()),
                })
            }
            Err(e) => {
                if is_disagreement(&e) {
                    self.dispute(&tx);
                }
                return done(Taken::Refused(e.to_string()));
            }
        }
        let added = self.pool().add(tx, quiet);
        done(match added {
            Ok(Added::New | Added::Published) => {
                self.poke();
                Taken::Pending { new: true }
            }
            Ok(Added::Known) => Taken::Pending { new: false },
            Err(Refusal::Conflict) => {
                Taken::Refused(TWICE.into())
            }
            Err(Refusal::Full) => Taken::Full,
        })
    }

    /// The two verifiers of the private pool, or of the self-naming note,
    /// disagree about this payment. The proof of that goes to everyone;
    /// once it is in a block, the pool, or the arming of notes, stops at
    /// every node alike.
    pub fn dispute(&self, payment: &Tx) {
        tracing::error!(payment = %payment.hash(), "the two verifiers of a private proof disagree");
        let about = Dispute::about(payment)
            .or_else(|| bhram_selfname::second::Dispute::about(payment, &bhram_selfname::state::RealProofs));
        let Some(tx) = about else {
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
    pub fn became_final(&self, block: &Block, ledger: &Ledger) {
        *self
            .ledger
            .write()
            .unwrap_or_else(PoisonError::into_inner) = ledger.clone();
        self.warn(ledger);
        let mut gone: Vec<(Entry, String)> = Vec::new();
        let stop = modules::pool_stop(ledger);
        let private = ledger.module_store(ModuleId::PrivatePool);
        if let Some(s) = stop.filter(|s| s.height == ledger.height()) {
            modules::tell_pool_stop(&s);
        }
        {
            let mut pool = self.pool();
            for tx in &block.txs {
                pool.remove(&tx.hash());
            }
            // Waiting payments that can no longer happen.
            for e in pool.all() {
                let late = e.tx.valid_until_ms != 0 && e.tx.valid_until_ms < ledger.time_ms().saturating_add(MIN_BLOCK_MS);
                let spent = e.used.iter().any(|u| match u {
                    Used::Note(n) => ledger.note(n).is_none(),
                    Used::Private(n) => private.is_some_and(|s| is_spent(s, n)),
                    Used::Notice(..) => false,
                });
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

// Real proofs: the prover checks itself in debug builds, for minutes.
#[cfg(all(test, not(debug_assertions)))]
mod tests {
    use super::*;
    use bhram_ledger::GenesisValidator;
    use bhram_private::state::{meta, ANCHOR_MS};
    use bhram_private::{body, shield, PoolWallet, SpendingKey, Terms, FEE_STEPS};
    use bhram_store::Options;

    struct Net {
        voter: KeyPair,
        chain: ChainSecret,
        genesis: Genesis,
        last: Option<Commit>,
    }
    impl Net {
        fn new() -> Self {
            let voter = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
            let chain = voter.leader_chain(0, 1);
            let genesis = Genesis {
                time_ms: 1_800_000_000_000,
                epoch_ms: 3_600_000,
                validators: vec![GenesisValidator {
                    keys: voter.public().clone(),
                    chain: *chain.public(),
                    owner: voter.commit(),
                }],
                modules: modules::versions(),
                zone: None,
                outside: 0,
            };
            Self { voter, chain, genesis, last: None }
        }
        fn node(&self) -> (tempfile::TempDir, Shared) {
            let dir = tempfile::tempdir().unwrap();
            let o = Options { reserve_bytes: 0, ..Options::default() };
            let s = Store::open(dir.path(), NETWORK_ID, self.genesis.hash().0, o).unwrap();
            (dir, Shared::open(self.genesis.clone(), s, None, false).unwrap())
        }
        /// These payments and no others become final, a minute later.
        fn block(&mut self, s: &Shared, txs: &[Tx]) {
            let l = s.ledger();
            let (h, id) = (l.height() + 1, self.genesis.hash());
            let time = l.time_ms().max(self.genesis.time_ms) + ANCHOR_MS;
            let kept = self.last.as_ref().map(|c| c.split().0);
            let reveal = self.chain.reveal(h).unwrap();
            let who = self.voter.commit();
            let block = l.build_block(time, who, reveal, None, kept, txs);
            let (b, refused) = block.unwrap();
            assert!(refused.is_empty(), "{refused:?}");
            let b = b.unwrap();
            let vote = Vote::sign(&self.voter, &id, VoteKind::Precommit, h, 0, Some(b.hash()), None);
            self.last = Some(Commit::from_votes(h, 0, b.hash(), [vote.unwrap()]).unwrap());
            let (next, _) = l.after_block(&b, Parent::Proven).unwrap();
            s.became_final(&b, &next);
        }
    }

    /// The way of private payments through a node's waiting room: one per
    /// note, gone when the note is spent by another, and only a false proof
    /// counts against who sent it.
    #[test]
    fn private_payments_wait_one_per_note_and_only_a_false_proof_is_broken() {
        let mut net = Net::new();
        let id = net.genesis.hash();
        let (_a, node) = net.node();
        let amt = |v| Amount::from_micro(v).unwrap();
        let person = KeyPair::from_seed(&[9; 32], KeyRole::Wallet).unwrap();
        let words = Mnemonic::from_entropy(&[3; 32]).unwrap();
        let key = SpendingKey::from_mnemonic(&words, "", 0);
        let start = net.genesis.time_ms;
        let end = |s: &Shared| s.ledger().time_ms().max(start) + 600_000;
        let gift = |s: &Shared, n| {
            let gift = Payload::Faucet { to: person.commit(), amount: amt(50_000_000), nonce: n };
            let mut t = Tx::new(id, gift, vec![], vec![], Amount::ZERO, end(s));
            t.sign(&person).unwrap();
            t
        };
        let first = gift(&node, 0);
        net.block(&node, &[first]);
        let terms = |s: &Shared, fee| Terms::at(id, amt(fee), s.ledger().time_ms());
        let note = node.ledger().notes_of(&person.commit())[0].clone();
        let change = TxOut { value: amt(39_990_000), owner: person.commit(), lock: None };
        let input = TxIn { note: note.id, unlock: Unlock::Key };
        let mut into = shield(&key, &terms(&node, FEE_STEPS[0]), vec![input], vec![change], &key.address(), amt(10_000_000), &[1; 32]).unwrap();
        into.sign(&person).unwrap();
        assert!(matches!(node.take(&into.to_bytes(), false).1, Taken::Pending { new: true }));
        let mut wallet = PoolWallet::for_new_keys(key.viewing_key().clone());
        wallet.apply(&body::parse(&into).unwrap().0);
        net.block(&node, &[into]);
        net.block(&node, &[]);
        let record = meta(node.ledger().module_store(ModuleId::PrivatePool).unwrap()).unwrap();
        assert!(wallet.settle(&record));
        let own: Vec<_> = wallet.ready().map(|n| n.nullifier).collect();
        let pay = |fee, v| {
            wallet.transfer(&key, &terms(&node, fee), &key.address(), amt(v), &own, &[2; 32]).unwrap()
        };
        let (one, two, more) = (pay(FEE_STEPS[0], 1), pay(FEE_STEPS[0], 2), pay(FEE_STEPS[1], 3));

        // A false proof is false for everybody. A good payment is refused by
        // a node that is behind, and that is nobody's fault.
        let mut lie = one.clone();
        lie.proof = two.proof.clone();
        assert!(matches!(node.take(&lie.to_bytes(), false).1, Taken::Broken(_)));
        let (_b, behind) = Net::new().node();
        for t in [&one, &more] {
            let got = behind.take(&t.to_bytes(), false).1;
            assert!(matches!(got, Taken::Refused(_)), "{got:?}");
        }

        assert!(matches!(node.take(&one.to_bytes(), false).1, Taken::Pending { new: true }));
        assert!(matches!(node.take(&two.to_bytes(), false).1, Taken::Refused(_)));
        assert!(matches!(node.take(&more.to_bytes(), false).1, Taken::Pending { new: true }));
        assert!(node.pool().get(&one.hash()).is_none(), "the higher step took its place");
        let plain = gift(&node, 1);
        assert!(matches!(node.take(&plain.to_bytes(), false).1, Taken::Pending { new: true }));
        // Another leader took `two`: `more` can never happen and must go.
        net.block(&node, &[two]);
        assert!(node.pool().get(&more.hash()).is_none());
        assert!(node.pool().get(&plain.hash()).is_some());
        assert!(matches!(node.take(&more.to_bytes(), false).1, Taken::Refused(_)));
    }
}
