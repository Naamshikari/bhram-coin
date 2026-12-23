//! What the engine needs from the rest of a node.

use crate::wire::Sealed;
use bhram_core::{Amount, CoreError};
use bhram_core::{
    Block, BlockHash, ChainSecret, Commit, GenesisHash, Hash32, HybridSig, KeyPair, LeaderChain,
    OutsideValue, OwnerCommit, Payload, SigPurpose, Tx, TxHash, Vote, VoteKind,
};
use bhram_ledger::outside::Source;
use bhram_ledger::{Genesis, Ledger, Parent, Receipt, ValidatorSet};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Holds a validator's private keys. The engine asks for each vote once
/// and never for two different votes of one step; a signer may refuse
/// (`None`) and the node then simply abstains.
pub trait Signer {
    fn id(&self) -> OwnerCommit;
    #[allow(clippy::too_many_arguments)]
    fn sign_vote(
        &mut self,
        genesis: &GenesisHash,
        kind: VoteKind,
        height: u64,
        round: u32,
        block: Option<BlockHash>,
        pol_round: Option<u32>,
    ) -> Option<Vote>;
    fn sign_probe(&mut self, digest: &[u8; 32]) -> Option<HybridSig>;
    /// The furthest height and round it was told of by `will_sign`, from a
    /// place that no backup of the node's data contains (the key store, a
    /// separate signer). `None` if it keeps no such record: the node is
    /// safe without it, but notices an old disk later.
    fn last_signed(&self) -> Option<(u64, u32)> {
        None
    }
    /// Told before every new vote. `true` once it is recorded for good;
    /// `false` if it cannot be: then there is no vote.
    fn will_sign(&mut self, _height: u64, _round: u32) -> bool {
        true
    }
    /// The element of this leader chain for a block it leads.
    fn reveal(&mut self, chain: &LeaderChain, height: u64) -> Option<Hash32>;
}

/// May the result of an earlier run be used for this block, whose hash is
/// the same? The result depends on the state it ran on and on everything
/// in the block. The state is always the present tip: an [`App`] forgets
/// all results when it moves on. The hash is that of the header, which
/// names the contents by hash, signatures and proofs included, but the
/// bytes at hand may be others. So they are compared with the header
/// again; without this a forged body would borrow a good block's verdict.
pub fn same_as_run(block: &Block, parent: Parent<'_>) -> bool {
    let signed = match parent {
        Parent::Proven => true,
        Parent::Signed(None) => block.parent_commit.is_none(),
        Parent::Signed(Some(s)) => block.check_parent_sigs(s).is_ok(),
    };
    signed && block.check_shape().is_ok() && crate::wire::complete(block).is_ok()
}

/// A validator's own notice stays valid for one to two times as many
/// blocks. The node makes a new one while it is still due.
const NOTICE_LIFE_BLOCKS: u64 = 200;

type Chains = BTreeMap<(u32, u64), Arc<ChainSecret>>;

/// Keys in memory. Clones share the leader chains they have made.
#[derive(Clone)]
pub struct KeySigner {
    pub key: Arc<KeyPair>,
    chains: Arc<Mutex<Chains>>,
}
impl KeySigner {
    pub fn new(key: Arc<KeyPair>) -> Self {
        Self {
            key,
            chains: Arc::default(),
        }
    }
    /// Make the secrets of a chain: a million hashes, seconds on a slow
    /// computer. Call it before the validator first leads, not while it
    /// does.
    pub fn chain(&self, number: u32, first_height: u64) -> Arc<ChainSecret> {
        let id = (number, first_height);
        // A poisoned lock only means another thread stopped while it
        // looked at the map; the map itself is whole.
        let look = || self.chains.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = look().get(&id) {
            return c.clone();
        }
        let made = Arc::new(self.key.leader_chain(number, first_height));
        look().insert(id, made.clone());
        made
    }
    /// The registration to send now, if the present chain nears its end.
    pub fn renewal(&self, ledger: &Ledger) -> Option<Tx> {
        let (number, first) = ledger.chain_due(&self.key.commit())?;
        let payload = Payload::RegisterChain {
            validator: self.key.commit(),
            chain: *self.chain(number, first).public(),
        };
        self.free_tx(ledger, payload)
    }
    /// The catch-up to send now, if this validator has not led for so
    /// long that its next element would soon be too far from its last.
    pub fn catch_up(&self, ledger: &Ledger) -> Option<Tx> {
        let (chain, height) = ledger.catch_up_due(&self.key.commit())?;
        let secret = self.chain(chain.number, chain.first_height);
        let payload = Payload::ChainCatchUp {
            validator: self.key.commit(),
            height,
            value: secret.reveal(height).ok()?,
        };
        self.free_tx(ledger, payload)
    }
    fn free_tx(&self, ledger: &Ledger, payload: Payload) -> Option<Tx> {
        let genesis = ledger.genesis_hash();
        // In steps, so that asking again soon gives the same transaction
        // and not another one beside it in every waiting room.
        let step = ledger.height().div_euclid(NOTICE_LIFE_BLOCKS);
        let until = step.saturating_add(2).saturating_mul(NOTICE_LIFE_BLOCKS);
        let mut tx = Tx::new(genesis, payload, vec![], vec![], Amount::ZERO, until);
        tx.sign(&self.key).ok()?;
        ledger.check_tx(&tx).ok()?;
        Some(tx)
    }
}
impl Signer for KeySigner {
    fn id(&self) -> OwnerCommit {
        self.key.commit()
    }
    fn sign_vote(
        &mut self,
        genesis: &GenesisHash,
        kind: VoteKind,
        height: u64,
        round: u32,
        block: Option<BlockHash>,
        pol_round: Option<u32>,
    ) -> Option<Vote> {
        Vote::sign(&self.key, genesis, kind, height, round, block, pol_round).ok()
    }
    fn sign_probe(&mut self, digest: &[u8; 32]) -> Option<HybridSig> {
        self.key.sign(SigPurpose::Handshake, digest).ok()
    }
    fn reveal(&mut self, chain: &LeaderChain, height: u64) -> Option<Hash32> {
        let secret = self.chain(chain.number, chain.first_height);
        (secret.public() == chain)
            .then(|| secret.reveal(height).ok())
            .flatten()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tip {
    pub height: u64,
    pub hash: BlockHash,
    pub time_ms: u64,
}

/// The ledger as the engine sees it.
pub trait App {
    fn genesis_hash(&self) -> GenesisHash;
    fn tip(&self) -> Tip;
    fn validators_at(&self, height: u64) -> Option<Arc<ValidatorSet>>;
    /// Is there anything to put in a block?
    fn has_work(&self) -> bool;
    /// A block after the tip, or `None` if there is nothing to put in it
    /// and it is too early for a heartbeat.
    fn propose(
        &mut self,
        proposer: OwnerCommit,
        reveal: Hash32,
        time_ms: u64,
    ) -> Result<Option<Sealed>, String>;
    /// The chain this validator reveals from if it leads the next block.
    fn leader_chain(&self, who: &OwnerCommit) -> Option<LeaderChain>;
    /// Is this a valid next block? Runs it completely.
    fn check(&mut self, block: &Block, parent: Parent<'_>) -> bool;
    /// Store block and commit durably, as one write, then move to the
    /// state after it. An error means the node must stop. No commit: it
    /// came from a peer that had dropped it, and a later one is proof.
    fn commit(&mut self, block: &Block, commit: Option<&Commit>) -> Result<(), String>;
    /// Commits of old blocks may be gone, but never for good stretches:
    /// from any height the next one that is left must come within
    /// [`crate::wire::MAX_SYNC_BLOCKS`] blocks and half of
    /// `MAX_BLOCK_BYTES`, and the last commit of every validator set
    /// stays. Otherwise peers cannot sync from here.
    fn stored(&self, height: u64) -> Option<(Arc<Block>, Option<Commit>)>;
    fn evidence(&mut self, a: Vote, b: Vote);
}

/// Final blocks on disk. `save` stores both or neither and is durable
/// when it returns; everything else a node knows can be rebuilt from
/// these and the genesis file.
pub trait BlockStore {
    fn height(&self) -> u64;
    fn load(&self, height: u64) -> Option<(Arc<Block>, Option<Commit>)>;
    fn save(&mut self, block: &Block, commit: Option<&Commit>) -> Result<(), String>;
}

/// Waiting transactions.
pub trait TxSource {
    fn has_any(&self) -> bool;
    /// The value of an outside beacon, fetched and checked earlier; must
    /// answer at once. Asked only if the genesis file names that source.
    fn outside(&self, _source: Source, _round: u64) -> Option<Hash32> {
        None
    }
    /// Best first, about this many bytes.
    fn candidates(&self, max_bytes: usize) -> Vec<Tx>;
    fn add(&mut self, tx: Tx);
    fn refused(&mut self, tx: &TxHash);
    /// A block became final. `ledger` is the state after it.
    fn on_final(&mut self, block: &Block, receipt: &Receipt, ledger: &Ledger);
}

/// The real thing: `Ledger` plus storage plus waiting transactions.
pub struct LedgerApp<B, T> {
    pub ledger: Ledger,
    pub store: B,
    pub txs: T,
    /// States after blocks already run at this height, so a block is
    /// executed once however often it is proposed.
    ready: BTreeMap<BlockHash, (Ledger, Receipt)>,
}

impl<B: BlockStore, T: TxSource> LedgerApp<B, T> {
    /// Rebuild the state from the stored blocks. A crash between storing
    /// a block and moving to its state heals here.
    pub fn open(genesis: &Genesis, store: B, txs: T) -> Result<Self, String> {
        let ledger = Ledger::genesis(genesis).map_err(|e| e.to_string())?;
        Self::resume(ledger, store, txs)
    }

    /// Same, starting from a verified snapshot (`Ledger::restore`).
    pub fn resume(mut ledger: Ledger, store: B, txs: T) -> Result<Self, String> {
        for h in ledger.height() + 1..=store.height() {
            let (b, _) = store.load(h).ok_or("a stored block is missing")?;
            ledger
                .apply_block(&b, Parent::Proven)
                .map_err(|e| format!("stored block {h}: {e}"))?;
        }
        if store.height() < ledger.height() {
            return Err("the snapshot is ahead of the stored blocks".into());
        }
        Ok(Self {
            ledger,
            store,
            txs,
            ready: BTreeMap::new(),
        })
    }
}

impl<B: BlockStore, T: TxSource> App for LedgerApp<B, T> {
    fn genesis_hash(&self) -> GenesisHash {
        self.ledger.genesis_hash()
    }
    fn tip(&self) -> Tip {
        Tip {
            height: self.ledger.height(),
            hash: self.ledger.tip(),
            time_ms: self.ledger.time_ms(),
        }
    }
    fn validators_at(&self, height: u64) -> Option<Arc<ValidatorSet>> {
        self.ledger.validators_at(height)
    }
    fn has_work(&self) -> bool {
        self.txs.has_any()
    }
    fn leader_chain(&self, who: &OwnerCommit) -> Option<LeaderChain> {
        self.ledger.leader_chain(who)
    }
    fn propose(
        &mut self,
        proposer: OwnerCommit,
        reveal: Hash32,
        time_ms: u64,
    ) -> Result<Option<Sealed>, String> {
        let last = match self.ledger.height() {
            0 => None,
            h => match self.store.load(h).ok_or("the last block is missing")?.1 {
                Some(c) => Some(c),
                // Stopped in the middle of a run. The next block from
                // the others brings the commit; until then it cannot lead.
                None => return Ok(None),
            },
        };
        let (kept, sigs) = last.map(|c| c.split()).unzip();
        let outside = self
            .ledger
            .outside_round(time_ms)
            .and_then(|(s, round, _)| {
                let value = self.txs.outside(s, round)?;
                Some(OutsideValue {
                    source: s as u8,
                    round,
                    value,
                })
            });
        let candidates = self.txs.candidates(bhram_core::params::MAX_BLOCK_BYTES);
        let (block, refused) = self
            .ledger
            .build_block(time_ms, proposer, reveal, outside, kept, &candidates)
            .map_err(|e| e.to_string())?;
        for (hash, _) in refused {
            self.txs.refused(&hash);
        }
        Ok(block.map(|block| Sealed { block, sigs }))
    }
    fn check(&mut self, block: &Block, parent: Parent<'_>) -> bool {
        let id = block.hash();
        if self.ready.contains_key(&id) {
            return same_as_run(block, parent);
        }
        match self.ledger.after_block(block, parent) {
            Ok(next) => {
                // At most a few blocks compete at one height; a flood of
                // proposals must not fill memory.
                if self.ready.len() >= 8 {
                    self.ready.pop_first();
                }
                self.ready.insert(id, next);
                true
            }
            Err(_) => false,
        }
    }
    fn commit(&mut self, block: &Block, commit: Option<&Commit>) -> Result<(), String> {
        let known = self.ready.remove(&block.hash());
        let (next, receipt) = match known.filter(|_| same_as_run(block, Parent::Proven)) {
            Some(r) => r,
            None => self
                .ledger
                .after_block(block, Parent::Proven)
                .map_err(|e| format!("a final block does not apply: {e}"))?,
        };
        self.store.save(block, commit)?;
        self.ledger = next;
        self.ready.clear();
        self.txs.on_final(block, &receipt, &self.ledger);
        Ok(())
    }
    fn stored(&self, height: u64) -> Option<(Arc<Block>, Option<Commit>)> {
        self.store.load(height)
    }
    fn evidence(&mut self, a: Vote, b: Vote) {
        let build = || -> Result<Tx, CoreError> {
            Ok(Tx::new(
                self.ledger.genesis_hash(),
                Payload::evidence(a, b)?,
                vec![],
                vec![],
                Amount::ZERO,
                0,
            ))
        };
        if let Ok(tx) = build() {
            if self.ledger.check_tx(&tx).is_ok() {
                self.txs.add(tx);
            }
        }
    }
}

/// Blocks in memory, for tests and the simulator.
#[derive(Default, Clone)]
pub struct MemStore(pub Vec<(Arc<Block>, Option<Commit>)>);
impl BlockStore for MemStore {
    fn height(&self) -> u64 {
        self.0.len() as u64
    }
    fn load(&self, height: u64) -> Option<(Arc<Block>, Option<Commit>)> {
        self.0.get(height.checked_sub(1)? as usize).cloned()
    }
    fn save(&mut self, b: &Block, c: Option<&Commit>) -> Result<(), String> {
        if b.header.height != self.height() + 1 {
            return Err("not the next block".into());
        }
        self.0.push((Arc::new(b.clone()), c.cloned()));
        Ok(())
    }
}
