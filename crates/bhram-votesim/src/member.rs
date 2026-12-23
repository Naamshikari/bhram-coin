//! One member's machine: the real engine and what a node does around it.

use crate::gossip::{Bundle, Gossip, Key, Talk};
use crate::net::{Us, MS, SEC};
use crate::plan::{Trick, Whisper};
use crate::reader::{Got, Reader};
use crate::rng::Rng;
use crate::sched::Cx;
use crate::world::{
    bond_key, payment, vote_key, Bill, Load, Msg, Paid, Setup, CHECK_VOTE, SIGN, T0,
};
use bhram_core::hash::tagged_hash;
use bhram_core::{Decode, Encode, Hash32, OwnerCommit};
use bhram_vote::count::Count as Votes;
use bhram_vote::keeper::{KeepError, Keeper};
use bhram_vote::list::NewKey;
use bhram_vote::member::{Ballot, Disk, Echo, LogEntry, Member};
use bhram_vote::records::Records;
use bhram_vote::sim::{open_unsigned, unsigned, verify_unsigned};
use bhram_vote::types::{PaymentId, Slip};
use bhram_vote::vote::{Packet, TrueVote, VoteMsg, MAX_PACKET, MAX_PACKETS, ROOM};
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
const CRASH: u64 = 9;
const START: u64 = 10;
const FAKE: u64 = 11;

/// A new member looks so long where the others are before he votes.
const LOOKS: Us = 3 * SEC;
/// How long a restart takes.
const DOWN: Us = 2 * SEC;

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
    /// packer he throws payments away, except the rivals.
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
    /// The vote of the last bundle of each stream.
    before: Vec<Option<TrueVote>>,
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
    reader: Reader,
    /// The newest vote of each member, from which his next one counts.
    seen: BTreeMap<OwnerCommit, Arc<TrueVote>>,
    /// Asked for the whole vote, when.
    asked: BTreeMap<OwnerCommit, Us>,
    /// Votes that name packets this machine does not have yet.
    waiting: BTreeMap<OwnerCommit, (u32, Arc<TrueVote>)>,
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
    /// The vote of his last bundle.
    bundled: Option<Arc<TrueVote>>,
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
    /// The disk, for a machine that will lose it or start again.
    restore: Option<Us>,
    restart: Option<Us>,
    down: bool,
    /// Switched on for the first time at this moment.
    late: Option<Us>,
    /// Opens no epoch before.
    looks_until: Us,
    /// Tricks played so far.
    tricks: u64,
    disk: Vec<LogEntry>,
    copy: Vec<LogEntry>,
    /// Bytes written to disk.
    pub written: u64,
    pub wholes: u64,
    pub bad_votes: u64,
    pub unreadable: u64,
    keeper: Keeper,
    pub kept_most: u64,
    pub kept_full: u64,
    /// Most payments a crooked packer had in one stream here.
    pub stream_most: u64,
    /// A liar's forged stream of this epoch, or his second streams of all
    /// packers.
    forged: (u64, Vec<Arc<Packet>>),
    /// Payments whispered to the makers of blocks.
    whispers: u32,
}

impl Node {
    pub fn new(
        me: u32,
        habit: Habit,
        setup: Arc<Setup>,
        records: Arc<Records>,
        neighbours: Vec<u32>,
        restore: Option<Us>,
        restart: Option<Us>,
        late: Option<Us>,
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
            bundled: None,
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
            restart,
            down: late.is_some(),
            late,
            looks_until: 0,
            tricks: 0,
            disk: Vec::new(),
            copy: Vec::new(),
            written: 0,
            wholes: 0,
            bad_votes: 0,
            unreadable: 0,
            keeper: Keeper::new(),
            kept_most: 0,
            kept_full: 0,
            stream_most: 0,
            forged: (0, Vec::new()),
            whispers: 0,
        }
    }
    fn clock(&self, now: Us) -> u64 {
        (T0 + now / 1_000).saturating_add_signed(self.skew)
    }

    pub fn timer(&mut self, cx: &mut Cx<'_, Msg>, tag: u64) {
        if self.down {
            match tag {
                0 => {
                    cx.after(self.late.unwrap_or(0), START);
                }
                TURN | COMPARE => cx.after(SEC, tag),
                START if self.late.take().is_some() => {
                    self.down = false;
                    self.looks_until = cx.now + LOOKS;
                    self.timer(cx, 0);
                }
                START => self.start_again(cx),
                _ => {}
            }
            return;
        }
        match tag {
            0 => {
                let first = cx.rng.below(2 * SEC);
                cx.after(first, COMPARE);
                if let Some(at) = self.restart {
                    cx.after(at, CRASH);
                }
                if self.trick() != Trick::None && self.slot.is_some() {
                    cx.after(SEC, FAKE);
                }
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
            CRASH => {
                self.down = true;
                cx.after(DOWN, START);
            }
            FAKE => self.fakes(cx),
            _ => {}
        }
    }

    pub fn message(&mut self, cx: &mut Cx<'_, Msg>, from: u32, msg: Msg) {
        if self.down {
            return;
        }
        match msg {
            Msg::Slip(p) => self.from_wallet(cx, p),
            Msg::Junk => cx.work(100),
            Msg::Gossip(t) => {
                if let Some(b) = self.gossip.hear(cx, from, t, WANT) {
                    self.bundle(cx, &b);
                }
            }
            Msg::Need(ids) => {
                let have: Vec<_> = ids
                    .iter()
                    .filter_map(|i| self.slips.get(i).cloned())
                    .collect();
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
                self.vote_came(cx, from, v);
            }
            Msg::Whole => self.send_whole(cx, from),
            Msg::Ask(id) => self.asked(cx, from, id),
            Msg::Open { id, epoch, points } => self.open(cx, from, id, epoch, points),
            Msg::Thanks => self.questions.retain(|q| q.from != from),
            Msg::Records(r) => self.record(cx, r),
            Msg::Stream {
                epoch,
                packer,
                from: number,
            } => self.stream_asked(cx, from, epoch, packer, number),
            Msg::Packets {
                epoch,
                member,
                packets,
            } => {
                if let Some(c) = &mut self.count {
                    c.reader.given(epoch, member, packets);
                    self.recount(cx);
                }
            }
            Msg::Keep { name, slip, count } => self.keep(cx, from, name, &slip, &count),
            Msg::Cover(_)
            | Msg::Held { .. }
            | Msg::Bill(_)
            | Msg::Report(_)
            | Msg::NewKey(..)
            | Msg::Kept(_)
            | Msg::Show(_) => {}
        }
    }

    // --- payments -------------------------------------------------------

    fn from_wallet(&mut self, cx: &mut Cx<'_, Msg>, p: Arc<Paid>) {
        if self.slot.is_none() {
            return;
        }
        if self.habit == Habit::Lying {
            // He helps the rivals into the streams and nobody else.
            if !self.forges() && p.side.is_some() && p.side == self.minds[self.packs()].side {
                self.slip(cx, &p);
                self.pack(&p);
                self.vote_soon(cx);
            }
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
    /// Which of his books fills his stream. A liar at an even place packs
    /// for the second rival; the payer knows that and goes to him.
    fn packs(&self) -> usize {
        let even = self.slot.is_some_and(|s| s % 2 == 0);
        usize::from(self.habit == Habit::Lying && even)
    }
    fn pack(&mut self, p: &Arc<Paid>) {
        let at = self.packs();
        for m in self.minds.iter_mut().skip(at).take(1) {
            let done = m
                .member
                .slip(&self.records, Arc::clone(&p.slip), true, true);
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
            if let Some(c) = &mut self.count {
                c.reader.counter.delivered(&id);
            }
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
        self.measure(b.key.slot, b.key.epoch.into());
        self.vote_soon(cx);
    }
    /// How much a packer has here. Nobody honest has as much in these runs
    /// as a crook brings.
    fn measure(&mut self, slot: u8, epoch: u64) {
        let packer = self.setup.packers[usize::from(slot)];
        let of = |m: &Mind| {
            let s = m.member.streams(epoch)?;
            let all = s.packets(&vote_key(packer, 0));
            Some(all.iter().map(|p| p.ids.len() as u64).sum())
        };
        let most: Option<u64> = self.minds.iter().filter_map(of).max();
        self.stream_most = self.stream_most.max(most.unwrap_or(0));
    }
    /// Reads every bundle that is next in its stream.
    fn catch_up(&mut self, cx: &mut Cx<'_, Msg>) {
        let mut need: BTreeMap<u32, BTreeSet<PaymentId>> = BTreeMap::new();
        for m in &mut self.minds {
            self.bad_votes += m.catch_up(
                &self.records,
                &self.gossip,
                &self.slips,
                &self.setup,
                &mut need,
            );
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
            if self.restore.is_some() || self.restart.is_some() {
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
        let epoch = ballot.vote.epoch;
        if ballot.vote.report && at == 0 && self.setup.whisperer == Some(self.me) {
            if self.whisper(cx, epoch) {
                return;
            }
        }
        if ballot.vote.report {
            // A liar shows the block only one of his books.
            if at == 0 {
                self.reported_at = cx.now;
                let (bytes, msg) = self.wire(vote.msg());
                if let Some(msg) = msg {
                    cx.send(self.setup.chain, bytes, Msg::Report(msg));
                }
            }
        }
        let packs = at == self.packs() && !ballot.packets.is_empty();
        if let (Some(slot), true) = (self.slot, packs) {
            if self.sent.0 != epoch {
                self.sent = (epoch, 0);
                self.bundled = None;
            }
            let msg = match &self.bundled {
                Some(b) => vote.msg_since(b),
                None => vote.msg(),
            };
            let (bytes, msg) = self.wire(msg);
            self.bundled = Some(Arc::clone(&vote));
            let ids = ballot.packets.iter().flat_map(|p| &p.ids);
            // Packed again in a later epoch: the others have the slip.
            let slips: Vec<_> = ids
                .filter(|i| self.first_time.remove(i))
                .filter_map(|i| self.slips.get(i).cloned())
                .collect();
            let size = bytes
                + ballot
                    .packets
                    .iter()
                    .map(|p| p.to_bytes().len())
                    .sum::<usize>()
                + slips.iter().map(|p| p.bytes).sum::<usize>();
            let b = Arc::new(Bundle {
                key: Key {
                    epoch: epoch as u32,
                    slot,
                    number: self.sent.1,
                },
                bytes: size,
                load: Load {
                    vote: msg,
                    packets: ballot.packets.clone(),
                    slips,
                },
            });
            self.sent.1 += 1;
            self.gossip.publish(cx, &b);
        }
        let before = self.minds[at].latest.replace(Arc::clone(&vote));
        if self.setup.plan.sampled && self.trick() != Trick::SecondStreams {
            let counters = self.setup.counters(self.me).to_vec();
            let msg = before.map_or_else(|| vote.msg(), |b| vote.msg_since(&b));
            let (bytes, msg) = self.wire(msg);
            for (i, c) in counters.iter().enumerate() {
                let mine = self.habit != Habit::Lying
                    || self.trick() == Trick::WrongBits
                    || i % self.minds.len() == at;
                if !mine {
                    continue;
                }
                if *c == self.me {
                    self.counted(cx, self.me, Arc::clone(&vote));
                } else if let Some(msg) = &msg {
                    cx.send(*c, bytes, Msg::Vote(msg.clone()));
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
                if let Some(o) = streams.and_then(|s| s.open(v, &q.id)) {
                    q.told.insert(key);
                    let c = (v.signed().clone(), o);
                    let bytes = c.0.to_bytes().len() + c.1.to_bytes().len();
                    cx.send(q.from, bytes, Msg::Cover(Box::new(c)));
                }
            }
        }
    }

    // --- counting for a group -------------------------------------------

    /// A vote off the wire. Changes need the vote they count from; without
    /// it the whole one is asked for, at most once a second.
    fn vote_came(&mut self, cx: &mut Cx<'_, Msg>, from: u32, msg: VoteMsg) {
        let Some(count) = &mut self.count else { return };
        let member = msg.signed.vote.member;
        let changes = msg.since.is_some();
        match verify_unsigned(msg, count.seen.get(&member).map(Arc::as_ref)) {
            Ok(v) => {
                let v = Arc::new(v);
                count.seen.insert(member, Arc::clone(&v));
                self.counted(cx, from, v);
            }
            Err(_) if changes => {
                let last = count.asked.get(&member).copied();
                if last.is_none_or(|t| t + SEC <= cx.now) {
                    count.asked.insert(member, cx.now);
                    self.wholes += 1;
                    cx.send(from, 8, Msg::Whole);
                }
            }
            Err(_) => self.bad_votes += 1,
        }
    }
    fn send_whole(&mut self, cx: &mut Cx<'_, Msg>, to: u32) {
        let mine = |at: usize| {
            let i = self.setup.counters(self.me).iter().position(|c| *c == to);
            i.is_some_and(|i| self.habit != Habit::Lying || i % self.minds.len() == at)
        };
        let votes: Vec<VoteMsg> = (self.minds.iter().enumerate())
            .filter(|(at, _)| mine(*at))
            .filter_map(|(_, m)| m.latest.as_ref().map(|v| v.msg()))
            .collect();
        for v in votes {
            if let (bytes, Some(v)) = self.wire(v) {
                cx.send(to, bytes, Msg::Vote(v));
            }
        }
    }

    fn counted(&mut self, cx: &mut Cx<'_, Msg>, from: u32, vote: Arc<TrueVote>) {
        let Some(count) = &mut self.count else { return };
        let (epoch, key) = (vote.vote().epoch, vote.vote().member);
        // Out of his own book, or what came in while he is in another
        // epoch.
        let book = self.minds[0].member.streams(epoch);
        let here = |packer: &OwnerCommit, number: u32| {
            let mine = book.map_or(&[][..], |s| s.packets(packer));
            let new = mine.get(number as usize..).unwrap_or(&[]);
            match self.setup.slot(packer) {
                Some(s) if new.is_empty() => self.gossip.packets(epoch, s, number),
                _ => new.to_vec(),
            }
        };
        let has = |id: &PaymentId| self.slips.contains_key(id);
        let got = (count.reader).read(&self.records, &vote, cx.now, here, has);
        match got {
            Got::Read => {
                count.waiting.remove(&key);
                self.recheck(Some(&vote));
                self.tell_soon(cx);
                return;
            }
            // An honest counter shows nothing of a member who takes his
            // word back; his older vote still counts.
            Got::Refused => {
                self.bad_votes += 1;
                return;
            }
            Got::Ask {
                packer,
                from: number,
            } if from != self.me => {
                let ask = Msg::Stream {
                    epoch,
                    packer,
                    from: number,
                };
                cx.send(from, 44, ask);
            }
            Got::Ask { .. } | Got::Later => {}
        }
        let old = count.waiting.get(&key);
        if old.is_none_or(|(_, o)| o.vote().time <= vote.vote().time) {
            count.waiting.insert(key, (from, vote));
        }
    }
    /// After new packets: votes that waited for them.
    fn recount(&mut self, cx: &mut Cx<'_, Msg>) {
        let Some(count) = &mut self.count else { return };
        for (from, v) in std::mem::take(&mut count.waiting).into_values() {
            self.counted(cx, from, v);
        }
    }
    fn stream_asked(
        &mut self,
        cx: &mut Cx<'_, Msg>,
        to: u32,
        epoch: u64,
        packer: OwnerCommit,
        number: u32,
    ) {
        let forged = self.trick() == Trick::SecondStreams && self.forged.0 == epoch;
        let all: Vec<Arc<Packet>> = if forged {
            let mine = self.forged.1.iter().filter(|p| p.packer == packer);
            mine.cloned().collect()
        } else {
            let books = self.minds.iter().filter_map(|m| m.member.streams(epoch));
            books
                .map(|s| s.packets(&packer).to_vec())
                .find(|p| !p.is_empty())
                .unwrap_or_default()
        };
        let packets: Vec<_> = all.into_iter().filter(|p| p.number >= number).collect();
        if let (false, Some(m)) = (packets.is_empty(), self.minds.first()) {
            let member = *m.member.key();
            let bytes = packets.iter().map(|p| p.to_bytes().len()).sum();
            let answer = Msg::Packets {
                epoch,
                member,
                packets,
            };
            cx.send(to, bytes, answer);
        }
    }
    pub fn second_most(&self) -> u64 {
        self.count.as_ref().map_or(0, |c| c.reader.second_most)
    }

    // --- counts of others (P4) ------------------------------------------

    pub fn kept(&self) -> u64 {
        self.keeper.bytes() as u64
    }
    fn keep(
        &mut self,
        cx: &mut Cx<'_, Msg>,
        from: u32,
        name: u64,
        slip: &Arc<Slip>,
        count: &Arc<Votes>,
    ) {
        if self.habit == Habit::Lying {
            // Says yes and keeps nothing.
            cx.send(from, 40, Msg::Kept(slip.id()));
            if self.setup.plan.keep_flood && from >= self.setup.members() {
                self.flood_keepers(cx, slip, count);
            }
            return;
        }
        cx.work(CHECK_VOTE * count.votes.len() as u64);
        let find = |id: &PaymentId| (*id == slip.id()).then(|| Arc::clone(slip));
        let Ok(opened) = open_unsigned(count, find, &self.records) else {
            return;
        };
        let sender = Hash32(tagged_hash("sim-sender", &[&name.to_le_bytes()]));
        let done = match self.keeper.keep(&self.records, sender, count, &opened) {
            Ok(step) => {
                self.written += step.write().to_bytes().len() as u64;
                self.keeper.written(step)
            }
            Err(KeepError::NothingNew) => vec![slip.id()],
            Err(KeepError::Full) => {
                self.kept_full += 1;
                return;
            }
            Err(_) => return,
        };
        self.kept_most = self.kept_most.max(self.kept());
        for id in done {
            cx.send(from, 40, Msg::Kept(id));
        }
    }
    /// The same count under other names, and cut to a third of its votes.
    fn flood_keepers(&mut self, cx: &mut Cx<'_, Msg>, slip: &Arc<Slip>, count: &Arc<Votes>) {
        let mut cut = Votes::clone(count);
        let few = cut.votes.len() / 3;
        cut.votes.truncate(few);
        for p in &mut cut.payments {
            p.openings.retain(|(at, _)| (*at as usize) < few);
        }
        let cut = Arc::new(cut);
        for to in (0..self.setup.members()).filter(|m| *m != self.me) {
            for (i, count) in [count, count, &cut, &cut].into_iter().enumerate() {
                let keep = Msg::Keep {
                    name: (u64::from(self.me) << 32) + i as u64,
                    slip: Arc::clone(slip),
                    count: Arc::clone(count),
                };
                cx.send(to, count.to_bytes().len(), keep);
            }
        }
    }

    /// Which questions does this vote (or do all votes) answer?
    fn recheck(&mut self, vote: Option<&Arc<TrueVote>>) {
        let Some(count) = &self.count else { return };
        let all: Vec<&Arc<TrueVote>> = match vote {
            Some(v) => vec![v],
            None => (self.records.newest()..=self.records.newest() + 2)
                .filter_map(|e| Some((e, self.records.list(e)?)))
                .flat_map(|(e, l)| l.members().iter().map(move |m| (e, m.vote_key)))
                .filter_map(|(e, m)| count.reader.counter.vote_of(e, &m))
                .collect(),
        };
        for q in &mut self.questions {
            if vote.is_none() && !q.told.is_empty() {
                continue;
            }
            for v in &all {
                let epoch = v.vote().epoch;
                let key = (epoch, v.vote().member);
                let new = !q.told.contains(&key)
                    && (count.reader.counter.streams(epoch)).is_some_and(|s| s.covers(v, &q.id));
                if new {
                    q.told.insert(key);
                    q.dirty = q.dirty.max(Some(epoch));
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
            let Some(epoch) = q.dirty.take() else {
                continue;
            };
            let list = self.records.list(epoch);
            let held = q.told.iter().filter(|(e, _)| *e == epoch).map(|(_, m)| m);
            let weight = list.map_or(0, |l| l.weigh(held));
            // Payment, epoch, weight, and the root of the sum tree.
            cx.send(
                q.from,
                32 + 8 + 16 + 32,
                Msg::Held {
                    id: q.id,
                    epoch,
                    weight,
                },
            );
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
            count.reader.counter.streams(epoch),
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
            let vote = count.reader.counter.vote_of(epoch, &m);
            let opened = vote.and_then(|v| Some((v.signed().clone(), streams.open(v, &id)?)));
            if let Some(c) = opened {
                let bytes = c.0.to_bytes().len() + c.1.to_bytes().len() + path;
                cx.send(from, bytes, Msg::Cover(Box::new(c)));
            }
        }
    }

    // --- tricks of the liars ---------------------------------------------

    fn trick(&self) -> Trick {
        if self.habit == Habit::Lying {
            self.setup.plan.trick
        } else {
            Trick::None
        }
    }
    /// The vote as the real bytes on the line, and what is read out of
    /// them on the other side: nothing, if they are too many.
    fn wire(&mut self, v: VoteMsg) -> (usize, Option<VoteMsg>) {
        let bytes = self.played(v).to_bytes();
        let read = VoteMsg::from_bytes(&bytes).ok();
        self.unreadable += u64::from(read.is_none());
        (bytes.len(), read)
    }
    /// A vote as a liar sends it.
    fn played(&mut self, mut v: VoteMsg) -> VoteMsg {
        self.tricks += 1;
        match self.trick() {
            Trick::FalseBase => v.since = Some(self.tricks),
            // Every second one: a stream too few, or all ones turned.
            Trick::WrongBits if self.tricks % 2 == 0 => {
                if self.tricks % 4 == 0 {
                    v.runs.pop();
                } else {
                    v.runs.reverse();
                    v.since = None;
                }
            }
            _ => {}
        }
        v
    }
    /// Payments that only he knows, for his own stream.
    fn fakes(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.forges() {
            self.forge(cx);
            cx.after(200 * MS, FAKE);
            return;
        }
        let n = if self.trick() == Trick::NoSlips {
            40
        } else {
            2
        };
        let at = self.packs();
        for _ in 0..n {
            let bill = Bill {
                notes: vec![cx.rng.bytes()],
                era: self.era(),
                ..Bill::default()
            };
            let fake = payment(&self.setup.plan, &bill);
            let slip = Arc::clone(&fake.slip);
            let _ = self.minds[at].member.slip(&self.records, slip, true, true);
        }
        self.to_pack = true;
        self.vote_soon(cx);
        cx.after(200 * MS, FAKE);
    }

    /// Does he write his streams himself, past his engine?
    fn forges(&self) -> bool {
        use Trick::{OneNote, SecondStreams, Split, ThinPackets};
        matches!(self.trick(), ThinPackets | Split | OneNote | SecondStreams)
    }
    fn era(&self) -> u64 {
        self.records.newest() / self.records.times().era_records
    }
    /// A vote for these packets: he writes them into a log and starts an
    /// engine with it.
    fn vote_for(&self, epoch: u64, now: u64, packets: &[Arc<Packet>]) -> Option<Arc<TrueVote>> {
        let open = LogEntry::Open { epoch, since: now };
        let log = std::iter::once(open).chain(packets.iter().cloned().map(LogEntry::Packet));
        let key = vote_key(self.me, self.generation);
        let mut member = Member::restore(key, log, Disk::Newest, &self.records);
        member.vote(&self.records, now);
        let ballot = member.take().written().pop()?;
        unsigned(&ballot).ok().map(Arc::new)
    }
    fn forge(&mut self, cx: &mut Cx<'_, Msg>) {
        let (key, now) = (vote_key(self.me, self.generation), self.clock(cx.now));
        let Some(epoch) = self.minds[0].member.epoch() else {
            return;
        };
        if self.forged.0 != epoch {
            self.forged = (epoch, Vec::new());
            self.sent = (epoch, 0);
        }
        let begun = !self.forged.1.is_empty();
        match self.trick() {
            // As many packets as a stream may have, one payment in each.
            Trick::ThinPackets if !begun => {
                let new = junk(cx.rng, epoch, key, MAX_PACKETS, 1);
                self.forged.1.clone_from(&new);
                self.hand_out(cx, epoch, now, new, Vec::new(), None);
            }
            // Now a little more than a small room, now a full one.
            Trick::Split if !begun => {
                let n = if epoch % 2 == 0 { MAX_PACKET + 1 } else { ROOM };
                let me = self.me;
                for to in (0..self.setup.members()).filter(|m| *m != me) {
                    self.forged.1 = junk(cx.rng, epoch, key, n, MAX_PACKET);
                    let new = self.forged.1.clone();
                    self.sent.1 = 0;
                    self.hand_out(cx, epoch, now, new, Vec::new(), Some(to));
                }
            }
            // Four packets at a time, twice as many as there is room for.
            Trick::OneNote => {
                let had = self.forged.1.len() * MAX_PACKET;
                if had >= 2 * ROOM {
                    return;
                }
                let note = tagged_hash("sim-one", &[&epoch.to_le_bytes(), &key.0]);
                let slips: Vec<Arc<Paid>> = (had..had + 4 * MAX_PACKET)
                    .map(|salt| {
                        let bill = Bill {
                            notes: vec![note],
                            salt: salt as u32,
                            era: self.era(),
                            ..Bill::default()
                        };
                        payment(&self.setup.plan, &bill)
                    })
                    .collect();
                let ids: Vec<PaymentId> = slips.iter().map(|p| p.slip.id()).collect();
                let new = packets(epoch, key, &self.forged.1, &ids, MAX_PACKET);
                self.forged.1.extend(new.iter().cloned());
                self.hand_out(cx, epoch, now, new, slips, None);
            }
            Trick::SecondStreams if !begun => {
                for p in self.setup.packers.iter().filter(|p| **p != self.me) {
                    let more = junk(cx.rng, epoch, vote_key(*p, 0), ROOM, MAX_PACKET);
                    self.forged.1.extend(more);
                }
                let Some(vote) = self.vote_for(epoch, now, &self.forged.1) else {
                    return;
                };
                let (bytes, msg) = self.wire(vote.msg());
                for c in self.setup.counters(self.me).to_vec() {
                    if let (true, Some(msg)) = (c != self.me, &msg) {
                        cx.send(c, bytes, Msg::Vote(msg.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    /// A bundle with new packets of his forged stream, for all or for one.
    fn hand_out(
        &mut self,
        cx: &mut Cx<'_, Msg>,
        epoch: u64,
        now: u64,
        packets: Vec<Arc<Packet>>,
        slips: Vec<Arc<Paid>>,
        to: Option<u32>,
    ) {
        let (Some(slot), Some(vote)) = (self.slot, self.vote_for(epoch, now, &self.forged.1))
        else {
            return;
        };
        let (bytes, vote) = self.wire(vote.msg());
        let b = Arc::new(Bundle {
            key: Key {
                epoch: epoch as u32,
                slot,
                number: self.sent.1,
            },
            bytes: bytes
                + packets.iter().map(|p| p.to_bytes().len()).sum::<usize>()
                + slips.iter().map(|p| p.bytes).sum::<usize>(),
            load: Load {
                vote,
                packets,
                slips,
            },
        });
        self.sent.1 += 1;
        match to {
            Some(to) => cx.send(to, b.bytes, Msg::Gossip(Talk::Bundle(b))),
            None => self.gossip.publish(cx, &b),
        }
    }
    /// His report as only the makers of blocks see it, with a payment that
    /// nobody else has. Says whether he had one.
    fn whisper(&mut self, cx: &mut Cx<'_, Msg>, epoch: u64) -> bool {
        let i = self.whispers;
        let paid = match self.setup.plan.whisper {
            Whisper::Backup if i == 0 => self.setup.backup.clone(),
            Whisper::Chain => {
                let note = |i: u32| tagged_hash("sim-chain", &[&i.to_le_bytes()]);
                let bill = Bill {
                    notes: vec![note(i), note(i + 1)],
                    era: self.era(),
                    // The first runs out at once.
                    last: (i == 0).then_some(epoch),
                    ..Bill::default()
                };
                Some(payment(&self.setup.plan, &bill))
            }
            _ => None,
        };
        let Some(paid) = paid else { return false };
        self.whispers += 1;
        let (key, now) = (vote_key(self.me, self.generation), self.clock(cx.now));
        let log = [
            LogEntry::Open { epoch, since: now },
            LogEntry::Echo {
                epoch,
                slip: Arc::clone(&paid.slip),
            },
        ];
        let mut member = Member::restore(key, log, Disk::Newest, &self.records);
        member.vote(&self.records, now);
        let packets: Vec<Arc<Packet>> = (member.take().written().into_iter())
            .flat_map(|b| b.packets)
            .collect();
        member.turn(&self.records, now, epoch + 1);
        let Some(report) = member.take().written().pop() else {
            return false;
        };
        let to = self.setup.chain;
        cx.send(to, paid.bytes, Msg::Slips(vec![paid]));
        let packets = Msg::Packets {
            epoch,
            member: key,
            packets,
        };
        cx.send(to, 500, packets);
        let vote = unsigned(&report).expect("the engine's own ballot");
        if let (bytes, Some(msg)) = self.wire(vote.msg()) {
            cx.send(to, bytes, Msg::Report(msg));
        }
        // Not made again by itself.
        self.reported_at = cx.now + 3_600 * SEC;
        true
    }

    // --- epochs, records, keys ------------------------------------------

    fn turn(&mut self, cx: &mut Cx<'_, Msg>) {
        if cx.now < self.looks_until {
            return;
        }
        let now = self.clock(cx.now);
        let front = (self.count.as_ref()).map_or(0, |c| c.reader.counter.front(&self.records));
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
            self.gossip
                .forget(newest.unwrap_or(0).saturating_sub(1) as u32);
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
        let vote = unsigned(&b).expect("the engine's own ballot");
        if let (bytes, Some(msg)) = self.wire(vote.msg()) {
            cx.send(self.setup.chain, bytes, Msg::Report(msg));
        }
    }
    fn record(&mut self, cx: &mut Cx<'_, Msg>, r: Arc<Records>) {
        if r.newest() <= self.records.newest() {
            return;
        }
        self.records = r;
        if let Some(c) = &mut self.count {
            c.reader.forget(&self.records);
            let newest = self.records.newest();
            c.seen.retain(|_, v| v.vote().epoch >= newest);
        }
        self.keeper.settle(&self.records);
        for c in self.keeper.to_show(&self.records) {
            cx.send(self.setup.chain, c.len(), Msg::Show(c.to_vec()));
        }
        // What a record has settled needs no slip any more.
        let records = &self.records;
        self.slips.retain(|id, _| !records.is_spent_by(id));
        self.packed.retain(|id| !records.is_spent_by(id));
        // A new key of ours in the newest list: it starts now.
        let next = vote_key(self.me, self.generation + 1);
        let listed =
            |k: &OwnerCommit| (0..=2).any(|e| self.records.may_vote(self.records.newest() + e, k));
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
    /// The same disk, an empty memory (his slips are in the log).
    fn start_again(&mut self, cx: &mut Cx<'_, Msg>) {
        self.down = false;
        let key = vote_key(self.me, self.generation);
        let log = self.disk.iter().cloned();
        let member = Member::restore(key, log, Disk::Newest, &self.records);
        self.minds = vec![Mind::new(member, None)];
        self.gossip.clear();
        self.count = self.count.is_some().then(Count::default);
        self.bundled = None;
        self.second.clear();
        self.questions.clear();
        self.packed.clear();
        self.vote_timer = false;
        self.to_pack = self.slot.is_some();
        self.flush(cx);
        self.gossip.compare(cx);
        self.turn(cx);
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
            cx.send(
                self.setup.chain,
                6_000,
                Msg::NewKey(self.me, Box::new(change)),
            );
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
            before: Vec::new(),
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
    ) -> u64 {
        let mut bad = 0;
        let Some(epoch) = self.member.epoch() else {
            return bad;
        };
        if self.epoch != epoch {
            self.epoch = epoch;
            self.next = vec![0; setup.packers.len()];
            self.before = vec![None; setup.packers.len()];
        }
        for (slot, next) in self.next.iter_mut().enumerate() {
            while let Some(b) = gossip.get(&Key {
                epoch: epoch as u32,
                slot: slot as u8,
                number: *next,
            }) {
                *next += 1;
                let before = &mut self.before[slot];
                let vote = b.load.vote.clone();
                let Some(vote) = vote.and_then(|v| verify_unsigned(v, before.as_ref()).ok()) else {
                    bad += 1;
                    continue;
                };
                let vote = before.insert(vote);
                // His own stream, a stream he has stopped, or a packer
                // without a seat: nothing to do.
                let Ok(missing) = self.member.packets(records, vote, &b.load.packets) else {
                    continue;
                };
                self.news = true;
                for id in missing {
                    match slips.get(&id) {
                        Some(p)
                            if self.side.is_none() || self.side == p.side || p.side.is_none() =>
                        {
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
        bad
    }
}

/// The next packets of a stream that has `before`.
fn packets(
    epoch: u64,
    packer: OwnerCommit,
    before: &[Arc<Packet>],
    ids: &[PaymentId],
    size: usize,
) -> Vec<Arc<Packet>> {
    let mut first: usize = before.iter().map(|p| p.ids.len()).sum();
    (before.len()..)
        .zip(ids.chunks(size))
        .map(|(number, ids)| {
            let p = Packet {
                epoch,
                packer,
                number: number as u32,
                first: first as u32,
                ids: ids.to_vec(),
            };
            first += ids.len();
            Arc::new(p)
        })
        .collect()
}
/// `n` payments that do not exist.
fn junk(rng: &mut Rng, epoch: u64, packer: OwnerCommit, n: usize, size: usize) -> Vec<Arc<Packet>> {
    let ids: Vec<PaymentId> = (0..n).map(|_| PaymentId(Hash32(rng.bytes()))).collect();
    packets(epoch, packer, &[], &ids, size)
}
