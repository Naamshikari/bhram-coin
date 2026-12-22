//! A disk that loses unsynced writes, tears the last one, and can fail
//! in the middle of anything the node does.

use crate::Rng;
use bhram_consensus::wal::WalStore;
use bhram_consensus::{BlockStore, TxSource};
use bhram_core::{Block, Commit, Tx, TxHash};
use bhram_ledger::{Ledger, Receipt};
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct Files {
    pub blocks: Vec<(Arc<Block>, Option<Commit>)>,
    /// Drop old commits as a node does, only much sooner.
    pub prunes: bool,
    /// State after the last block, so a restart need not replay all.
    pub ledger: Option<Ledger>,
    pub wal: Vec<u8>,
    unsynced: Vec<u8>,
    /// Disk operations left before the power goes; `None`: no accident
    /// planned.
    pub fuse: Option<u32>,
    pub blown: bool,
}

#[derive(Clone)]
pub struct Disk(pub Rc<RefCell<Files>>);

impl Default for Disk {
    fn default() -> Self {
        Self::from(Files {
            blocks: vec![],
            prunes: false,
            ledger: None,
            wal: vec![],
            unsynced: vec![],
            fuse: None,
            blown: false,
        })
    }
}
impl From<Files> for Disk {
    fn from(f: Files) -> Self {
        Self(Rc::new(RefCell::new(f)))
    }
}

impl Disk {
    /// What a backup made now contains.
    pub fn copy(&self) -> Files {
        let mut f = self.0.borrow().clone();
        f.unsynced.clear();
        f.fuse = None;
        f.blown = false;
        f
    }
    /// Power loss: some prefix of the unsynced bytes may have landed,
    /// perhaps followed by rubbish.
    pub fn power_loss(&self, r: &mut Rng) {
        let mut f = self.0.borrow_mut();
        let mut tail = std::mem::take(&mut f.unsynced);
        tail.truncate(r.below(tail.len() as u64 + 1) as usize);
        if r.chance(30) {
            tail.extend((0..r.below(40)).map(|_| r.next() as u8));
        }
        f.wal.extend(tail);
        f.fuse = None;
        f.blown = false;
    }
    /// Counts one operation. `Err` means the power went just before it.
    fn step(&self) -> io::Result<()> {
        let mut f = self.0.borrow_mut();
        if f.blown {
            return Err(io::Error::other("no power"));
        }
        if let Some(n) = &mut f.fuse {
            if *n == 0 {
                f.blown = true;
                return Err(io::Error::other("no power"));
            }
            *n -= 1;
        }
        Ok(())
    }
}

impl WalStore for Disk {
    fn read(&mut self) -> io::Result<Vec<u8>> {
        Ok(self.0.borrow().wal.clone())
    }
    fn append(&mut self, b: &[u8]) -> io::Result<()> {
        self.step()?;
        self.0.borrow_mut().unsynced.extend_from_slice(b);
        Ok(())
    }
    fn sync(&mut self) -> io::Result<()> {
        self.step()?;
        let mut f = self.0.borrow_mut();
        let tail = std::mem::take(&mut f.unsynced);
        f.wal.extend(tail);
        Ok(())
    }
    fn replace(&mut self, b: &[u8]) -> io::Result<()> {
        self.step()?;
        let mut f = self.0.borrow_mut();
        f.unsynced.clear();
        f.wal = b.to_vec();
        Ok(())
    }
}

impl BlockStore for Disk {
    fn height(&self) -> u64 {
        self.0.borrow().blocks.len() as u64
    }
    fn load(&self, height: u64) -> Option<(Arc<Block>, Option<Commit>)> {
        self.0
            .borrow()
            .blocks
            .get(height.checked_sub(1)? as usize)
            .cloned()
    }
    fn save(&mut self, b: &Block, c: Option<&Commit>) -> Result<(), String> {
        self.step().map_err(|e| e.to_string())?;
        let mut f = self.0.borrow_mut();
        assert_eq!(b.header.height, f.blocks.len() as u64 + 1);
        f.blocks.push((Arc::new(b.clone()), c.cloned()));
        if f.prunes {
            // One in eight stays, and the last of every set.
            if let Some(at) = f.blocks.len().checked_sub(6).filter(|at| *at > 0) {
                let set = |i: usize| f.blocks[i].0.header.next_validators;
                if (at + 1) % 8 != 0 && set(at) == set(at - 1) {
                    f.blocks[at].1 = None;
                }
            }
        }
        Ok(())
    }
}

/// Waiting transactions of one node; lost in a crash.
#[derive(Clone)]
pub struct Pool {
    pub txs: Rc<RefCell<Vec<Tx>>>,
    pub disk: Disk,
    /// Evidence transactions this node produced.
    pub evidence: Rc<RefCell<u64>>,
}
impl TxSource for Pool {
    fn has_any(&self) -> bool {
        !self.txs.borrow().is_empty()
    }
    fn candidates(&self, _: usize) -> Vec<Tx> {
        self.txs.borrow().clone()
    }
    fn add(&mut self, tx: Tx) {
        *self.evidence.borrow_mut() += 1;
        self.txs.borrow_mut().push(tx);
    }
    fn refused(&mut self, h: &TxHash) {
        self.txs.borrow_mut().retain(|t| t.hash() != *h);
    }
    fn on_final(&mut self, b: &Block, _: &Receipt, l: &Ledger) {
        let done: Vec<TxHash> = b.txs.iter().map(Tx::hash).collect();
        self.txs.borrow_mut().retain(|t| !done.contains(&t.hash()));
        self.disk.0.borrow_mut().ledger = Some(l.clone());
    }
}
