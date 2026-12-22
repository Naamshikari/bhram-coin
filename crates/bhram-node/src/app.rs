//! The step from "decided" to "stored": the only place that writes the
//! chain. A block, its certificate and every index go to disk as one
//! write, and only then does anyone see the new state.
use crate::modules;
use crate::shared::Shared;
use bhram_consensus::wal::WalStore;
use bhram_consensus::wire::Sealed;
use bhram_consensus::{App, Tip};
use bhram_core::encoding::put_list;
use bhram_core::params::MAX_BLOCK_BYTES;
use bhram_core::*;
use std::result::Result;
use bhram_ledger::{Ledger, Parent, PayoutReason, Receipt, ValidatorSet};
use bhram_store::{FinalBlock, Hash, Item};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;

/// Blocks between saved states: at most this many are run again after a
/// crash.
const CHECKPOINT_EVERY: u64 = 1_000;

pub struct NodeApp {
    pub ledger: Ledger,
    shared: Arc<Shared>,
    /// States after blocks already run at this height.
    ready: BTreeMap<BlockHash, (Ledger, Receipt)>,
}
impl NodeApp {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            ledger: shared.ledger(),
            shared,
            ready: BTreeMap::new(),
        }
    }
}

/// Everyone a note concerns, so each can find it by their own address.
fn parties(n: &Note) -> Vec<Hash> {
    let mut out = vec![n.owner.0];
    match &n.lock {
        Some(Lock::Hashlock { refund_to, .. }) => out.push(refund_to.0),
        Some(Lock::Allowance(a)) => out.push(a.spender.0),
        Some(Lock::MultiKey { members, .. }) => out.extend(members.iter().map(|m| m.0)),
        _ => {}
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// What the store keeps about one transaction or reward, for display.
pub struct Detail {
    pub spent: Vec<Note>,
    pub created: Vec<Note>,
    pub reward: Option<PayoutReason>,
}
impl Detail {
    fn to_bytes(&self) -> Vec<u8> {
        let mut o = vec![match self.reward {
            None => 0,
            Some(PayoutReason::Votes) => 1,
            Some(PayoutReason::Duty) => 2,
        }];
        put_list(&mut o, &self.spent);
        put_list(&mut o, &self.created);
        o
    }
    pub fn read(b: &[u8]) -> Option<Self> {
        let mut r = Reader::new(b);
        let reward = match r.u8().ok()? {
            0 => None,
            1 => Some(PayoutReason::Votes),
            _ => Some(PayoutReason::Duty),
        };
        Some(Self {
            reward,
            spent: r.list(1 << 16, "notes").ok()?,
            created: r.list(1 << 16, "notes").ok()?,
        })
    }
}

/// Turn a final block and what it did into one store record.
pub fn record(
    block: &Block,
    commit: Option<&Commit>,
    receipt: &Receipt,
    before: &Ledger,
    after: &Ledger,
) -> FinalBlock {
    let h = block.header.height;
    let (old, new) = (before.validators_at(h), after.validators_at(h.saturating_add(1)));
    let mut f = FinalBlock {
        height: block.header.height,
        hash: block.hash().0,
        block: block.to_bytes(),
        commit: commit.map(Encode::to_bytes),
        next_set: new.filter(|n| Some(n) != old.as_ref()).map(|n| n.to_bytes()),
        ..FinalBlock::default()
    };
    let mut push = |id: Hash, is_tx: bool, d: Detail| {
        let i = u32::try_from(f.items.len()).unwrap_or(u32::MAX);
        let mut touched = Vec::new();
        for n in &d.spent {
            for p in parties(n) {
                f.notes_spent.push((p, n.id.0));
                touched.push((p, i));
            }
        }
        for n in &d.created {
            for p in parties(n) {
                f.notes_created.push((p, n.id.0));
                touched.push((p, i));
            }
        }
        touched.sort_unstable();
        touched.dedup();
        f.touched.extend(touched);
        f.items.push(Item {
            id,
            is_tx,
            detail: d.to_bytes(),
        });
    };
    for t in &receipt.txs {
        push(
            t.hash.0,
            true,
            Detail {
                spent: t.spent.clone(),
                created: t.created.clone(),
                reward: None,
            },
        );
    }
    for p in receipt.epoch.iter().flat_map(|e| &e.payouts) {
        push(
            p.note.id.0,
            false,
            Detail {
                spent: vec![],
                created: vec![p.note.clone()],
                reward: Some(p.reason),
            },
        );
    }
    f
}

impl App for NodeApp {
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
        self.shared.pool().has_public()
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
            h => match self.stored(h).ok_or("the last block is missing")?.1 {
                Some(c) => Some(c),
                // Stopped in the middle of a run from a peer; the next
                // block brings the commit.
                None => return Ok(None),
            },
        };
        let (kept, sigs) = last.map(|c| c.split()).unzip();
        let candidates = self.shared.pool().candidates(MAX_BLOCK_BYTES);
        // No outside beacon is fetched yet; a block without its value is
        // valid and the draw then rests on the leaders' own values.
        let (block, refused) = self
            .ledger
            .build_block(time_ms, proposer, reveal, None, kept, &candidates)
            .map_err(|e| e.to_string())?;
        for (hash, why) in refused {
            // Some only did not fit this block (a per-block limit): they
            // stay. Those that fail on their own are refused for good.
            let alone = candidates.iter().find(|t| t.hash() == hash);
            if alone.is_none_or(|t| self.ledger.check_tx(t).is_err()) {
                self.shared.refuse(&hash, why.to_string());
            }
        }
        Ok(block.map(|block| Sealed { block, sigs }))
    }
    fn check(&mut self, block: &Block, parent: Parent<'_>) -> bool {
        let id = block.hash();
        if self.ready.contains_key(&id) {
            return true;
        }
        match self.ledger.after_block(block, parent) {
            Ok(next) => {
                while self.ready.len() >= 8 {
                    self.ready.pop_first();
                }
                self.ready.insert(id, next);
                true
            }
            Err(e) => {
                tracing::info!(height = block.header.height, error = %e, "proposed block refused");
                false
            }
        }
    }
    fn commit(&mut self, block: &Block, commit: Option<&Commit>) -> Result<(), String> {
        let (next, receipt) = match self.ready.remove(&block.hash()) {
            Some(r) => r,
            None => self
                .ledger
                .after_block(block, Parent::Proven)
                .map_err(|e| format!("a final block does not apply: {e}"))?,
        };
        let mut f = record(block, commit, &receipt, &self.ledger, &next);
        f.index = modules::index(&self.shared.store, block, &next).map_err(|e| e.to_string())?;
        if next.height().is_multiple_of(CHECKPOINT_EVERY) {
            f.checkpoint = Some(next.snapshot());
        }
        self.shared.store.append(&f).map_err(|e| {
            self.shared.storage_failed(&e);
            e.to_string()
        })?;
        self.ledger = next;
        self.ready.clear();
        self.shared.became_final(block, &self.ledger);
        Ok(())
    }
    fn stored(&self, height: u64) -> Option<(Arc<Block>, Option<Commit>)> {
        let b = self.shared.store.block(height).ok()??;
        Some((
            Arc::new(Block::from_bytes(&b.block).ok()?),
            match b.commit {
                Some(c) => Some(Commit::from_bytes(&c).ok()?),
                None => None,
            },
        ))
    }
    fn evidence(&mut self, a: Vote, b: Vote) {
        let Ok(payload) = Payload::evidence(a, b) else {
            return;
        };
        let g = self.ledger.genesis_hash();
        let tx = Tx::new(g, payload, vec![], vec![], Amount::ZERO, 0);
        if self.ledger.check_tx(&tx).is_ok() {
            tracing::warn!("a validator voted twice; the proof goes into the next block");
            let raw = tx.to_bytes();
            let _ = self.shared.pool().add(tx, false);
            let _ = self.shared.net().map(|n| n.broadcast_tx(&raw));
        }
    }
}

/// The vote log on disk.
pub struct WalFile {
    path: PathBuf,
    file: Option<std::fs::File>,
}
impl WalFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path, file: None }
    }
    fn open(&mut self) -> io::Result<&mut std::fs::File> {
        if self.file.is_none() {
            let f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?;
            sync_dir(&self.path);
            self.file = Some(f);
        }
        self.file.as_mut().ok_or(io::ErrorKind::NotFound.into())
    }
}
/// Make a new or renamed file survive power loss. Windows does this by
/// itself and has no such call.
fn sync_dir(path: &std::path::Path) {
    #[cfg(unix)]
    if let Some(d) = path.parent().and_then(|d| std::fs::File::open(d).ok()) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}
impl WalStore for WalFile {
    fn read(&mut self) -> io::Result<Vec<u8>> {
        match std::fs::read(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
            r => r,
        }
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.open()?.write_all(bytes)
    }
    fn sync(&mut self) -> io::Result<()> {
        self.open()?.sync_data()
    }
    fn replace(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file = None;
        bhram_net::write_atomic(&self.path, bytes)?;
        sync_dir(&self.path);
        Ok(())
    }
}
