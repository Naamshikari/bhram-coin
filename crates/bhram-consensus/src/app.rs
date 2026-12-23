//! What the engine needs from the rest of a node.

use crate::wire::Sealed;
use bhram_core::{Amount, CoreError, Decode, Encode, Reader};
use bhram_core::{
    Block, BlockHash, ChainSecret, Commit, GenesisHash, Hash32, HybridSig, KeyPair, LeaderChain,
    OwnerCommit, Payload, SigPurpose, Tx, TxHash, Vote, VoteKind,
};
use bhram_ledger::{Beside, Genesis, Ledger, Parent, Receipt, RecordBody, ValidatorSet};
use crate::votes::Votes;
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
        let mut tx = Tx::new(genesis, payload, vec![], vec![], Amount::ZERO, 0);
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

/// A final block as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub block: Arc<Block>,
    /// What its record booked, if it has one.
    pub body: Option<Arc<RecordBody>>,
    pub commit: Option<Commit>,
}

impl Stored {
    /// Block and body one after the other: what a store keeps.
    pub fn block_bytes(block: &Block, body: Option<&RecordBody>) -> Vec<u8> {
        let mut o = block.to_bytes();
        if let Some(b) = body {
            b.encode(&mut o);
        }
        o
    }
    pub fn read(bytes: &[u8]) -> Result<(Block, Option<Arc<RecordBody>>), CoreError> {
        let r = &mut Reader::new(bytes);
        let block = Block::decode(r)?;
        let body = match &block.record {
            None => None,
            Some(note) => {
                let b = RecordBody::decode(r)?;
                if b.hash() != note.body {
                    return Err(CoreError::Rule("not the body of this record"));
                }
                Some(Arc::new(b))
            }
        };
        if r.remaining() != 0 {
            return Err(CoreError::Invalid("bytes after a block"));
        }
        Ok((block, body))
    }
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
    /// Is this a valid next block? Runs it completely. `body` comes with
    /// a final block, or from our own log of what we checked before;
    /// without it everything the block rests on has to be here.
    fn check(&mut self, block: &Block, parent: Parent<'_>, body: Option<Arc<RecordBody>>) -> bool;
    /// What followed from the record of a block that was checked.
    fn body(&self, block: &BlockHash) -> Option<Arc<RecordBody>>;
    /// Store block and commit durably, as one write, then move to the
    /// state after it. An error means the node must stop. No commit: it
    /// came from a peer that had dropped it, and a later one is proof.
    fn commit(&mut self, block: &Block, commit: Option<&Commit>) -> Result<(), String>;
    /// Commits of old blocks may be gone, but never for good stretches:
    /// from any height the next one that is left must come within
    /// [`crate::wire::MAX_SYNC_BLOCKS`] blocks and half of
    /// `MAX_BLOCK_BYTES`, and the last commit of every validator set
    /// stays. Otherwise peers cannot sync from here.
    fn stored(&self, height: u64) -> Option<Stored>;
    fn evidence(&mut self, a: Vote, b: Vote);
}

/// Final blocks on disk. `save` stores both or neither and is durable
/// when it returns; everything else a node knows can be rebuilt from
/// these and the genesis file.
pub trait BlockStore {
    fn height(&self) -> u64;
    fn load(&self, height: u64) -> Option<Stored>;
    fn save(&mut self, block: &Stored) -> Result<(), String>;
}

/// Waiting transactions.
pub trait TxSource {
    fn has_any(&self) -> bool;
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
    /// Payments by votes.
    pub votes: Votes,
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
            let s = store.load(h).ok_or("a stored block is missing")?;
            let beside = Beside {
                body: s.body,
                ..Beside::default()
            };
            ledger
                .apply_block(&s.block, Parent::Proven, &beside)
                .map_err(|e| format!("stored block {h}: {e}"))?;
        }
        if store.height() < ledger.height() {
            return Err("the snapshot is ahead of the stored blocks".into());
        }
        Ok(Self {
            votes: Votes::follow(&ledger),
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
        self.txs.has_any() || self.votes.has_work(&self.ledger)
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
            h => match self.store.load(h).ok_or("the last block is missing")?.commit {
                Some(c) => Some(c),
                // Stopped in the middle of a run. The next block from
                // the others brings the commit; until then it cannot lead.
                None => return Ok(None),
            },
        };
        let (kept, sigs) = last.map(|c| c.split()).unzip();
        let (beside, candidates) = self.votes.for_leader(
            &self.ledger,
            time_ms,
            self.txs.candidates(bhram_core::params::MAX_BLOCK_BYTES),
        );
        let (block, refused) = self
            .ledger
            .build_block(time_ms, proposer, reveal, kept, &candidates, &beside)
            .map_err(|e| e.to_string())?;
        for (hash, _) in refused {
            self.txs.refused(&hash);
        }
        Ok(block.map(|block| Sealed { block, sigs }))
    }
    fn check(&mut self, block: &Block, parent: Parent<'_>, body: Option<Arc<RecordBody>>) -> bool {
        let id = block.hash();
        if self.ready.contains_key(&id) {
            return true;
        }
        let known = match parent {
            Parent::Signed(_) => self.votes.beside(&self.ledger, block),
            Parent::Proven => Some(Beside {
                body,
                ..Beside::default()
            }),
        };
        let Some(beside) = known else { return false };
        match self.ledger.after_block(block, parent, &beside) {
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
        let (next, receipt) = self
            .ready
            .remove(&block.hash())
            .ok_or("a final block that was not checked")?;
        self.store.save(&Stored {
            block: Arc::new(block.clone()),
            body: receipt.body.clone(),
            commit: commit.cloned(),
        })?;
        self.ledger = next;
        self.ready.clear();
        self.votes.on_block(&self.ledger, block.record.is_some());
        self.txs.on_final(block, &receipt, &self.ledger);
        Ok(())
    }
    fn body(&self, block: &BlockHash) -> Option<Arc<RecordBody>> {
        self.ready.get(block)?.1.body.clone()
    }
    fn stored(&self, height: u64) -> Option<Stored> {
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
pub struct MemStore(pub Vec<Stored>);
impl BlockStore for MemStore {
    fn height(&self) -> u64 {
        self.0.len() as u64
    }
    fn load(&self, height: u64) -> Option<Stored> {
        self.0.get(height.checked_sub(1)? as usize).cloned()
    }
    fn save(&mut self, b: &Stored) -> Result<(), String> {
        if b.block.header.height != self.height() + 1 {
            return Err("not the next block".into());
        }
        self.0.push(b.clone());
        Ok(())
    }
}
