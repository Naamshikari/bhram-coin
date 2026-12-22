//! One keeper: remembers the first payment of every note, then signs.

use crate::error::{Error, Result};
use crate::journal::{frame, records, Persist};
use crate::types::*;
use bhram_core::{Decode, Encode, GenesisHash, Hash32, Reader};
use std::collections::BTreeMap;

const HEAD: &[u8] = b"island-keeper-1";

struct Entry {
    challenge: Hash32,
    at_ms: u64,
    /// The payment itself, to show to a second payee.
    spend: Spend,
}

/// What a keeper answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Vote(Box<Vote>),
    /// Another payment came first. The payee who gets this has proof of
    /// a copy in hand and must refuse.
    Conflict(Box<Spend>),
}

/// The journal belongs to one key, and the key's secret is in it.
pub struct Keeper {
    genesis: GenesisHash,
    island: Hash32,
    seat: u8,
    key: Box<dyn Sign>,
    seen: BTreeMap<Hash32, Entry>,
    /// Records written, header included.
    count: u64,
    /// The disk failed during a write, so what is on it is unknown. No
    /// new note until the journal was opened again.
    broken: bool,
}

fn head(genesis: &GenesisHash, island: &Hash32, secret: &[u8; 32]) -> Vec<u8> {
    [HEAD, &genesis.0, &island.0, secret].concat()
}

impl Keeper {
    /// Start a new key: `secret` must be fresh random bytes, used for
    /// nothing else and written nowhere else. `log` must be empty.
    pub fn create(
        genesis: GenesisHash,
        island: Hash32,
        seat: u8,
        secret: &[u8; 32],
        key: impl FnOnce(&[u8; 32]) -> Result<Box<dyn Sign>>,
        log: &mut dyn Persist,
    ) -> Result<Self> {
        let key = key(secret)?;
        log.append(&frame(0, &head(&genesis, &island, secret))?)?;
        Ok(Self {
            genesis,
            island,
            seat,
            key,
            seen: BTreeMap::new(),
            count: 1,
            broken: false,
        })
    }

    /// After a restart. Returns the good length: cut the file to it
    /// before appending. A missing or empty log is an error, never a
    /// fresh start: without the log this key must stay silent for ever,
    /// and the keeper joins again with a new one.
    pub fn open(
        genesis: GenesisHash,
        island: Hash32,
        seat: u8,
        log: &[u8],
        key: impl FnOnce(&[u8; 32]) -> Result<Box<dyn Sign>>,
    ) -> Result<(Self, usize)> {
        let (list, good) = records(log)?;
        let mut list = list.into_iter();
        let first = list.next().ok_or(Error::Journal("lost; use a new key"))?;
        let secret: [u8; 32] = first
            .last_chunk::<32>()
            .copied()
            .ok_or(Error::Journal("not a keeper's journal"))?;
        if first != head(&genesis, &island, &secret) {
            return Err(Error::Journal("belongs to another keeper"));
        }
        let mut seen = BTreeMap::new();
        let mut count = 1u64;
        for body in list {
            let mut r = Reader::new(body);
            let at_ms = r.u64()?;
            let spend = Spend::decode(&mut r)?;
            let e = Entry {
                challenge: spend.challenge,
                at_ms,
                spend,
            };
            let id = e.spend.lock;
            if seen.insert(id, e).is_some() {
                return Err(Error::Journal("contradicts itself; use a new key"));
            }
            count = count.saturating_add(1);
        }
        let me = Self {
            genesis,
            island,
            seat,
            key: key(&secret)?,
            seen,
            count,
            broken: false,
        };
        Ok((me, good))
    }

    pub fn seat(&self) -> u8 {
        self.seat
    }
    pub fn commit(&self) -> bhram_core::OwnerCommit {
        self.key.keys().commit()
    }
    /// Notes seen so far.
    pub fn notes(&self) -> usize {
        self.seen.len()
    }

    /// `lock` and `roster` must have been checked against a final block.
    /// The clock only keeps late payments from being signed; safety does
    /// not depend on it. The same payment always gets the same vote, also
    /// after a restart and after t1: that note is already decided here.
    pub fn answer(
        &mut self,
        check: &dyn Check,
        lock: &Lock,
        roster: &Roster,
        spend: &Spend,
        now_ms: u64,
        log: &mut dyn Persist,
    ) -> Result<Answer> {
        if lock.island != self.island
            || roster.island != self.island
            || roster.version != lock.roster
        {
            return Err(Error::Rule("this note belongs to another island"));
        }
        if roster.seat_of(&self.commit()) != Some(self.seat) {
            return Err(Error::Rule("not a keeper of this note"));
        }
        spend.verify(check, &self.genesis, lock)?;
        if let Some(e) = self.seen.get(&lock.id) {
            if e.challenge != spend.challenge {
                return Ok(Answer::Conflict(Box::new(e.spend.clone())));
            }
            return self.vote(&lock.id).map(|v| Answer::Vote(Box::new(v)));
        }
        if now_ms >= lock.spend_until_ms {
            return Err(Error::Rule("too late to pay with this note"));
        }
        // Write first, then remember, then sign.
        if self.broken {
            return Err(Error::Journal("the last write failed; restart"));
        }
        let mut body = Vec::new();
        now_ms.encode(&mut body);
        spend.encode(&mut body);
        self.broken = true;
        log.append(&frame(self.count, &body)?)?;
        self.broken = false;
        self.count = self.count.saturating_add(1);
        self.seen.insert(
            lock.id,
            Entry {
                challenge: spend.challenge,
                at_ms: now_ms,
                spend: spend.clone(),
            },
        );
        self.vote(&lock.id).map(|v| Answer::Vote(Box::new(v)))
    }

    /// Only for a note whose record is on the disk.
    fn vote(&self, id: &Hash32) -> Result<Vote> {
        let e = self.seen.get(id).ok_or(Error::Journal("no such note"))?;
        Vote::sign(
            self.key.as_ref(),
            &self.genesis,
            *id,
            e.challenge,
            self.seat,
            e.at_ms,
        )
    }

    /// Say yes to a new keeper. The person decides; nothing calls this
    /// by itself.
    pub fn approve(
        &self,
        roster: &Roster,
        seat: u8,
        key: &bhram_core::OwnerCommit,
        owner: &bhram_core::OwnerCommit,
    ) -> Result<Approval> {
        let d = Approval::digest(&self.genesis, roster, seat, key, owner);
        Ok(Approval {
            seat: self.seat,
            sig: self.key.sign_digest(&d)?,
        })
    }
}
