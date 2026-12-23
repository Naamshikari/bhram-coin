//! One member's book: what he echoes, when he reports, when he is
//! silent (M1 to M7, S1).
//!
//! Nothing leaves this machine except through [`Member::take`]: the
//! ballots of a [`Step`] come out only against the word that its log
//! entries are on disk (A3).

use crate::records::Records;
use crate::streams::{StreamError, Streams};
use crate::types::{Epoch, PaymentId, Slip, Spend};
use crate::vote::{Head, Packet, SignedVote, TrueVote, Vote, VoteMsg, MAX_EXCEPTIONS, MAX_PACKET};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::{CoreError, Decode, Encode, GenesisHash, KeyPair, OwnerCommit, Reader};

/// Slips he keeps although he may not echo them yet.
pub const MAX_WAITING: usize = 65_536;

/// What he has to remember. In order; replayed by [`Member::restore`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LogEntry {
    /// He is in this epoch now, and signs nothing for any before (M3).
    Open { epoch: Epoch, since: u64 },
    /// M1.
    Echo { epoch: Epoch, slip: Arc<Slip> },
    /// Next packet of a stream that his votes may cover.
    Packet(Arc<Packet>),
    /// M4: this vote key is given up.
    Retired,
}
impl Encode for LogEntry {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Open { epoch, since } => {
                out.push(0);
                epoch.encode(out);
                since.encode(out);
            }
            Self::Echo { epoch, slip } => {
                out.push(1);
                epoch.encode(out);
                slip.encode(out);
            }
            Self::Packet(p) => {
                out.push(2);
                p.encode(out);
            }
            Self::Retired => out.push(3),
        }
    }
}
impl Decode for LogEntry {
    const MAX_BYTES: usize = 16 + Slip::MAX_BYTES + Packet::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Open {
                epoch: r.u64()?,
                since: r.u64()?,
            },
            1 => Self::Echo {
                epoch: r.u64()?,
                slip: Arc::new(Decode::decode(r)?),
            },
            2 => Self::Packet(Arc::new(Decode::decode(r)?)),
            3 => Self::Retired,
            _ => return Err(CoreError::Invalid("log entry")),
        })
    }
}

/// An unsigned vote or report with everything that travels beside it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ballot {
    pub vote: Vote,
    pub heads: Vec<Head>,
    pub exceptions: Vec<PaymentId>,
    /// His own packets since his last vote.
    pub packets: Vec<Arc<Packet>>,
    /// With a report: parents without a record. Their counts go into the
    /// block with it, see [`crate::records::CloseError::ParentOpen`].
    pub parents: Vec<PaymentId>,
}
impl Ballot {
    pub fn sign(&self, network: &GenesisHash, key: &KeyPair) -> bhram_core::Result<VoteMsg> {
        Ok(VoteMsg {
            signed: SignedVote::sign(self.vote.clone(), network, key)?,
            heads: self.heads.clone(),
            exceptions: self.exceptions.clone(),
        })
    }
}

/// Write this before you send that.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
#[must_use]
pub struct Step {
    write: Vec<LogEntry>,
    ballots: Vec<Ballot>,
    forget_before: Epoch,
}
impl Step {
    /// To be appended to the log, in this order. If that fails the node
    /// must stop this member: the book in memory is ahead of the disk.
    pub fn write(&self) -> &[LogEntry] {
        &self.write
    }
    /// Call it when [`Step::write`] is on the disk (after the sync), and
    /// not before.
    pub fn written(self) -> Vec<Ballot> {
        self.ballots
    }
    /// S5: log entries of epochs before this one are of no use any more.
    pub fn forget_before(&self) -> Epoch {
        self.forget_before
    }
    pub fn is_empty(&self) -> bool {
        self.write.is_empty() && self.ballots.is_empty()
    }
}

/// Is the log the newest one this member ever wrote?
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Disk {
    /// The same disk that ran until now, or a chip counter says so.
    Newest,
    /// Lost, restored from a copy, or not known (M4).
    Restored,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Echo {
    New,
    Known,
}
/// Why he does not echo. Kept slips are tried again by themselves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not a member now, or M4.
    Silent,
    RanOut,
    TooLong,
    /// 7b.3.
    Rules,
    /// M1: he echoed another payment for one of its notes.
    Rival(PaymentId),
    /// M2: the same in the epoch before, and no record allows this one.
    RivalBefore(PaymentId),
    /// M5: the payment that made the note is not final for him.
    Parent(PaymentId),
    /// M7.
    NotPermitted,
    /// Too many slips wait already.
    Full,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Seat {
    Idle,
    Open { epoch: Epoch, since: u64 },
    Retired,
}

#[derive(Clone, Debug)]
struct Waiting {
    slip: Arc<Slip>,
    parents_final: bool,
    pack: bool,
}

#[derive(Clone, Debug)]
pub struct Member {
    key: OwnerCommit,
    seat: Seat,
    /// M1, M2: the pages of this epoch and the one before.
    pages: BTreeMap<Epoch, BTreeMap<Spend, PaymentId>>,
    /// Slips echoed in this epoch.
    echoed: BTreeMap<PaymentId, Arc<Slip>>,
    waiting: BTreeMap<PaymentId, Waiting>,
    streams: Streams,
    /// How many packets of each stream his votes cover.
    heads: BTreeMap<OwnerCommit, usize>,
    /// Exceptions: covered and not echoed, with the streams they are in.
    open: BTreeMap<PaymentId, BTreeSet<OwnerCommit>>,
    open_in: BTreeMap<OwnerCommit, usize>,
    to_pack: Vec<PaymentId>,
    /// Payments he packed in this epoch.
    mine: BTreeSet<PaymentId>,
    /// Payments known to be final: not packed again.
    finished: BTreeSet<PaymentId>,
    unsent: Vec<Arc<Packet>>,
    step: Step,
}

impl Member {
    /// A vote key that has never signed anything.
    pub fn new(key: OwnerCommit) -> Self {
        Self {
            key,
            seat: Seat::Idle,
            pages: BTreeMap::new(),
            echoed: BTreeMap::new(),
            waiting: BTreeMap::new(),
            streams: Streams::new(0),
            heads: BTreeMap::new(),
            open: BTreeMap::new(),
            open_in: BTreeMap::new(),
            to_pack: Vec::new(),
            mine: BTreeSet::new(),
            finished: BTreeSet::new(),
            unsent: Vec::new(),
            step: Step::default(),
        }
    }
    /// After a stop. With [`Disk::Restored`] the key is given up for good
    /// (M4): enter a new one with [`crate::list::NewKey`].
    pub fn restore(
        key: OwnerCommit,
        log: impl IntoIterator<Item = LogEntry>,
        disk: Disk,
        records: &Records,
    ) -> Self {
        let mut m = Self::new(key);
        for entry in log {
            match entry {
                LogEntry::Open { epoch, since } => m.open(epoch, since),
                LogEntry::Echo { epoch, slip } => {
                    if m.epoch() == Some(epoch) {
                        m.enter(epoch, &slip);
                    }
                }
                LogEntry::Packet(p) => {
                    if p.packer == key {
                        m.mine.extend(&p.ids);
                    }
                    m.streams.push(p);
                }
                LogEntry::Retired => m.seat = Seat::Retired,
            }
        }
        if disk == Disk::Restored {
            m.retire();
        }
        m.cover_more(records);
        m
    }
    pub fn key(&self) -> &OwnerCommit {
        &self.key
    }
    pub fn epoch(&self) -> Option<Epoch> {
        match self.seat {
            Seat::Open { epoch, .. } => Some(epoch),
            _ => None,
        }
    }
    pub fn is_retired(&self) -> bool {
        self.seat == Seat::Retired
    }
    /// Packets, for whoever is missing some.
    pub fn streams(&self) -> &Streams {
        &self.streams
    }
    /// Everything to write and then to send since the last call.
    pub fn take(&mut self) -> Step {
        core::mem::take(&mut self.step)
    }
    fn log(&mut self, entry: LogEntry) {
        self.step.write.push(entry);
    }

    /// M4: silent for ever, no report.
    pub fn retire(&mut self) {
        if !self.is_retired() {
            self.seat = Seat::Retired;
            self.step.ballots.clear();
            self.log(LogEntry::Retired);
        }
    }
    /// His own vote coming back from others. If it says more than his
    /// book, he has an old disk and did not know it: he gives up the key.
    pub fn hears_himself(&mut self, vote: &TrueVote) {
        let v = vote.vote();
        if v.member != self.key || self.is_retired() {
            return;
        }
        let now = self.epoch().unwrap_or(0);
        let forgot = v.epoch > now
            || (v.epoch == now
                && vote.heads().iter().any(|h| {
                    let have = self.streams.packets(&h.packer).len();
                    usize::try_from(h.count).is_ok_and(|n| n > have)
                }))
            || (v.epoch == now && v.report);
        if forgot {
            self.retire();
        }
    }

    /// M1 to M7 for one slip. `parents_final`: he has the valid count of
    /// every parent that no record names as spent (M5). `pack`: it came
    /// from the wallet, so he puts it into his own stream.
    pub fn slip(
        &mut self,
        records: &Records,
        slip: Arc<Slip>,
        parents_final: bool,
        pack: bool,
    ) -> Result<Echo, Refused> {
        let id = slip.id();
        let mut w = Waiting {
            slip,
            parents_final,
            pack,
        };
        if let Some(old) = self.waiting.get(&id) {
            w.parents_final |= old.parents_final;
            w.pack |= old.pack;
        }
        self.try_echo(records, w)
    }
    fn try_echo(&mut self, records: &Records, w: Waiting) -> Result<Echo, Refused> {
        let id = w.slip.id();
        let result = self.may_echo(records, &w);
        match result {
            Ok((epoch, echo)) => {
                self.waiting.remove(&id);
                if echo == Echo::New {
                    self.enter(epoch, &w.slip);
                    self.log(LogEntry::Echo {
                        epoch,
                        slip: w.slip,
                    });
                }
                if w.pack && self.mine.insert(id) {
                    self.to_pack.push(id);
                }
                Ok(echo)
            }
            Err(why) => {
                let dead = matches!(why, Refused::RanOut | Refused::TooLong) || self.is_retired();
                if dead {
                    self.waiting.remove(&id);
                } else if self.waiting.contains_key(&id) || self.waiting.len() < MAX_WAITING {
                    self.waiting.insert(id, w);
                } else {
                    return Err(Refused::Full);
                }
                Err(why)
            }
        }
    }
    fn may_echo(&self, records: &Records, w: &Waiting) -> Result<(Epoch, Echo), Refused> {
        let (id, p) = (w.slip.id(), w.slip.payment());
        let Seat::Open { epoch: e, .. } = self.seat else {
            return Err(Refused::Silent);
        };
        // M6: whoever left the list goes on for one more epoch.
        if !records.may_vote(e, &self.key) {
            return Err(Refused::Silent);
        }
        if self.echoed.contains_key(&id) {
            return Ok((e, Echo::Known));
        }
        if e > p.last {
            return Err(Refused::RanOut);
        }
        if p.last.saturating_sub(e) > records.times().max_life_epochs {
            return Err(Refused::TooLong);
        }
        if !records.rules_fit(e, &w.slip) {
            return Err(Refused::Rules);
        }
        let rival = |epoch: Epoch| {
            let page = self.pages.get(&epoch)?;
            p.spends
                .iter()
                .find_map(|s| page.get(s).copied().filter(|q| *q != id))
        };
        if let Some(q) = rival(e) {
            return Err(Refused::Rival(q));
        }
        let before = e.saturating_sub(1);
        let permitted = records.permits(records.newest(), &w.slip);
        if let Some(q) = rival(before) {
            if records.newest() < before || !permitted {
                return Err(Refused::RivalBefore(q));
            }
        }
        if !permitted {
            return Err(Refused::NotPermitted);
        }
        if !w.parents_final {
            if let Some(q) = p.parents.iter().find(|q| !records.is_spent_by(q)) {
                return Err(Refused::Parent(*q));
            }
        }
        Ok((e, Echo::New))
    }
    fn enter(&mut self, epoch: Epoch, slip: &Arc<Slip>) {
        let page = self.pages.entry(epoch).or_default();
        for s in &slip.payment().spends {
            page.insert(*s, slip.id());
        }
        self.echoed.insert(slip.id(), slip.clone());
        for packer in self.open.remove(&slip.id()).unwrap_or_default() {
            if let Some(n) = self.open_in.get_mut(&packer) {
                *n = n.saturating_sub(1);
            }
        }
    }

    /// New packets of another member, proved by his vote. Returns the
    /// payments he has no slip of; the node gets them and calls
    /// [`Member::slip`].
    pub fn packets(
        &mut self,
        records: &Records,
        by: &TrueVote,
        packets: &[Arc<Packet>],
    ) -> Result<Vec<PaymentId>, StreamError> {
        let packer = by.vote().member;
        let here = self.epoch() == Some(by.vote().epoch)
            && packer != self.key
            && records.may_vote(by.vote().epoch, &packer);
        if !here {
            return Err(StreamError::Epoch);
        }
        let new = self.streams.extend(by, packets)?;
        let mut missing = Vec::new();
        for p in new {
            missing.extend(
                p.ids
                    .iter()
                    .filter(|id| !self.echoed.contains_key(id) && !self.waiting.contains_key(id)),
            );
            self.log(LogEntry::Packet(p));
        }
        self.cover_more(records);
        Ok(missing)
    }
    /// Moves the heads on. Every stream has an equal share of the
    /// exceptions: whoever packs payments that nobody may echo stops his
    /// own stream and no other.
    fn cover_more(&mut self, records: &Records) {
        let Some(e) = self.epoch() else { return };
        let seats = [Some(e), e.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|e| records.list(e))
            .map(|l| l.members().len())
            .fold(0usize, usize::saturating_add);
        let share = MAX_EXCEPTIONS.checked_div(seats).unwrap_or(0);
        for packer in self.streams.packers() {
            let head = self.heads.entry(*packer).or_default();
            let open_in = self.open_in.entry(*packer).or_default();
            for p in self.streams.packets(packer).iter().skip(*head) {
                let open: Vec<&PaymentId> = p
                    .ids
                    .iter()
                    .filter(|id| !self.echoed.contains_key(id))
                    .collect();
                let sum = open_in.saturating_add(open.len());
                if sum > share {
                    break;
                }
                *open_in = sum;
                *head = head.saturating_add(1);
                for id in open {
                    self.open.entry(*id).or_default().insert(*packer);
                }
            }
        }
    }
    /// The node has seen a valid count of it: he does not pack it again
    /// in the next epoch.
    pub fn finished(&mut self, id: &PaymentId) {
        if self.mine.contains(id) {
            self.finished.insert(*id);
        }
    }

    fn pack(&mut self, epoch: Epoch) {
        let ids = core::mem::take(&mut self.to_pack);
        for ids in ids.chunks(MAX_PACKET) {
            let number = self.streams.packets(&self.key).len();
            let packet = Arc::new(Packet {
                epoch,
                packer: self.key,
                number: u32::try_from(number).unwrap_or(u32::MAX),
                ids: ids.to_vec(),
            });
            if self.streams.push(packet.clone()) {
                self.log(LogEntry::Packet(packet.clone()));
                self.unsent.push(packet);
            }
        }
    }
    fn ballot(&mut self, records: &Records, now: u64, report: bool) -> bool {
        let Some(epoch) = self.epoch() else {
            return false;
        };
        if !records.may_vote(epoch, &self.key) {
            return false;
        }
        self.pack(epoch);
        self.cover_more(records);
        let heads: Vec<Head> = self
            .heads
            .iter()
            .filter(|(_, n)| **n > 0)
            .filter_map(|(p, n)| self.streams.head(p, *n))
            .collect();
        let exceptions: Vec<PaymentId> = self.open.keys().copied().collect();
        let parents: BTreeSet<PaymentId> = if report {
            self.echoed
                .values()
                .flat_map(|s| s.payment().parents.iter().copied())
                .filter(|q| !records.is_spent_by(q))
                .collect()
        } else {
            BTreeSet::new()
        };
        let vote = Vote::new(epoch, self.key, now, report, &heads, &exceptions);
        let packets = core::mem::take(&mut self.unsent);
        self.step.ballots.push(Ballot {
            vote,
            heads,
            exceptions,
            packets,
            parents: parents.into_iter().collect(),
        });
        true
    }
    /// A vote over everything echoed so far. The node says when.
    pub fn vote(&mut self, records: &Records, now: u64) -> bool {
        self.ballot(records, now, false)
    }

    /// S1, and everything else that moves him to another epoch. Call it
    /// with every new record and every second or so. `front` is
    /// [`crate::counter::Counter::front`]: when others have moved on he
    /// follows at once, so that payments do not wait between two epochs.
    /// Returns whether he moved.
    pub fn turn(&mut self, records: &Records, now: u64, front: Epoch) -> bool {
        let newest = records.newest();
        let next = newest.saturating_add(1);
        match self.seat {
            Seat::Retired => return false,
            Seat::Idle => {
                // A newcomer needs record e-2; he waits for the others.
                let e = if front > next {
                    next.saturating_add(1)
                } else {
                    next
                };
                if !records.may_vote(e, &self.key) {
                    return false;
                }
                self.move_to(e, now);
            }
            // The epoch was closed without him: he missed it, and never
            // signs anything for it again.
            Seat::Open { epoch, .. } if newest >= epoch => self.move_to(next, now),
            Seat::Open { epoch, since } => {
                let time = now.saturating_sub(since) >= records.times().epoch_ms || front > epoch;
                if !time || newest < epoch.saturating_sub(1) {
                    return false;
                }
                // M6: whoever has left echoes, and does not report.
                if records.list(epoch).is_some_and(|l| l.has(&self.key)) {
                    self.ballot(records, now, true);
                }
                self.move_to(epoch.saturating_add(1), now);
            }
        }
        self.retry(records);
        true
    }
    fn move_to(&mut self, epoch: Epoch, now: u64) {
        let again: Vec<Arc<Slip>> = self
            .mine
            .iter()
            .filter(|id| !self.finished.contains(id))
            .filter_map(|id| self.echoed.get(id).cloned())
            .collect();
        self.open(epoch, now);
        self.log(LogEntry::Open { epoch, since: now });
        for slip in again {
            // He had the count of the parents when he echoed it.
            let w = Waiting {
                slip,
                parents_final: true,
                pack: true,
            };
            self.waiting.insert(w.slip.id(), w);
        }
        self.step.forget_before = epoch.saturating_sub(1);
    }
    fn open(&mut self, epoch: Epoch, since: u64) {
        if self.is_retired() {
            return;
        }
        self.seat = Seat::Open { epoch, since };
        // S5: of the older books only the last one binds (M2).
        self.pages.retain(|e, _| e.saturating_add(1) >= epoch);
        self.streams = Streams::new(epoch);
        self.echoed.clear();
        self.heads.clear();
        self.open.clear();
        self.open_in.clear();
        self.to_pack.clear();
        self.mine.clear();
        self.finished.clear();
        self.unsent.clear();
    }
    /// Tries the kept slips again: after a new record, or in a new epoch.
    pub fn retry(&mut self, records: &Records) {
        let all = core::mem::take(&mut self.waiting);
        for w in all.into_values() {
            // The answer stands in `waiting` again if it is no.
            let _ = self.try_echo(records, w);
        }
        self.cover_more(records);
    }
}
