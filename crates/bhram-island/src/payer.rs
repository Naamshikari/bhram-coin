//! The paying wallet: signs each note once, ever.

use crate::error::{ensure, Error, Result};
use crate::journal::{records, Book, Persist};
use crate::types::*;
use bhram_core::{Decode, Encode, GenesisHash, Hash32};
use std::collections::BTreeMap;

const HEAD: &[u8] = b"island-purse-1";

pub struct Purse {
    genesis: GenesisHash,
    spent: BTreeMap<Hash32, Hash32>,
    book: Book,
}
impl Purse {
    pub fn create(genesis: GenesisHash, log: &mut dyn Persist) -> Result<Self> {
        let book = Book::create(log, &[HEAD, &genesis.0].concat())?;
        Ok(Self {
            genesis,
            spent: BTreeMap::new(),
            book,
        })
    }
    /// A wallet restored from its words, or with an older log, must treat
    /// every locked note as spent and wait for t2. So a restore can never
    /// make an honest payer look like a cheat.
    pub fn open(genesis: GenesisHash, log: &[u8], mark: u64) -> Result<(Self, usize)> {
        let (list, good) = records(log)?;
        let book = Book::open(list.len(), mark)?;
        let mut list = list.into_iter();
        if list.next() != Some([HEAD, &genesis.0].concat().as_slice()) {
            return Err(Error::Journal("not this wallet's journal"));
        }
        let mut me = Self {
            genesis,
            spent: BTreeMap::new(),
            book,
        };
        for body in list {
            let r = Request::from_bytes(body)?; // two hashes: note, challenge
            me.spent.insert(Hash32(r.payee.0), r.number);
        }
        Ok((me, good))
    }
    pub fn paid(&self, lock: &Hash32) -> Option<&Hash32> {
        self.spent.get(lock)
    }
    /// Pay. The same request again gives the same bytes; another request
    /// for the same note is refused. To take a note back early, pay it to
    /// a request of one's own and collect five votes. `opening` is the
    /// secret under the note's seal; nobody may see it before.
    pub fn pay(
        &mut self,
        key: &dyn Sign,
        lock: &Lock,
        challenge: Hash32,
        opening: Hash32,
        log: &mut dyn Persist,
    ) -> Result<Spend> {
        ensure(key.keys().commit() == lock.spend_key, "not your note")?;
        ensure(
            seal_of(&opening) == lock.seal,
            "not the secret of this note",
        )?;
        match self.spent.get(&lock.id) {
            Some(c) if *c == challenge => {}
            Some(_) => return Err(Error::Rule("this note is already paid to somebody")),
            None => {
                let mut body = Vec::new();
                lock.id.encode(&mut body);
                challenge.encode(&mut body);
                self.book.write(log, &body)?;
                self.spent.insert(lock.id, challenge);
            }
        }
        Spend::sign(key, &self.genesis, lock.id, challenge, opening)
    }
}
