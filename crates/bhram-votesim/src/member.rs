//! One member's machine: the real engine and what a node does around it.

use crate::gossip::{Bundle, Gossip, Key, Talk};
use crate::net::{Us, MS, SEC};
use crate::rng::Rng;
use crate::sched::Cx;
use crate::world::{bond_key, vote_key, Load, Msg, Paid, Setup, CHECK_VOTE, SIGN, T0};
use bhram_core::{Encode, OwnerCommit};
use bhram_vote::counter::{AddError, Counter};
use bhram_vote::list::NewKey;
use bhram_vote::member::{Ballot, Disk, Echo, LogEntry, Member};
use bhram_vote::records::Records;
use bhram_vote::sim::unsigned;
use bhram_vote::streams::StreamError;
use bhram_vote::types::PaymentId;
use bhram_vote::vote::TrueVote;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

const TURN: u64 = 1;
const VOTE: u64 = 2;
const WANT: u64 = 3;
const COMPARE: u64 = 4;
const BACKUP: u64 = 5;
const RESTORE: u64 = 6;
const TELL: u64 = 7;
const SECOND: u64 = 8;

/// The second packer waits so long for the first one.
const SECOND_WAITS: Us = 400 * MS;
/// A counter tells its news this often.
const TELL_EVERY: Us = 50 * MS;
/// A question is forgotten unless it is asked again.
const QUESTION: Us = 90 * SEC;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Habit {
    Honest,
    Silent,
    /// Keeps two books: one that saw the first of two rivals, one that
    /// saw the second, and shows each payee the book he likes. As a
    /// packer he throws payments away.
    Lying,
}

/// One book. An honest machine has one, or two for the moment in which a
/// new key takes over.
struct Mind {
    member: Member,
    /// A liar's book for the rivals of this side.
    side: Option<bool>,
    latest: Option<Arc<TrueVote>>,
    /// Next bundle to read, for each stream of `epoch`.
    epoch: u64,
    next: Vec<u32>,
    /// He knows more than his last vote says.
    news: bool,
}

struct Question {
    from: u32,
    id: PaymentId,
    until: Us,
    /// Whose votes of which epoch he has already got.
    told: BTreeSet<(u64, OwnerCommit)>,
    /// A counter's answer has changed since it was told.
    dirty: Option<u64>,
}

/// The part of a counter.
#[derive(Default)]
struct Count {
    counter: Counter,
    /// Votes that name packets this machine does not have yet.
    waiting: BTreeMap<OwnerCommit, Arc<TrueVote>>,
    telling: bool,
}

pub struct Node {
    me: u32,
    habit: Habit,
    setup: Arc<Setup>,
    records: Arc<Records>,
    /// This machine's clock is wrong by so much.
    skew: i64,
    minds: Vec<Mind>,
    generation: u32,
    gossip: Gossip<Load>,
    slips: BTreeMap<PaymentId, Arc<Paid>>,
    /// As a packer: his stream's place, the next bundle of his epoch, and
    /// what he has handed out already.
    slot: Option<u8>,
    sent: (u64, u32),
    first_time: BTreeSet<PaymentId>,
    to_pack: bool,
    /// Seen in somebody's packet.
    packed: BTreeSet<PaymentId>,
    second: VecDeque<(Us, Arc<Paid>)>,
    questions: Vec<Question>,
    count: Option<Count>,
    voted_at: Us,
    vote_timer: bool,
    reported_at: Us,
    /// The disk, for a machine that will lose it.
    restore: Option<Us>,
    disk: Vec<LogEntry>,
    copy: Vec<LogEntry>,
    /// Bytes written to disk.
    pub written: u64,
}

impl Node {
    pub fn new(
        me: u32,
        habit: Habit,
        setup: Arc<Setup>,
        records: Arc<Records>,
        neighbours: Vec<u32>,
        restore: Option<Us>,
        rng: &mut Rng,
    ) -> Self {
        let sides: &[Option<bool>] = if habit == Habit::Lying {
            &[Some(false), Some(true)]
        } else {
            &[None]
        };
        let count = setup.counters(me).contains(&me).then(Count::default);
        Self {
            me,
            habit,
            slot: setup.packers.iter().position(|p| *p == me).map(|s| s as u8),
            minds: sides
                .iter()
                .map(|side| Mind::new(Member::new(vote_key(me, 0)), *side))
                .collect(),
            skew: rng.below(1_000) as i64 - 500,
            setup,
            records,
            generation: 0,
            gossip: Gossip::new(neighbours),
            slips: BTreeMap::new(),
            sent: (0, 0),
            first_time: BTreeSet::new(),
            to_pack: false,
            packed: BTreeSet::new(),
            second: VecDeque::new(),
            questions: Vec::new(),
            count,
            voted_at: 0,
            vote_timer: false,
            reported_at: 0,
            restore,
            disk: Vec::new(),
            copy: Vec::new(),
            written: 0,
        }
    }
    fn clock(&self, now: Us) -> u64 {
        (T0 + now / 1_000).saturating_add_signed(self.skew)
    }

    pub fn timer(&mut self, cx: &mut Cx<'_, Msg>, tag: u64) {
        match tag {
            0 => {
                cx.after(cx.rng.below(2 * SEC), COMPARE);
                if let Some(at) = self.restore {
                    // The copy is as old as half an epoch.
                    let old = (self.setup.plan.epoch_ms * MS / 2).min(at / 2);
                    cx.after(at - old, BACKUP);
                    cx.after(at, RESTORE);
                }
                self.turn(cx);
                cx.after(SEC, TURN);
            }
            TURN => {
                self.turn(cx);
                self.report_again(cx);
                self.questions.retain(|q| q.until > cx.now);
                cx.after(SEC, TURN);
            }
            VOTE => {
                self.vote_timer = false;
                self.vote_soon(cx);
            }
            WANT => self.gossip.ask(cx, WANT),
            COMPARE => {
                self.gossip.compare(cx);
                cx.after(2 * SEC, COMPARE);
            }
            BACKUP => self.copy = self.disk.clone(),
            RESTORE => self.lose_disk(cx),
            TELL => self.tell(cx),
            SECOND => self.pack_second(cx),
            _ => {}
        }
    }

    pub fn message(&mut self, cx: &mut Cx<'_, Msg>, from: u32, msg: Msg) {
        match msg {
            Msg::Slip(p) => self.from_wallet(cx, p),
            Msg::Junk => cx.work(100),
            Msg::Gossip(t) => {
                if let Some(b) = self.gossip.hear(cx, from, t, WANT) {
                    self.bundle(cx, &b);
                }
            }
            Msg::Need(ids) => {
                let have: Vec<_> = ids.iter().filter_map(|i| self.slips.get(i).cloned()).collect();
                if !have.is_empty() {
                    let bytes = have.iter().map(|p| p.bytes).sum();
                    cx.send(from, bytes, Msg::Slips(have));
                }
            }
            Msg::Slips(slips) => {
                for p in slips {
                    self.slip(cx, &p);
                }
                self.vote_soon(cx);
            }
            Msg::Vote(v) => {
                cx.work(CHECK_VOTE);
                self.counted(cx, v);
            }
            Msg::Ask(id) => self.asked(cx, from, id),
            Msg::Open { id, epoch, points } => self.open(cx, from, id, epoch, points),
            Msg::Thanks => {}
            Msg::Records(r) => self.record(cx, r),
            Msg::Cover(..)
            | Msg::Held { .. }
            | Msg::Bill(_)
            | Msg::Report(_)
            | Msg::NewKey(..) => {}
        }
    }

    // --- payments -------------------------------------------------------

    fn from_wallet(&mut self, cx: &mut Cx<'_, Msg>, p: Arc<Paid>) {
        if self.slot.is_none() || self.habit == Habit::Lying {
            return;
        }
        let id = p.slip.id();
        if self.packed.contains(&id) {
            return;
        }
        // W2: two packers get every slip. The first one named packs at
        // once, the other only when it does not show up.
        self.slip(cx, &p);
        let first = id.0 .0[0] % 2 == self.slot.unwrap_or(0) % 2;
        if first {
            self.pack(&p);
        } else {
            self.second.push_back((cx.now + SECOND_WAITS, p));
            cx.after(SECOND_WAITS, SECOND);
        }
        self.vote_soon(cx);
    }
    fn pack_second(&mut self, cx: &mut Cx<'_, Msg>) {
        while self.second.front().is_some_and(|(at, _)| *at <= cx.now) {
            if let Some((_, p)) = self.second.pop_front() {
                if !self.packed.contains(&p.slip.id()) {
                    self.pack(&p);
                }
            }
        }
        self.vote_soon(cx);
    }
    fn pack(&mut self, p: &Arc<Paid>) {
        for m in &mut self.minds {
            let done = m.member.slip(&self.records, Arc::clone(&p.slip), true, true);
            if done.is_ok() {
                self.packed.insert(p.slip.id());
                self.first_time.insert(p.slip.id());
                self.to_pack = true;
            }
        }
    }
    /// Checks a slip once and shows it to the book.
    fn slip(&mut self, cx: &mut Cx<'_, Msg>, p: &Arc<Paid>) {
        let id = p.slip.id();
        if !self.slips.contains_key(&id) {
            cx.work(p.check);
            self.slips.insert(id, Arc::clone(p));
        }
        for m in &mut self.minds {
            m.slip(&self.records, p);
        }
    }

    fn bundle(&mut self, cx: &mut Cx<'_, Msg>, b: &Arc<Bundle<Load>>) {
        cx.work(CHECK_VOTE);
        for p in &b.load.slips {
            self.slip(cx, p);
        }
        self.packed
            .extend(b.load.packets.iter().flat_map(|p| p.ids.iter().copied()));
        self.catch_up(cx);
        self.vote_soon(cx);
    }
    /// Reads every bundle that is next in its stream.
    fn catch_up(&mut self, cx: &mut Cx<'_, Msg>) {
        let mut need: BTreeMap<u32, BTreeSet<PaymentId>> = BTreeMap::new();
        for m in &mut self.minds {
            m.catch_up(&self.records, &self.gossip, &self.slips, &self.setup, &mut need);
        }
        for (packer, ids) in need {
            if packer != self.me {
                let ids: Vec<_> = ids.into_iter().collect();
                cx.send(packer, 32 * ids.len(), Msg::Need(ids));
            }
        }
        self.recount(cx);
    }

    // --- votes ----------------------------------------------------------

    /// Votes when somebody waits for it, and not too often.
    fn vote_soon(&mut self, cx: &mut Cx<'_, Msg>) {
        let plan = &self.setup.plan;
        let news = self.minds.iter().any(|m| m.news);
        let asked = plan.sampled
            || self.questions.iter().any(|q| {
                self.slips.contains_key(&q.id)
                    && self.minds.iter().any(|m| {
                        let key = m.member.epoch().map(|e| (e, *m.member.key()));
                        key.is_some_and(|k| !q.told.contains(&k))
                    })
            });
        if !(self.to_pack || (news && asked)) {
            return;
        }
        // Every bundle carries a whole vote, so packets are gathered
        // longer than votes.
        let pause = if news && asked && !self.to_pack {
            plan.vote_ms
        } else {
            plan.pack_ms
        };
        let free = self.voted_at + pause * MS;
        if cx.now < free {
            if !self.vote_timer {
                self.vote_timer = true;
                cx.after(free - cx.now, VOTE);
            }
            return;
        }
        self.voted_at = cx.now;
        self.to_pack = false;
        let now = self.clock(cx.now);
        for m in &mut self.minds {
            m.news = false;
            m.member.vote(&self.records, now);
        }
        self.flush(cx);
        self.answer(cx);
    }

    /// Writes what has to be written, then sends the votes.
    fn flush(&mut self, cx: &mut Cx<'_, Msg>) {
        for at in 0..self.minds.len() {
            let step = self.minds[at].member.take();
            for e in step.write() {
                self.written += e.to_bytes().len() as u64;
            }
            if self.restore.is_some() {
                self.disk.extend(step.write().iter().cloned());
            }
            for ballot in step.written() {
                self.ballot(cx, at, &ballot);
            }
        }
    }
    fn ballot(&mut self, cx: &mut Cx<'_, Msg>, at: usize, ballot: &Ballot) {
        cx.work(SIGN);
        let vote = Arc::new(unsigned(ballot).expect("the engine's own ballot"));
        let bytes = vote.msg().to_bytes().len();
        let epoch = ballot.vote.epoch;
        if ballot.vote.report {
            // A liar shows the block only one of his books.
            if at == 0 {
                self.reported_at = cx.now;
                cx.send(self.setup.chain, bytes, Msg::Report(Arc::clone(&vote)));
            }
        }
        if let (Some(slot), false) = (self.slot, ballot.packets.is_empty()) {
            if self.sent.0 != epoch {
                self.sent = (epoch, 0);
            }
            let ids = ballot.packets.iter().flat_map(|p| &p.ids);
            // Packed again in a later epoch: the others have the slip.
            let slips: Vec<_> = ids
                .filter(|i| self.first_time.remove(i))
                .filter_map(|i| self.slips.get(i).cloned())
                .collect();
            let size = bytes
                + ballot.packets.iter().map(|p| p.to_bytes().len()).sum::<usize>()
                + slips.iter().map(|p| p.bytes).sum::<usize>();
            let b = Arc::new(Bundle {
                key: Key {
                    epoch: epoch as u32,
                    slot,
                    number: self.sent.1,
                },
                bytes: size,
                load: Load {
                    vote: Arc::clone(&vote),
                    packets: ballot.packets.clone(),
                    slips,
                },
            });
            self.sent.1 += 1;
            self.gossip.publish(cx, &b);
        }
        self.minds[at].latest = Some(Arc::clone(&vote));
        if self.setup.plan.sampled {
            let counters = self.setup.counters(self.me).to_vec();
            for (i, c) in counters.iter().enumerate() {
                let mine = self.habit != Habit::Lying || i % self.minds.len() == at;
                if !mine {
                    continue;
                }
                if *c == self.me {
                    self.counted(cx, Arc::clone(&vote));
                } else {
                    cx.send(*c, bytes, Msg::Vote(Arc::clone(&vote)));
                }
            }
        }
    }

    // --- answers to payees ----------------------------------------------

    fn asked(&mut self, cx: &mut Cx<'_, Msg>, from: u32, id: PaymentId) {
        // Asked again: he misses something, so everything goes again.
        self.questions.retain(|q| q.from != from);
        self.questions.push(Question {
            from,
            id,
            until: cx.now + QUESTION,
            told: BTreeSet::new(),
            dirty: None,
        });
        if self.count.is_some() {
            self.recheck(None);
            self.tell_soon(cx);
        } else {
            self.answer(cx);
            self.vote_soon(cx);
        }
    }
    /// Up to about 1,000 members: each one's own vote to the payee.
    fn answer(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.setup.plan.sampled {
            return;
        }
        for q in &mut self.questions {
            for m in &self.minds {
                let Some(v) = &m.latest else { continue };
                let key = (v.vote().epoch, v.vote().member);
                if q.told.contains(&key) {
                    continue;
                }
                let streams = m.member.streams(key.0);
                if let Some(c) = streams.and_then(|s| s.cover(v, &q.id)) {
                    q.told.insert(key);
                    cx.send(q.from, c.to_bytes().len(), Msg::Cover(q.id, Box::new(c)));
                }
            }
        }
    }

    // --- counting for a group -------------------------------------------

    fn counted(&mut self, cx: &mut Cx<'_, Msg>, vote: Arc<TrueVote>) {
        let Some(count) = &mut self.count else { return };
        let key = vote.vote().member;
        match add(&mut count.counter, &self.records, &self.minds[0].member, &vote) {
            Ok(()) => {
                count.waiting.remove(&key);
                self.recheck(Some(&vote));
                self.tell_soon(cx);
            }
            Err(AddError::Stream(_) | AddError::Epoch) => {
                let old = count.waiting.get(&key);
                if old.is_none_or(|o| o.vote().time <= vote.vote().time) {
                    count.waiting.insert(key, vote);
                }
            }
            // An honest counter shows nothing of a member who takes his
            // word back; his older vote still counts.
            Err(_) => {}
        }
    }
    /// After new packets: votes that waited for them.
    fn recount(&mut self, cx: &mut Cx<'_, Msg>) {
        let Some(count) = &mut self.count else { return };
        for v in std::mem::take(&mut count.waiting).into_values() {
            self.counted(cx, v);
        }
    }
    /// Which questions does this vote (or do all votes) answer?
    fn recheck(&mut self, vote: Option<&Arc<TrueVote>>) {
        let Some(count) = &self.count else { return };
        let Some(epoch) = vote.map(|v| v.vote().epoch).or(self.minds[0].member.epoch()) else {
            return;
        };
        let Some(streams) = count.counter.streams(epoch) else {
            return;
        };
        let all: Vec<&Arc<TrueVote>> = match vote {
            Some(v) => vec![v],
            None => (self.records.list(epoch).into_iter())
                .flat_map(|l| l.members())
                .filter_map(|m| count.counter.vote_of(epoch, &m.vote_key))
                .collect(),
        };
        for q in &mut self.questions {
            if vote.is_none() && !q.told.is_empty() {
                continue;
            }
            for v in &all {
                let key = (epoch, v.vote().member);
                if !q.told.contains(&key) && streams.covers(v, &q.id) {
                    q.told.insert(key);
                    q.dirty = Some(epoch);
                }
            }
        }
    }
    fn tell_soon(&mut self, cx: &mut Cx<'_, Msg>) {
        if let Some(c) = &mut self.count {
            if !c.telling && self.questions.iter().any(|q| q.dirty.is_some()) {
                c.telling = true;
                cx.after(TELL_EVERY, TELL);
            }
        }
    }
    fn tell(&mut self, cx: &mut Cx<'_, Msg>) {
        if let Some(c) = &mut self.count {
            c.telling = false;
        }
        for q in &mut self.questions {
            let Some(epoch) = q.dirty.take() else { continue };
            let list = self.records.list(epoch);
            let held = q.told.iter().filter(|(e, _)| *e == epoch).map(|(_, m)| m);
            let weight = list.map_or(0, |l| l.weigh(held));
            // Payment, epoch, weight, and the root of the sum tree.
            cx.send(q.from, 32 + 8 + 16 + 32, Msg::Held { id: q.id, epoch, weight });
        }
    }
    fn open(
        &mut self,
        cx: &mut Cx<'_, Msg>,
        from: u32,
        id: PaymentId,
        epoch: u64,
        points: Option<Vec<u64>>,
    ) {
        let (Some(count), Some(list)) = (&self.count, self.records.list(epoch)) else {
            return;
        };
        let (Some(q), Some(streams)) = (
            self.questions.iter().find(|q| q.from == from && q.id == id),
            count.counter.streams(epoch),
        ) else {
            return;
        };
        let held: Vec<OwnerCommit> = (q.told.iter())
            .filter(|(e, _)| *e == epoch)
            .map(|(_, m)| *m)
            .collect();
        let chosen: BTreeSet<OwnerCommit> = match points {
            None => held.iter().copied().collect(),
            Some(points) => points
                .into_iter()
                .filter_map(|p| {
                    let mut sum = 0u64;
                    held.iter().copied().find(|m| {
                        sum += list.weight(m);
                        sum > p
                    })
                })
                .collect(),
        };
        // Path in the sum tree: a hash and a weight for each level.
        let path = 40 * (usize::BITS - held.len().leading_zeros()) as usize;
        for m in chosen {
            let vote = count.counter.vote_of(epoch, &m);
            if let Some(c) = vote.and_then(|v| streams.cover(v, &id)) {
                cx.send(from, c.to_bytes().len() + path, Msg::Cover(id, Box::new(c)));
            }
        }
    }

    // --- epochs, records, keys ------------------------------------------

    fn turn(&mut self, cx: &mut Cx<'_, Msg>) {
        let now = self.clock(cx.now);
        let front = (self.count.as_ref()).map_or(0, |c| c.counter.front(&self.records));
        let mut moved = false;
        for m in &mut self.minds {
            if m.member.turn(&self.records, now, front) {
                m.news = true;
                moved = true;
            }
        }
        if moved {
            self.to_pack = self.slot.is_some();
            self.flush(cx);
            let newest = self.minds.iter().filter_map(|m| m.member.epoch()).max();
            self.gossip.forget(newest.unwrap_or(0).saturating_sub(1) as u32);
            self.catch_up(cx);
            self.vote_soon(cx);
        }
    }
    fn report_again(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.reported_at + 10 * SEC > cx.now {
            return;
        }
        let Some(b) = self.minds[0].member.report(&self.records).cloned() else {
            return;
        };
        self.reported_at = cx.now;
        let vote = Arc::new(unsigned(&b).expect("the engine's own ballot"));
        let bytes = vote.msg().to_bytes().len();
        cx.send(self.setup.chain, bytes, Msg::Report(vote));
    }
    fn record(&mut self, cx: &mut Cx<'_, Msg>, r: Arc<Records>) {
        if r.newest() <= self.records.newest() {
            return;
        }
        self.records = r;
        if let Some(c) = &mut self.count {
            c.counter.forget(&self.records);
        }
        // What a record has settled needs no slip any more.
        let records = &self.records;
        self.slips.retain(|id, _| !records.is_spent_by(id));
        self.packed.retain(|id| !records.is_spent_by(id));
        // A new key of ours in the newest list: it starts now.
        let next = vote_key(self.me, self.generation + 1);
        let listed = |k: &OwnerCommit| {
            (0..=2).any(|e| self.records.may_vote(self.records.newest() + e, k))
        };
        if listed(&next) {
            self.generation += 1;
            self.minds.push(Mind::new(Member::new(next), None));
            cx.work(SIGN);
        }
        if self.minds.len() > 1 && self.habit != Habit::Lying {
            let last = self.minds.len() - 1;
            let mut i = 0;
            self.minds.retain(|m| {
                i += 1;
                i > last || (!m.member.is_retired() && listed(m.member.key()))
            });
        }
        for m in &mut self.minds {
            m.member.retry(&self.records);
            m.news = true;
        }
        self.turn(cx);
        self.flush(cx);
        self.recount(cx);
        self.vote_soon(cx);
    }
    /// The disk is put back to an old copy. Half of the owners know it
    /// (M4); the others go on as if nothing had happened, which is what
    /// the rules forbid, and count among the crooked.
    fn lose_disk(&mut self, cx: &mut Cx<'_, Msg>) {
        let knows = self.me % 2 == 0 || self.slot.is_some();
        let disk = if knows { Disk::Restored } else { Disk::Newest };
        let key = vote_key(self.me, self.generation);
        let copy = std::mem::take(&mut self.copy);
        let member = Member::restore(key, copy.iter().cloned(), disk, &self.records);
        self.disk = copy;
        self.minds = vec![Mind::new(member, None)];
        self.flush(cx);
        if knows {
            let bond = bond_key(self.me);
            let order = NewKey {
                bond: bond.commit(),
                old: key,
                new: vote_key(self.me, self.generation + 1),
            };
            let network = *self.records.network();
            let change = order
                .sign(&network, &bond)
                .and_then(|sig| order.verify(&network, bond.public(), &sig))
                .expect("a true signature");
            cx.send(self.setup.chain, 6_000, Msg::NewKey(self.me, Box::new(change)));
        }
        self.catch_up(cx);
    }
}

impl Mind {
    fn new(member: Member, side: Option<bool>) -> Self {
        Self {
            member,
            side,
            latest: None,
            epoch: 0,
            next: Vec::new(),
            news: true,
        }
    }
    fn slip(&mut self, records: &Records, p: &Paid) {
        // A liar's book never sees the rival it does not like.
        if self.side.is_some() && p.side.is_some() && self.side != p.side {
            return;
        }
        let done = self.member.slip(records, Arc::clone(&p.slip), true, false);
        self.news |= done == Ok(Echo::New);
    }
    fn catch_up(
        &mut self,
        records: &Records,
        gossip: &Gossip<Load>,
        slips: &BTreeMap<PaymentId, Arc<Paid>>,
        setup: &Setup,
        need: &mut BTreeMap<u32, BTreeSet<PaymentId>>,
    ) {
        let Some(epoch) = self.member.epoch() else {
            return;
        };
        if self.epoch != epoch {
            self.epoch = epoch;
            self.next = vec![0; setup.packers.len()];
        }
        for (slot, next) in self.next.iter_mut().enumerate() {
            while let Some(b) = gossip.get(&Key {
                epoch: epoch as u32,
                slot: slot as u8,
                number: *next,
            }) {
                *next += 1;
                // His own stream, a stream he has stopped, or a packer
                // without a seat: nothing to do.
                let Ok(missing) = self.member.packets(records, &b.load.vote, &b.load.packets)
                else {
                    continue;
                };
                self.news = true;
                for id in missing {
                    match slips.get(&id) {
                        Some(p) if self.side.is_none() || self.side == p.side || p.side.is_none() => {
                            let _ = self.member.slip(records, Arc::clone(&p.slip), true, false);
                        }
                        Some(_) => {}
                        None => {
                            need.entry(setup.packers[slot]).or_default().insert(id);
                        }
                    }
                }
            }
        }
    }
}

/// Adds a vote, with the packets it names from the counter's own book.
fn add(
    counter: &mut Counter,
    records: &Records,
    book: &Member,
    vote: &Arc<TrueVote>,
) -> Result<(), AddError> {
    let mut packets = Vec::new();
    // Each try learns at least one more stream.
    for _ in 0..=vote.heads().len() {
        match counter.add(records, Arc::clone(vote), &packets) {
            Ok(_) => return Ok(()),
            Err(AddError::Stream(StreamError::Missing { packer, have })) => {
                let mine = book.streams(vote.vote().epoch).map_or(&[][..], |s| s.packets(&packer));
                let new = mine.get(have as usize..).unwrap_or(&[]);
                if new.is_empty() {
                    return Err(AddError::Epoch);
                }
                packets.extend(new.iter().cloned());
            }
            Err(e) => return Err(e),
        }
    }
    Err(AddError::Epoch)
}
