//! The node's side of `bhram-keeper`: its blocks, its neighbours, and
//! when to look after the pieces of history.
use crate::shared::Shared;
use bhram_core::hash::tagged_hash;
use bhram_core::*;
use bhram_keeper::{Blocks, Keeper, Peer, Peers, Report, Shelf, ShelfError};
use bhram_ledger::checking::{self, CheckItem, CheckTask};
use bhram_ledger::duty::EpochRecord;
use bhram_ledger::Ledger;
use bhram_net::{Handler, Network, Offence, PeerId};
use bhram_store::Store;
use std::path::Path;
use std::result::Result;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::runtime::Handle;

const FILE: &str = "pieces.redb";
const HOUR_MS: u64 = 3_600_000;

pub struct Pieces {
    keeper: Keeper,
    /// Answers for the stakes whose owners named it, and can do nothing
    /// else. Follows from the node's own secret, so it needs no backup.
    key: KeyPair,
    last: Mutex<Report>,
    /// Questions are answered on blocking threads; this leads back.
    rt: Handle,
    /// The last old epoch looked at.
    seen: Mutex<Option<(u64, Arc<Vec<Block>>)>>,
}
struct Own<'a>(&'a Store, &'a Ledger);
impl Blocks for Own<'_> {
    fn block(&self, h: u64) -> Option<Block> {
        let b = self.0.block(h).ok()??;
        Block::from_bytes(&b.block).ok()
    }
    fn keeps_proof(&self, tx: &Tx) -> bool {
        self.1.keeps_proof(tx)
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
        let seed = tagged_hash("node-duty-key", &[node]);
        let key = KeyPair::from_seed(&seed, KeyRole::Validator)
            .map_err(|e| ShelfError::Disk(e.to_string()))?;
        Ok(Self {
            key,
            last: Mutex::default(),
            keeper: Keeper::new(shelf, &me, node),
            rt: Handle::current(),
            seen: Mutex::default(),
        })
    }
    pub fn key(&self) -> OwnerCommit {
        self.key.commit()
    }
    /// What the last look found.
    pub fn report(&self) -> Report {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn stakes(&self, l: &Ledger) -> Vec<Hash32> {
        let mine = Some(self.key());
        let all = l.stake_info().into_iter();
        all.filter(|s| s.duty == mine).map(|s| s.id).collect()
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
        let stakes = self.stakes(&l);
        loop {
            match self.keeper.step(&l, &stakes, &Own(&s.store, &l), &near, below) {
                Ok(r) => {
                    *self.last.lock().unwrap_or_else(PoisonError::into_inner) = r;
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
    /// The answers due now, ready to send: signed with the duty key, free,
    /// one for each stake that has not answered in this epoch.
    pub fn answers(&self, s: &Shared) -> Vec<Tx> {
        let l = s.ledger();
        let near = Near(s.net(), &self.rt);
        let mut out = Vec::new();
        for i in l.stake_info() {
            if i.answered || i.duty != Some(self.key()) {
                continue;
            }
            let Some(c) = l.challenge(&i.id) else {
                continue;
            };
            let own = Own(&s.store, &l);
            let claim = c.check.map(|t| check_again(&l, &own, &t));
            if claim == Some(None) {
                tracing::warn!(stake = %i.id, "the proof to check again is not here");
                continue;
            }
            let show = |q: &_| self.keeper.prove(q, &own, &near);
            let Some(answer) = c.answer(show, claim.flatten()) else {
                tracing::warn!(stake = %i.id, "a piece asked for is not here yet");
                continue;
            };
            let payload = Payload::DutyAnswer {
                stake: i.id,
                epoch: c.epoch,
                answer,
            };
            // In steps, so that a repeated answer is the same one.
            let end = l.time_ms().div_euclid(HOUR_MS).saturating_add(2).saturating_mul(HOUR_MS);
            let mut tx = Tx::new(l.genesis_hash(), payload, vec![], vec![], Amount::ZERO, end);
            if tx.sign(&self.key).is_ok() && l.check_tx(&tx).is_ok() {
                out.push(tx);
            }
        }
        out
    }
    /// Old proofs every node must see now, to repeat what others claimed.
    pub fn shows(&self, s: &Shared) -> Vec<Tx> {
        let l = s.ledger();
        let show = |d: checking::DueShow| {
            let (payload, proof) = d.payload(&items(&l, &Own(&s.store, &l), &d.record)?)?;
            let mut tx = Tx::new(l.genesis_hash(), payload, vec![], vec![], Amount::ZERO, 0);
            tx.proof = proof;
            l.check_tx(&tx).is_ok().then_some(tx)
        };
        l.due_shows().into_iter().filter_map(show).collect()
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

/// The proofs of an epoch that members check again.
fn items(l: &Ledger, own: &Own<'_>, e: &EpochRecord) -> Option<Vec<CheckItem>> {
    let mut out = Vec::new();
    for h in e.first_height..e.first_height.checked_add(e.blocks)? {
        out.extend(own.block(h)?.txs.iter().filter_map(|tx| l.check_item(tx)));
    }
    Some(out)
}
/// Really check it, whole, and claim what was computed.
fn check_again(l: &Ledger, own: &Own<'_>, t: &CheckTask) -> Option<Hash32> {
    let all = items(l, own, &t.record)?;
    let i = all.get(usize::try_from(t.at).ok()?)?;
    let ModuleProof::Raw(proof) = &i.proof else {
        return None;
    };
    Some(t.claim(&l.trace(i, &t.key(), &t.plant(proof))?))
}

/// Answers what neighbours ask about pieces.
pub struct Answers(pub Arc<Shared>);
impl Handler for Answers {
    fn answer(&self, _: PeerId, question: &[u8]) -> Option<Vec<u8>> {
        let p = self.0.pieces()?;
        p.keeper.answer(question, &Near(self.0.net(), &p.rt))
    }
}
