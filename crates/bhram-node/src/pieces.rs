//! The node's side of `bhram-keeper`: its blocks, its neighbours, and
//! when to look after the pieces of history.
use crate::shared::Shared;
use bhram_core::{Block, Decode, Hash32};
use bhram_keeper::{Blocks, Keeper, Peer, Peers, Shelf, ShelfError};
use bhram_ledger::duty::Challenge;
use bhram_net::{Handler, Network, Offence, PeerId};
use bhram_store::Store;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::runtime::Handle;

const FILE: &str = "pieces.redb";

pub struct Pieces {
    keeper: Keeper,
    /// Questions are answered on blocking threads; this leads back.
    rt: Handle,
    /// The last old epoch looked at.
    seen: Mutex<Option<(u64, Arc<Vec<Block>>)>>,
}
struct Own<'a>(&'a Store);
impl Blocks for Own<'_> {
    fn block(&self, h: u64) -> Option<Block> {
        let b = self.0.block(h).ok()??;
        Block::from_bytes(&b.block).ok()
    }
}
struct Near<'a>(Option<&'a Network>, &'a Handle);
impl Peers for Near<'_> {
    fn list(&self) -> Vec<Peer> {
        let peers = self.0.map(|n| n.peers()).unwrap_or_default();
        peers.iter().map(|p| *p.id.as_bytes()).collect()
    }
    fn ask(&self, peer: &Peer, question: &[u8]) -> Option<Vec<u8>> {
        let id = PeerId::from_bytes(peer).ok()?;
        self.1.block_on(self.0?.ask(id, question)).ok()
    }
    fn blame(&self, peer: &Peer) {
        if let (Some(n), Ok(id)) = (self.0, PeerId::from_bytes(peer)) {
            n.report(id, Offence::Forged);
        }
    }
}

impl Pieces {
    /// `dir` is the node's folder, `node` the secret that names it.
    pub fn open(dir: &Path, genesis: Hash32, node: &[u8; 32]) -> Result<Self, ShelfError> {
        let shelf = Shelf::open(&dir.join(FILE), &genesis)?;
        let me = *bhram_net::peer_id(node).as_bytes();
        Ok(Self {
            keeper: Keeper::new(shelf, &me, node),
            rt: Handle::current(),
            seen: Mutex::default(),
        })
    }
    /// Keep, make and fetch what is due, and drop the blocks but the
    /// newest `keep` whose pieces others have shown; 0 drops none.
    pub fn look_after(&self, s: &Shared, keep: u64) {
        let l = s.ledger();
        let below = match keep {
            0 => 0,
            n => l
                .height()
                .saturating_sub(n)
                .min(l.oldest_evidence_height()),
        };
        let near = Near(s.net(), &self.rt);
        loop {
            match self.keeper.step(&l, &Own(&s.store), &near, below) {
                Ok(r) => {
                    if r.gained > 0 || r.missing > 0 {
                        tracing::info!(gained = r.gained, missing = r.missing, "pieces of history");
                    }
                    match s.store.prune(r.droppable.min(below)) {
                        Ok(0) => {}
                        Ok(n) => tracing::info!(blocks = n, "old blocks dropped, pieces are kept"),
                        Err(e) => tracing::warn!(error = %e, "old blocks not dropped"),
                    }
                    // Without progress another round would do the same.
                    if !r.more || r.gained == 0 {
                        return;
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "pieces of history not looked after");
                    return;
                }
            }
        }
    }
    /// The answer to a stake's duty questions, and from now on this node
    /// keeps the pieces for that stake.
    pub fn duty_answer(&self, s: &Shared, c: &Challenge) -> Option<Vec<u8>> {
        if let Err(e) = self.keeper.keep_for(&[c.stake]) {
            tracing::warn!(error = %e, "no pieces are kept for this stake");
        }
        let near = Near(s.net(), &self.rt);
        c.answer(|q| self.keeper.prove(q, &Own(&s.store), &near))
    }
    /// A block this node dropped, put together again from pieces, without
    /// its raw proofs.
    pub fn old_block(&self, s: &Shared, height: u64) -> Option<Block> {
        let e = s.ledger().epoch_of(height)?;
        let at = usize::try_from(height.checked_sub(e.first_height)?).ok()?;
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, blocks)) = seen.as_ref().filter(|(first, _)| *first == e.first_height) {
            return blocks.get(at).cloned();
        }
        let near = Near(s.net(), &self.rt);
        let blocks = Arc::new(self.keeper.blocks(&e, &near).ok()??);
        let b = blocks.get(at).cloned();
        *seen = Some((e.first_height, blocks));
        b
    }
}

/// Answers what neighbours ask between consensus messages.
pub struct Answers(pub Arc<Shared>);
impl Handler for Answers {
    fn answer(&self, _: PeerId, question: &[u8]) -> Option<Vec<u8>> {
        let p = self.0.pieces()?;
        p.keeper.answer(question, &Near(self.0.net(), &p.rt))
    }
}
