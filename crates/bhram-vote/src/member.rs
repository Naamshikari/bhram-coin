//! One member's book: what he echoes, when he reports, when he is
//! silent (M1 to M7, S1).
//!
//! Nothing leaves this machine except through [`Member::take`]: the
//! ballots of a [`Step`] come out only against the word that its log
//! entries are on disk (A3).

use crate::bits::{Bits, Piece};
use crate::records::Records;
use crate::streams::{StreamError, Streams};
use crate::types::{Epoch, PaymentId, Slip, Spend};
use crate::vote::{
    packets_until, Head, Packet, SignedVote, StreamProof, TrueVote, Vote, MAX_HEADS, MAX_MISSING,
    MAX_PACKET, MAX_PACKETS, MAX_STREAM, ROOM, SMALL_ROOM,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::encoding::{put_length, put_list};
use bhram_core::{CoreError, Decode, Encode, GenesisHash, KeyPair, OwnerCommit, Reader};

/// He packs himself what he echoed so long ago and cannot cover.
pub const PACK_AFTER_MS: u64 = 1_000;
/// Slips he keeps although he may not echo them yet.
pub const MAX_WAITING: usize = 65_536;
/// And of these for one note. One note costs a fee, signatures on it
/// cost nothing.
pub const MAX_WAITING_PER_NOTE: usize = 4;

/// What he has to remember. In order; replayed by [`Member::restore`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LogEntry {
    /// He is in this epoch now, and signs nothing for any before (M3).
    Open { epoch: Epoch, since: u64 },
    /// M1.
    Echo { epoch: Epoch, slip: Arc<Slip> },
    /// Next packet of a stream that his votes may cover.
    Packet(Arc<Packet>),
    /// The packer's signature for the stream up to here. Written before a
    /// vote of his names it: nobody else could read that vote without it.
    Proof(Arc<StreamProof>),
    /// S1. If he stops before it is sent, it is sent when he is back:
    /// without his report the record may have to wait for ever.
    Report(Arc<Ballot>),
    /// How far his votes have gone in a stream. They never go back.
    Said { packer: OwnerCommit, count: u32 },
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
            Self::Said { packer, count } => {
                out.push(5);
                packer.encode(out);
                count.encode(out);
            }
            Self::Proof(p) => {
                out.push(6);
                p.encode(out);
            }
            Self::Report(b) => {
                out.push(4);
                b.encode(out);
            }
        }
    }
}
impl Decode for LogEntry {
    const MAX_BYTES: usize = usize::MAX;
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
            5 => Self::Said {
                packer: Decode::decode(r)?,
                count: r.u32()?,
            },
            4 => Self::Report(Arc::new(Decode::decode(r)?)),
            6 => Self::Proof(Arc::new(Decode::decode(r)?)),
            _ => return Err(CoreError::Invalid("log entry")),
        })
    }
}

/// An unsigned vote or report with everything that travels beside it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ballot {
    pub vote: Vote,
    pub heads: Vec<Head>,
    /// For each head.
    pub bits: Vec<Bits>,
    /// His own packets since his last vote.
    pub packets: Vec<Arc<Packet>>,
    /// With a report: parents without a record. Their counts go into the
    /// block with it, see [`crate::records::CloseError::ParentOpen`].
    pub parents: Vec<PaymentId>,
    /// S7.4, with a report.
    pub missing: Vec<PaymentId>,
}
impl Encode for Ballot {
    fn encode(&self, out: &mut Vec<u8>) {
        self.vote.encode(out);
        put_list(out, &self.heads);
        for b in &self.bits {
            put_list(out, &b.pieces());
        }
        put_length(out, self.packets.len());
        for p in &self.packets {
            p.encode(out);
        }
        put_list(out, &self.parents);
        put_list(out, &self.missing);
    }
}
impl Decode for Ballot {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let vote = Decode::decode(r)?;
        let heads: Vec<Head> = r.list(MAX_HEADS, "stream heads")?;
        let mut bits = Vec::new();
        for _ in &heads {
            let pieces: Vec<Piece> = r.list(MAX_STREAM, "bits")?;
            bits.push(Bits::default().turn(&pieces, u32::MAX, MAX_STREAM)?);
        }
        let packets: Vec<Packet> = r.list(MAX_STREAM, "packets")?;
        Ok(Self {
            vote,
            heads,
            bits,
            packets: packets.into_iter().map(Arc::new).collect(),
            parents: r.list(usize::MAX, "parents")?,
            missing: r.list(usize::MAX, "missing proofs")?,
        })
    }
}
impl Ballot {
    /// Send [`TrueVote::msg_since`] his last one, or [`TrueVote::msg`].
    pub fn sign(&self, network: &GenesisHash, key: &KeyPair) -> bhram_core::Result<TrueVote> {
        SignedVote::sign(self.vote.clone(), network, key).map(|s| self.with(s))
    }
    pub(crate) fn with(&self, signed: SignedVote) -> TrueVote {
        TrueVote::own(
            signed,
            self.heads.clone(),
            self.bits.clone(),
            self.missing.clone(),
        )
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
    /// How many of these spend a note.
    waiting_for: BTreeMap<Spend, usize>,
    streams: Streams,
    /// The epoch before: others may still need its packets for his report.
    streams_before: Streams,
    /// His newest report.
    report: Option<Arc<Ballot>>,
    /// How many packets of each stream he has looked through, and what
    /// he has not echoed of them.
    seen: BTreeMap<OwnerCommit, (usize, Bits)>,
    /// The same as his last vote had it, and as his log has it.
    said: BTreeMap<OwnerCommit, usize>,
    /// The same by payment: where each one stands that he has not echoed.
    open: BTreeMap<PaymentId, Vec<(OwnerCommit, u32)>>,
    to_pack: Vec<PaymentId>,
    /// Echoed, and in no stream that his votes name; and since when his
    /// votes had to leave it out.
    uncovered: BTreeMap<PaymentId, Option<u64>>,
    /// Packers who signed two streams.
    caught: BTreeSet<OwnerCommit>,
    /// Payments he packed in this epoch.
    mine: BTreeSet<PaymentId>,
    /// Payments known to be final: not packed again.
    finished: BTreeSet<PaymentId>,
    unsent: Vec<Arc<Packet>>,
    /// S7: payments whose proof he has, and those he asked for in vain.
    proofs: BTreeSet<PaymentId>,
    in_vain: BTreeSet<PaymentId>,
    /// S7.5: packers with little room in this epoch.
    small: BTreeSet<OwnerCommit>,
    /// He was stopped in this epoch, and does not know what had come.
    stopped: bool,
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
            waiting_for: BTreeMap::new(),
            streams: Streams::new(0),
            streams_before: Streams::new(0),
            report: None,
            seen: BTreeMap::new(),
            said: BTreeMap::new(),
            open: BTreeMap::new(),
            to_pack: Vec::new(),
            uncovered: BTreeMap::new(),
            caught: BTreeSet::new(),
            mine: BTreeSet::new(),
            finished: BTreeSet::new(),
            unsent: Vec::new(),
            proofs: BTreeSet::new(),
            in_vain: BTreeSet::new(),
            small: BTreeSet::new(),
            stopped: false,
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
                LogEntry::Proof(p) => m.streams.proved(p),
                LogEntry::Report(b) => m.report = Some(b),
                LogEntry::Said { packer, count } => {
                    let count = usize::try_from(count).unwrap_or(usize::MAX);
                    m.said.insert(packer, count);
                }
                LogEntry::Retired => m.seat = Seat::Retired,
            }
        }
        if disk == Disk::Restored {
            m.retire();
        }
        m.streams.only_proved(&key);
        // Echoed, and stopped before it was packed. Any member may pack
        // what he knows, so it does no harm if others have it too.
        let packed: BTreeSet<PaymentId> = m
            .streams
            .packers()
            .flat_map(|p| m.streams.packets(p))
            .flat_map(|p| p.ids.iter().copied())
            .collect();
        for id in m.echoed.keys().filter(|id| !packed.contains(id)) {
            m.mine.insert(*id);
            m.to_pack.push(*id);
        }
        m.stopped = true;
        m.look();
        if let Some(b) = m.report(records).cloned() {
            m.step.ballots.push(Ballot::clone(&b));
        }
        m
    }
    /// His last report, until the record of its epoch is there. Send it
    /// again from time to time.
    pub fn report(&self, records: &Records) -> Option<&Arc<Ballot>> {
        self.report
            .as_ref()
            .filter(|b| b.vote.epoch > records.newest() && !self.is_retired())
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
    /// Packets of this epoch or the one before, for whoever is missing
    /// some.
    pub fn streams(&self, epoch: Epoch) -> Option<&Streams> {
        [&self.streams, &self.streams_before]
            .into_iter()
            .find(|s| s.epoch() == epoch)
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
            || (v.epoch == now && v.report)
            || (v.epoch == now && self.said_more(vote));
        if forgot {
            self.retire();
        }
    }

    /// Does this vote of his echo what his book does not have?
    fn said_more(&self, vote: &TrueVote) -> bool {
        self.open.values().flatten().any(|(packer, p)| {
            let count = vote.head(packer).map_or(0, |h| h.count);
            let count = usize::try_from(count).unwrap_or(usize::MAX);
            // Number of the packet with this place.
            let packets = self.streams.packets(packer);
            let n = packets.partition_point(|q| q.first <= *p);
            n > 0 && n <= count && vote.echoes_at(packer, Some(*p))
        })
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
        let result = self.try_echo(records, w);
        // S7.5: a slip that is good for nothing is no delivery.
        if self.waiting.contains_key(&id) {
            self.streams.delivered(&id);
        }
        result
    }
    fn try_echo(&mut self, records: &Records, w: Waiting) -> Result<Echo, Refused> {
        let id = w.slip.id();
        let later = w.slip.payment().proof_later;
        let result = self.may_echo(records, &w);
        match result {
            Ok((epoch, echo)) => {
                self.drop_waiting(&id);
                if echo == Echo::New {
                    self.enter(epoch, &w.slip);
                    self.log(LogEntry::Echo {
                        epoch,
                        slip: w.slip,
                    });
                }
                // S7.2: only with the proof in hand.
                let ready = !later || self.proofs.contains(&id);
                if w.pack && ready && self.mine.insert(id) {
                    self.uncovered.remove(&id);
                    self.to_pack.push(id);
                }
                Ok(echo)
            }
            Err(why) => {
                let dead = matches!(why, Refused::RanOut | Refused::TooLong) || self.is_retired();
                self.drop_waiting(&id);
                if !dead && !self.keep_waiting(w) {
                    return Err(Refused::Full);
                }
                Err(why)
            }
        }
    }
    fn keep_waiting(&mut self, w: Waiting) -> bool {
        let spends = &w.slip.payment().spends;
        let full = |s: &Spend| {
            let n = self.waiting_for.get(s).copied().unwrap_or(0);
            n >= MAX_WAITING_PER_NOTE
        };
        if self.waiting.len() >= MAX_WAITING || spends.iter().any(full) {
            return false;
        }
        for s in spends {
            let n = self.waiting_for.entry(*s).or_default();
            *n = n.saturating_add(1);
        }
        self.waiting.insert(w.slip.id(), w);
        true
    }
    fn drop_waiting(&mut self, id: &PaymentId) {
        let Some(w) = self.waiting.remove(id) else {
            return;
        };
        for s in &w.slip.payment().spends {
            if let Some(n) = self.waiting_for.get_mut(s) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    self.waiting_for.remove(s);
                }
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
            // Record e-1 itself, not only a newer one: G2 asks for it.
            if !records.permits(before, &w.slip) || !permitted {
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
        self.streams.delivered(&slip.id());
        let open = self.open.remove(&slip.id()).unwrap_or_default();
        if open.is_empty() {
            self.uncovered.insert(slip.id(), None);
        }
        for (packer, p) in open {
            if let Some((_, bits)) = self.seen.get_mut(&packer) {
                bits.set([p], |_| false);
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
        let Some(head) = by.head(&packer) else {
            return Ok(Vec::new());
        };
        if self.caught.contains(&packer) {
            return Err(StreamError::Fork { packer });
        }
        if self.owes_too_much(records, &packer) {
            return Err(StreamError::NoRoom { packer });
        }
        let room = if self.small.contains(&packer) {
            SMALL_ROOM
        } else {
            ROOM
        };
        // S7.5: he never has more in one stream without an echo.
        let known = self.streams.packets(&packer).len();
        let more = packets
            .iter()
            .filter(|p| p.packer == packer && p.number < head.count)
            .filter(|p| usize::try_from(p.number).is_ok_and(|n| n >= known))
            .flat_map(|p| &p.ids)
            .filter(|id| !self.echoed.contains_key(id))
            .count();
        let open = self.seen.get(&packer).map_or(0, |(_, b)| b.count());
        if open.saturating_add(more) > ROOM {
            return Err(StreamError::NoRoom { packer });
        }
        let has = |id: &PaymentId| self.echoed.contains_key(id) || self.waiting.contains_key(id);
        let new = match self.streams.extend(head, packets, room, has) {
            Ok(new) => new,
            Err(why) => {
                if why == (StreamError::Fork { packer }) {
                    self.caught(packer);
                }
                return Err(why);
            }
        };
        let mut missing = Vec::new();
        for p in new {
            missing.extend(
                p.ids
                    .iter()
                    .filter(|id| !self.echoed.contains_key(id) && !self.waiting.contains_key(id)),
            );
            self.log(LogEntry::Packet(p));
        }
        if let Some(p) = by.stream_proof() {
            if self
                .streams
                .proof(&packer)
                .is_none_or(|old| old.head.count < p.head.count)
            {
                let p = Arc::new(p);
                self.streams.proved(p.clone());
                self.log(LogEntry::Proof(p));
            }
        }
        self.look();
        Ok(missing)
    }
    /// The payments in these packets that he has neither echoed nor kept.
    /// After [`StreamError::NoRoom`]: get their slips, give them to
    /// [`Member::slip`], and then the packets again. What he can echo and
    /// still not cover with the packer's stream he packs himself.
    pub fn unknown(&self, packets: &[Arc<Packet>]) -> Vec<PaymentId> {
        let ids = packets.iter().flat_map(|p| &p.ids);
        ids.filter(|id| !self.echoed.contains_key(id) && !self.waiting.contains_key(id))
            .copied()
            .collect()
    }
    /// This packer signed two streams ([`crate::count::Evidence`], G4). He
    /// takes no more packets of him in this epoch. What he has named of
    /// his stream he goes on naming, and packs it himself as well: others
    /// may have the other stream.
    pub fn caught(&mut self, packer: OwnerCommit) {
        if packer == self.key || !self.caught.insert(packer) {
            return;
        }
        let ids = self.streams.packets(&packer).iter().flat_map(|p| &p.ids);
        let mine: Vec<PaymentId> = ids
            .filter(|id| self.echoed.contains_key(id))
            .copied()
            .collect();
        for id in mine {
            self.pack_himself(id);
        }
    }
    fn pack_himself(&mut self, id: PaymentId) {
        // S7.2: only with the proof in hand.
        let later = |s: &Arc<Slip>| s.payment().proof_later && !self.proofs.contains(&id);
        if self.echoed.get(&id).is_none_or(later) {
            return;
        }
        self.uncovered.remove(&id);
        if self.mine.insert(id) {
            self.to_pack.push(id);
        }
    }
    /// S7.3. Open payments in the records, and those of this epoch that
    /// no record knows yet.
    fn owes_too_much(&self, records: &Records, packer: &OwnerCommit) -> bool {
        let Some((bond, room)) = self.epoch().and_then(|e| records.room(e, packer)) else {
            return true;
        };
        let open = |s: &&Arc<Slip>| {
            let id = s.id();
            s.payment().proof_later
                && !self.proofs.contains(&id)
                && !records.is_open(&id)
                && self.streams.is_in(packer, &id)
        };
        let here = self.echoed.values().filter(open).count() as u64;
        records.owing(&bond).saturating_add(here) > room
    }
    /// S7: he has checked the proof of this payment. Before
    /// [`Member::slip`] if he is to pack it.
    pub fn proof(&mut self, id: PaymentId) {
        self.in_vain.remove(&id);
        self.proofs.insert(id);
    }
    /// S7.4: he has asked others for the proof of an open payment, and
    /// nobody has it. His next report says so, if it is due.
    pub fn no_proof(&mut self, id: PaymentId) {
        if !self.proofs.contains(&id) {
            self.in_vain.insert(id);
        }
    }

    /// Looks through the packets that are new. Nothing is ever full: what
    /// he cannot echo is a bit, and costs whoever packed it more than him.
    fn look(&mut self) {
        for packer in self.streams.packers() {
            let (head, bits) = self.seen.entry(*packer).or_default();
            let mut open = Vec::new();
            for p in self.streams.packets(packer).iter().skip(*head) {
                for (i, id) in p.ids.iter().enumerate() {
                    if self.echoed.contains_key(id) {
                        self.uncovered.remove(id);
                        continue;
                    }
                    if let Some(at) = p.place(i) {
                        open.push(at);
                        self.open.entry(*id).or_default().push((*packer, at));
                    }
                }
            }
            bits.set(open, |_| true);
            *head = self.streams.packets(packer).len();
        }
    }
    /// The node has seen a valid count of it: he does not pack it again
    /// in the next epoch.
    pub fn finished(&mut self, id: &PaymentId) {
        if self.mine.contains(id) {
            self.finished.insert(*id);
        }
    }

    /// Until the stream has `most` packets. The rest waits for a later
    /// vote, or for the next epoch.
    fn pack(&mut self, epoch: Epoch, most: usize) {
        while !self.to_pack.is_empty() {
            let mine = self.streams.packets(&self.key);
            let number = mine.len();
            let first = mine.last().map_or(Some(0), |p| p.place(p.ids.len()));
            let (Some(first), Ok(n)) = (first, u32::try_from(number)) else {
                break;
            };
            let ids: Vec<PaymentId> = self.to_pack.iter().take(MAX_PACKET).copied().collect();
            let packed = ids.len();
            let packet = Arc::new(Packet {
                epoch,
                packer: self.key,
                number: n,
                first,
                ids,
            });
            if number >= most || !self.streams.push(packet.clone()) {
                break;
            }
            self.to_pack.drain(..packed);
            self.log(LogEntry::Packet(packet.clone()));
            self.unsent.push(packet);
        }
    }
    fn ballot(&mut self, records: &Records, now: u64, report: bool) -> bool {
        let Seat::Open { epoch, since } = self.seat else {
            return false;
        };
        if !records.may_vote(epoch, &self.key) {
            return false;
        }
        let most = if report {
            MAX_PACKETS
        } else {
            packets_until(now.saturating_sub(since), records.times().epoch_ms)
        };
        // Echoed for a second, and no packer has it, or he cannot take
        // that packer's stream: his own can be read by everybody.
        let mut old = Vec::new();
        for (id, since) in &mut self.uncovered {
            let since = *since.get_or_insert(now);
            if report || now.saturating_sub(since) >= PACK_AFTER_MS {
                old.push(*id);
            }
        }
        for id in old {
            self.pack_himself(id);
        }
        self.pack(epoch, most);
        self.look();
        // The last guard: this vote may not take back an earlier one. It
        // can only happen with a damaged log, and then the key is not
        // safe any more.
        let back = |(p, n): (&OwnerCommit, &usize)| self.seen.get(p).is_none_or(|(h, _)| h < n);
        if self.said.iter().any(back) {
            self.retire();
            return false;
        }
        let mut heads = Vec::new();
        let mut all_bits = Vec::new();
        for (packer, (n, bits)) in self.seen.iter().filter(|(_, (n, _))| *n > 0) {
            let Some(h) = self.streams.head(packer, *n, bits.root()) else {
                continue;
            };
            if self.said.insert(*packer, *n) != Some(*n) {
                self.step.write.push(LogEntry::Said {
                    packer: *packer,
                    count: h.count,
                });
            }
            heads.push(h);
            all_bits.push(bits.clone());
        }
        let parents: BTreeSet<PaymentId> = if report {
            self.echoed
                .values()
                .flat_map(|s| s.payment().parents.iter().copied())
                .filter(|q| !records.is_spent_by(q))
                .collect()
        } else {
            BTreeSet::new()
        };
        self.in_vain.retain(|id| records.is_open(id));
        let missing: Vec<PaymentId> = if report {
            let due = self.in_vain.iter().filter(|id| records.is_due(epoch, id));
            due.take(MAX_MISSING).copied().collect()
        } else {
            Vec::new()
        };
        let vote = Vote::new(epoch, self.key, now, report, &heads, &missing);
        let ballot = Ballot {
            vote,
            heads,
            bits: all_bits,
            packets: core::mem::take(&mut self.unsent),
            parents: parents.into_iter().collect(),
            missing,
        };
        if report {
            let ballot = Arc::new(ballot.clone());
            self.log(LogEntry::Report(ballot.clone()));
            self.report = Some(ballot);
        }
        self.step.ballots.push(ballot);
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
                // The open epoch first, however late he is: without his
                // report its record might never come. He has signed
                // nothing, so nothing can go wrong. Only who has no seat
                // there begins with the one after.
                let has = |e: Epoch| records.list(e).is_some_and(|l| l.has(&self.key));
                let e = if has(next) || !has(next.saturating_add(1)) {
                    next
                } else if front > next {
                    next.saturating_add(1)
                } else {
                    return false;
                };
                if !has(e) {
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
        let needed = |id: &PaymentId| {
            records.is_open(id) || self.echoed.contains_key(id) || self.waiting.contains_key(id)
        };
        self.proofs.retain(needed);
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
            self.drop_waiting(&w.slip.id());
            self.keep_waiting(w);
        }
        self.step.forget_before = epoch.saturating_sub(1);
    }
    fn open(&mut self, epoch: Epoch, since: u64) {
        if self.is_retired() {
            return;
        }
        self.seat = Seat::Open { epoch, since };
        // S7.5: whoever did not deliver has little room now.
        let all = self.streams.packers();
        let lazy = all.filter(|p| !self.stopped && self.streams.bare(p) > SMALL_ROOM);
        self.small = lazy.copied().collect();
        self.stopped = false;
        // S5: of the older books only the last one binds (M2).
        self.pages.retain(|e, _| e.saturating_add(1) >= epoch);
        self.streams_before = core::mem::replace(&mut self.streams, Streams::new(epoch));
        self.echoed.clear();
        self.seen.clear();
        self.said.clear();
        self.open.clear();
        self.to_pack.clear();
        self.uncovered.clear();
        self.caught.clear();
        self.mine.clear();
        self.finished.clear();
        self.unsent.clear();
    }
    #[cfg(test)]
    pub(crate) fn forget_waiting(&mut self) {
        self.waiting.clear();
        self.waiting_for.clear();
    }
    /// Tries the kept slips again: after a new record, or in a new epoch.
    pub fn retry(&mut self, records: &Records) {
        let all = core::mem::take(&mut self.waiting);
        self.waiting_for.clear();
        for w in all.into_values() {
            // The answer stands in `waiting` again if it is no.
            let _ = self.try_echo(records, w);
        }
    }
}
