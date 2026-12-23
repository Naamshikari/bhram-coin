//! One test per rule, the faults the checker planted
//! (docs/models/joined.rs) played against the real code, and random
//! runs of whole networks with crooked members.

mod eras;
mod fate;
mod planted;
mod proofs;
mod random;
mod rules;
mod signed;
mod size;
mod vectors;

use crate::count::Opened;
use crate::list::{Member as Seat, MemberList};
use crate::records::{CloseError, Closing, Judged, Orders, Record, Records, Report};
use crate::sim;
use crate::types::*;
use crate::vote::{TrueVote, Vote};
use bhram_core::{GenesisHash, Hash32, OwnerCommit};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::vec::Vec;

pub const RULES: Hash32 = Hash32([7; 32]);
pub const NEW: Mark = Mark {
    version: 0,
    state: State::Nothing,
};
pub const MIN: u64 = 60_000;
pub const T0: u64 = 1_800_000_000_000;

pub fn key(i: usize) -> OwnerCommit {
    OwnerCommit([i as u8 + 1; 32])
}
pub fn bond(i: usize) -> OwnerCommit {
    OwnerCommit([i as u8 + 101; 32])
}
pub fn note(i: usize) -> NoteKey {
    NoteKey(Hash32([i as u8; 32]))
}
pub fn pid(i: usize) -> PaymentId {
    PaymentId(Hash32([i as u8; 32]))
}
/// Payment `id` by one owner on `notes` in `version`, until `last`.
pub fn slip(id: usize, notes: &[usize], version: Version, last: Epoch, on: &[usize]) -> Arc<Slip> {
    let owners: Vec<OwnerCommit> = notes.iter().map(|_| OwnerCommit([200; 32])).collect();
    Arc::new(Slip::checked(pid(id), payment(notes, version, last, on), &owners, false).unwrap())
}
pub fn payment(notes: &[usize], version: Version, last: Epoch, on: &[usize]) -> Payment {
    Payment {
        rules: RULES,
        last,
        spends: notes
            .iter()
            .map(|n| Spend {
                note: note(*n),
                version,
            })
            .collect(),
        until: vec![0; notes.len()],
        proof_later: false,
        parents: on.iter().map(|p| pid(*p)).collect(),
    }
}
pub fn list(weights: &[(usize, u64)]) -> MemberList {
    MemberList::new(
        weights
            .iter()
            .map(|(i, w)| Seat {
                bond: bond(*i),
                vote_key: key(*i),
                weight: *w,
            })
            .collect(),
    )
    .unwrap()
}
/// Short week: 3 records and 7 days.
pub fn times() -> Times {
    Times {
        week_records: 3,
        ..Times::default()
    }
}
pub fn genesis(n: usize) -> Records {
    let all: Vec<(usize, u64)> = (0..n).map(|i| (i, 1)).collect();
    Records::genesis(GenesisHash([9; 32]), times(), list(&all), RULES, T0)
}
pub fn voters(who: &[usize]) -> BTreeSet<OwnerCommit> {
    who.iter().map(|i| key(*i)).collect()
}
pub fn count(slip: &Arc<Slip>, epoch: Epoch, who: &[usize], time: u64) -> Opened {
    Opened {
        slip: slip.clone(),
        epoch,
        votes: who.iter().map(|i| (key(*i), time)).collect(),
    }
}
pub fn report(who: usize, epoch: Epoch, time: u64, ids: &[usize]) -> Report {
    let ballot = crate::member::Ballot {
        vote: Vote::new(epoch, key(who), time, true, &[], &[]),
        heads: Vec::new(),
        bits: Vec::new(),
        packets: Vec::new(),
        parents: Vec::new(),
        missing: Vec::new(),
    };
    let vote: TrueVote = sim::unsigned(&ballot).unwrap();
    Report {
        vote: Arc::new(vote),
        echoed: ids.iter().map(|i| (pid(*i), (0, key(who)))).collect(),
    }
}

/// A chain with the slips everybody knows.
pub struct Chain {
    pub r: Records,
    pub slips: BTreeMap<PaymentId, Arc<Slip>>,
    pub now: u64,
}
impl Chain {
    pub fn new(n: usize, slips: &[Arc<Slip>]) -> Self {
        Self {
            r: genesis(n),
            slips: slips.iter().map(|s| (s.id(), s.clone())).collect(),
            now: T0,
        }
    }
    pub fn plan(
        &self,
        reports: &[(usize, &[usize])],
        counts: &[Opened],
        orders: &Orders,
    ) -> Result<Closing, CloseError> {
        let e = self.r.newest() + 1;
        let reports: Vec<Report> = reports
            .iter()
            .map(|(m, ids)| report(*m, e, self.now, ids))
            .collect();
        self.r.plan(
            &reports,
            counts,
            |id| {
                Some(
                    self.slips
                        .get(id)
                        .cloned()
                        .map_or(Judged::Bad, Judged::Good),
                )
            },
            orders,
        )
    }
    pub fn close(&mut self, reports: &[(usize, &[usize])], counts: &[Opened]) -> Record {
        self.close_with(reports, counts, &Orders::default())
    }
    pub fn close_with(
        &mut self,
        reports: &[(usize, &[usize])],
        counts: &[Opened],
        orders: &Orders,
    ) -> Record {
        self.now += 10 * MIN;
        let c = self.plan(reports, counts, orders).unwrap();
        self.r.apply(c).unwrap()
    }
    /// An epoch in which nothing happens.
    pub fn idle(&mut self) -> Record {
        let members: Vec<OwnerCommit> = self
            .r
            .list(self.r.newest() + 1)
            .unwrap()
            .members()
            .iter()
            .map(|m| m.vote_key)
            .collect();
        let who: Vec<(usize, &[usize])> = members
            .iter()
            .map(|m| (m.0[0] as usize - 1, &[][..]))
            .collect();
        self.close(&who, &[])
    }
    /// A note nobody knows is new in these tests.
    pub fn now_mark(&self, n: usize) -> Mark {
        self.r.current(&note(n)).unwrap_or(NEW)
    }
    pub fn state(&self, n: usize) -> State {
        self.now_mark(n).state
    }
}
pub fn held(ids: &[usize]) -> State {
    State::Held(ids.iter().map(|i| pid(*i)).collect())
}
