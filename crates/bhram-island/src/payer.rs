//! The paying wallet: signs each note once, ever.

use crate::error::{ensure, Error, Result};
use crate::journal::{frame, records, Persist};
use crate::types::*;
use bhram_core::{Decode, Encode, GenesisHash, Hash32};
use std::collections::BTreeMap;

const HEAD: &[u8] = b"island-purse-1";

pub struct Purse {
    genesis: GenesisHash,
    spent: BTreeMap<Hash32, Hash32>,
    count: u64,
    /// The disk failed during a write: this purse must be opened again.
    broken: bool,
}
impl Purse {
    pub fn create(genesis: GenesisHash, log: &mut dyn Persist) -> Result<Self> {
        log.append(&frame(0, &[HEAD, &genesis.0].concat())?)?;
        Ok(Self {
            genesis,
            spent: BTreeMap::new(),
            count: 1,
            broken: false,
        })
    }
    /// A wallet restored from its words has no log. It must then treat
    /// every locked note as spent and wait for t2.
    pub fn open(genesis: GenesisHash, log: &[u8]) -> Result<(Self, usize)> {
        let (list, good) = records(log)?;
        let mut list = list.into_iter();
        if list.next() != Some([HEAD, &genesis.0].concat().as_slice()) {
            return Err(Error::Journal("not this wallet's journal"));
        }
        let mut me = Self {
            genesis,
            spent: BTreeMap::new(),
            count: 1,
            broken: false,
        };
        for body in list {
            let r = Request::from_bytes(body)?; // two hashes: note, challenge
            me.spent.insert(Hash32(r.payee.0), r.number);
            me.count = me.count.saturating_add(1);
        }
        Ok((me, good))
    }
    pub fn paid(&self, lock: &Hash32) -> Option<&Hash32> {
        self.spent.get(lock)
    }
    /// Pay. The same request again gives the same bytes; another request
    /// for the same note is refused. To take a note back early, pay it to
    /// a request of one's own and collect five votes.
    pub fn pay(
        &mut self,
        key: &dyn Sign,
        lock: &Lock,
        challenge: Hash32,
        log: &mut dyn Persist,
    ) -> Result<Spend> {
        ensure(key.keys().commit() == lock.spend_key, "not your note")?;
        ensure(!self.broken, "the last write failed; restart the wallet")?;
        match self.spent.get(&lock.id) {
            Some(c) if *c == challenge => {}
            Some(_) => return Err(Error::Rule("this note is already paid to somebody")),
            None => {
                let mut body = Vec::new();
                lock.id.encode(&mut body);
                challenge.encode(&mut body);
                self.broken = true;
                log.append(&frame(self.count, &body)?)?;
                self.broken = false;
                self.count = self.count.saturating_add(1);
                self.spent.insert(lock.id, challenge);
            }
        }
        Spend::sign(key, &self.genesis, lock.id, challenge)
    }
}
