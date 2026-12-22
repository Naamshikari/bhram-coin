//! What the engine needs from the rest of a node.

use bhram_core::{Amount, CoreError};
use bhram_core::{
    Block, BlockHash, Commit, GenesisHash, HybridSig, KeyPair, LotteryProof, OwnerCommit, Payload,
    SigPurpose, Tx, TxHash, Vote, VoteKind,
};
use bhram_ledger::{Genesis, Ledger, Receipt, ValidatorSet};
use std::collections::BTreeMap;
use std::sync::Arc;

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
    /// This validator's lottery value for a block it leads.
    fn lottery(&mut self, message: &[u8; 32]) -> Option<LotteryProof>;
}

/// Keys in memory.
pub struct KeySigner(pub Arc<KeyPair>);
impl Signer for KeySigner {
    fn id(&self) -> OwnerCommit {
        self.0.commit()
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
        Vote::sign(&self.0, genesis, kind, height, round, block, pol_round).ok()
    }
    fn sign_probe(&mut self, digest: &[u8; 32]) -> Option<HybridSig> {
        self.0.sign(SigPurpose::Handshake, digest).ok()
    }
    fn lottery(&mut self, message: &[u8; 32]) -> Option<LotteryProof> {
        self.0.lottery_prove(message).ok()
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
        lottery: LotteryProof,
        time_ms: u64,
    ) -> Result<Option<Block>, String>;
    /// What the leader of the next block proves its lottery value for.
    fn lottery_message(&self) -> [u8; 32];
    /// Is this a valid next block? Runs it completely.
    fn check(&mut self, block: &Block) -> bool;
    /// Store block and commit durably, as one write, then move to the
    /// state after it. An error means the node must stop.
    fn commit(&mut self, block: &Block, commit: &Commit) -> Result<(), String>;
    fn stored(&self, height: u64) -> Option<(Arc<Block>, Commit)>;
    fn evidence(&mut self, a: Vote, b: Vote);
}

/// Final blocks on disk. `save` stores both or neither and is durable
/// when it returns; everything else a node knows can be rebuilt from
/// these and the genesis file.
pub trait BlockStore {
    fn height(&self) -> u64;
    fn load(&self, height: u64) -> Option<(Arc<Block>, Commit)>;
    fn save(&mut self, block: &Block, commit: &Commit) -> Result<(), String>;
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
                .apply_block(&b)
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
    fn lottery_message(&self) -> [u8; 32] {
        self.ledger.lottery_message()
    }
    fn propose(
        &mut self,
        proposer: OwnerCommit,
        lottery: LotteryProof,
        time_ms: u64,
    ) -> Result<Option<Block>, String> {
        let last = match self.ledger.height() {
            0 => None,
            h => Some(self.store.load(h).ok_or("the last commit is missing")?.1),
        };
        let candidates = self.txs.candidates(bhram_core::params::MAX_BLOCK_BYTES);
        let (block, refused) = self
            .ledger
            .build_block(time_ms, proposer, lottery, last, &candidates)
            .map_err(|e| e.to_string())?;
        for (hash, _) in refused {
            self.txs.refused(&hash);
        }
        Ok(block)
    }
    fn check(&mut self, block: &Block) -> bool {
        let id = block.hash();
        if self.ready.contains_key(&id) {
            return true;
        }
        match self.ledger.after_block(block) {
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
    fn commit(&mut self, block: &Block, commit: &Commit) -> Result<(), String> {
        let (next, receipt) = match self.ready.remove(&block.hash()) {
            Some(r) => r,
            None => self
                .ledger
                .after_block(block)
                .map_err(|e| format!("a final block does not apply: {e}"))?,
        };
        self.store.save(block, commit)?;
        self.ledger = next;
        self.ready.clear();
        self.txs.on_final(block, &receipt, &self.ledger);
        Ok(())
    }
    fn stored(&self, height: u64) -> Option<(Arc<Block>, Commit)> {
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
pub struct MemStore(pub Vec<(Arc<Block>, Commit)>);
impl BlockStore for MemStore {
    fn height(&self) -> u64 {
        self.0.len() as u64
    }
    fn load(&self, height: u64) -> Option<(Arc<Block>, Commit)> {
        self.0.get(height.checked_sub(1)? as usize).cloned()
    }
    fn save(&mut self, b: &Block, c: &Commit) -> Result<(), String> {
        if b.header.height != self.height() + 1 {
            return Err("not the next block".into());
        }
        self.0.push((Arc::new(b.clone()), c.clone()));
        Ok(())
    }
}
