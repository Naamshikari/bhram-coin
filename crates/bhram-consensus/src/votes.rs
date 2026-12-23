//! Payments by votes, as a node runs them: takes payments, votes and
//! counts from others, keeps this member's book, says what is final and
//! brings a block what it rests on. See docs/VOTE-NODE.md.
//!
//! Like [`crate::Engine`] it does no input or output of its own and reads
//! no clock. What has to be on disk before something is sent is handed
//! out together with it, see [`Out`].

use bhram_core::encoding::put_list;
use bhram_core::{
    Block, CoreError, Decode, Encode, GenesisHash, KeyPair, Note, NoteId, OwnerCommit, Reader,
    RecordNote, Tx,
};
use bhram_ledger::{evidence_bytes, only_pays, record_bytes, Beside, Error as LedgerError, Ledger};
use bhram_vote::count::{payee_accepts, Count, Evidence, Opened};
use bhram_vote::counter::{AddError, Counter};
use bhram_vote::fate::Fate;
use bhram_vote::list::MemberList;
use bhram_vote::member::{Disk, Echo, LogEntry, Member};
use bhram_vote::records::{BookError, CloseError, Report};
use bhram_vote::streams::StreamError;
use bhram_vote::types::{Epoch, PaymentId, Slip, Spend};
use bhram_vote::vote::{Packet, TrueVote, VoteMsg};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// Packets in one message: a stream is taken whole up to the head of its
/// packer's vote or not at all, so this is more than an epoch can hold.
pub const MAX_PACKETS_SENT: usize = 16_384;
/// Ids asked for at once.
pub const MAX_WANTED: usize = 256;
/// Payments kept that nobody can judge yet, because a note is unknown.
const MAX_EARLY: usize = 4_096;
/// Reports arrive within seconds of each other; the record waits so long
/// for the last of them.
pub const REPORT_WAIT_MS: u64 = 10_000;
/// Votes may take half a megabyte a second of everybody's line, which is
/// a fifth of 20 Mbit/s.
const VOTE_LINE: u64 = 500_000;
const VOTE_BYTES: u64 = 3_600;
const MIN_PAUSE_MS: u64 = 50;
/// After a start: time for others to say what they have from this key
/// before it signs again (M4).
const ASK_MS: u64 = 2_000;
/// Payments for one note that are kept without anybody having packed
/// them. Its owner can sign any number.
const MAX_RIVALS: usize = 4;
/// Bytes of payments one member votes for in one epoch, as a record has
/// them; the rest waits for the next one. A record books what a quorum
/// echoed, so more than a third of all bonds in honest hands: with less
/// than a third crooked that is at most twice this, below
/// [`bhram_ledger::MAX_RECORD_BYTES`]. About 40 payments a second.
pub const MAX_ECHOED: usize = 6 * 1024 * 1024;
/// Payments asked for and not here yet.
const MAX_ASKED: usize = 65_536;
/// A vote may get lost: said again while a payment waits.
const AGAIN_MS: u64 = 3_000;

/// Between members, beside the messages about blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gossip {
    /// A vote with the new packets of the voter's own stream.
    Vote {
        vote: Box<VoteMsg>,
        packets: Vec<Arc<Packet>>,
    },
    /// "Send me these payments."
    WantPayments(Vec<PaymentId>),
    /// "Send me the vote of this member with his packets from there on."
    WantPackets {
        epoch: Epoch,
        packer: OwnerCommit,
        from: u32,
    },
    Payment(Box<Tx>),
    /// A finished count with its payment (P4).
    Count(Box<(Tx, Count)>),
}
impl Encode for Gossip {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Vote { vote, packets } => {
                o.push(0);
                vote.encode(o);
                put_list(o, &packets.iter().map(|p| p.as_ref().clone()).collect::<Vec<_>>());
            }
            Self::WantPayments(ids) => {
                o.push(1);
                put_list(o, ids);
            }
            Self::WantPackets { epoch, packer, from } => {
                o.push(2);
                epoch.encode(o);
                packer.encode(o);
                from.encode(o);
            }
            Self::Payment(tx) => {
                o.push(3);
                tx.encode(o);
            }
            Self::Count(c) => {
                o.push(4);
                c.0.encode(o);
                c.1.encode(o);
            }
        }
    }
}
impl Decode for Gossip {
    const MAX_BYTES: usize = 4 + VoteMsg::MAX_BYTES + MAX_PACKETS_SENT * Packet::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Vote {
                vote: Box::new(Decode::decode(r)?),
                packets: r
                    .list::<Packet>(MAX_PACKETS_SENT, "packets")?
                    .into_iter()
                    .map(Arc::new)
                    .collect(),
            },
            1 => Self::WantPayments(r.list(MAX_WANTED, "wanted")?),
            2 => Self::WantPackets {
                epoch: r.u64()?,
                packer: Decode::decode(r)?,
                from: r.u32()?,
            },
            3 => Self::Payment(Box::new(Decode::decode(r)?)),
            4 => Self::Count(Box::new((Decode::decode(r)?, Decode::decode(r)?))),
            _ => return Err(CoreError::Invalid("vote message")),
        })
    }
}

/// What the book has to remember: the engine's entries, and the payment
/// behind each echo, for whoever echoed must be able to show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookEntry {
    Vote(LogEntry),
    Payment(Arc<Tx>),
    /// Final, but the record of its epoch was made without it. Kept until
    /// it is booked: whoever was paid may be away.
    Count(Arc<Tx>, Arc<Count>),
}
impl Encode for BookEntry {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Vote(e) => {
                o.push(0);
                e.encode(o);
            }
            Self::Payment(tx) => {
                o.push(1);
                tx.encode(o);
            }
            Self::Count(tx, c) => {
                o.push(2);
                tx.encode(o);
                c.encode(o);
            }
        }
    }
}
impl Decode for BookEntry {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        match r.u8()? {
            0 => Decode::decode(r).map(Self::Vote),
            1 => Decode::decode(r).map(|t| Self::Payment(Arc::new(t))),
            2 => Ok(Self::Count(Arc::new(Decode::decode(r)?), Arc::new(Decode::decode(r)?))),
            _ => Err(CoreError::Invalid("book entry")),
        }
    }
}

/// `None`: to every neighbour.
pub type To = Option<[u8; 32]>;

/// First [`Out::write`] to disk and sync it, then [`Out::written`]. If the
/// disk fails, nothing may be sent and voting ends.
#[must_use]
#[derive(Default)]
pub struct Out {
    write: Vec<BookEntry>,
    send: Vec<(To, Gossip)>,
    /// Payments that are final now and were not before.
    is_final: Vec<PaymentId>,
    evidence: Vec<Vec<u8>>,
    forget_before: Epoch,
}
impl Out {
    /// Entries of the book for epochs before this one are of no use.
    pub fn forget_before(&self) -> Epoch {
        self.forget_before
    }
    pub fn write(&self) -> &[BookEntry] {
        &self.write
    }
    pub fn written(self) -> Done {
        Done {
            send: self.send,
            is_final: self.is_final,
            evidence: self.evidence,
        }
    }
}
pub struct Done {
    pub send: Vec<(To, Gossip)>,
    pub is_final: Vec<PaymentId>,
    /// For `Payload::EchoEvidence`.
    pub evidence: Vec<Vec<u8>>,
}

/// Where a payment stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stand {
    Unknown,
    /// Weight that voted for it in the newest epoch, of so much.
    Pending { weight: u128, total: u128 },
    Final { epoch: Epoch },
    /// In a block or a record: the ledger has it.
    Booked,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Broken in itself or impossible now.
    Bad(LedgerError),
    /// It spends a note nobody here has seen.
    TooEarly,
    /// It goes into a block and not to the vote.
    NotVoted,
    /// Its owner has signed too many payments for one note.
    Crowded,
}

/// A count that is kept, as it travels and checked.
struct Kept {
    raw: Arc<Count>,
    opened: Opened,
}
/// What a vote waits for.
enum Lack {
    /// Of this packer, from this packet on.
    Packets(OwnerCommit, u32),
    /// Payments in this packer's stream.
    Payments(OwnerCommit),
}
struct Known {
    tx: Arc<Tx>,
    slip: Arc<Slip>,
}

pub struct Votes {
    genesis: GenesisHash,
    key: Option<Arc<KeyPair>>,
    member: Option<Member>,
    counter: Counter,
    known: BTreeMap<PaymentId, Known>,
    /// Outputs of known payments, and who made them.
    made: BTreeMap<NoteId, (PaymentId, Note)>,
    /// Final payments that no block has yet, and from which epoch. With the
    /// count where it is not from our own counter, or where the record of
    /// that epoch was made without the payment.
    paid: BTreeMap<PaymentId, (Epoch, Option<Arc<Kept>>)>,
    early: VecDeque<Arc<Tx>>,
    rivals: BTreeMap<Spend, usize>,
    asked: BTreeSet<PaymentId>,
    /// First tick after the start.
    started: Option<u64>,
    /// Votes that wait for packets: the newest of each member.
    parked: BTreeMap<OwnerCommit, (Arc<TrueVote>, Vec<Arc<Packet>>)>,
    /// When a quorum of reports was here first, and for which epoch.
    reports_since: Option<(Epoch, u64)>,
    /// The last vote sent.
    said: Option<Arc<TrueVote>>,
    voted_ms: u64,
    reported_ms: u64,
    dirty: bool,
    /// Bytes echoed in this epoch, and what waits for the next.
    echoed: usize,
    later: Vec<(PaymentId, bool)>,
    out: Out,
}

impl Votes {
    /// `book`: everything this key ever wrote, in order. `disk`: is it
    /// sure to be the newest? See rule M4.
    pub fn new(
        key: Option<Arc<KeyPair>>,
        book: Vec<BookEntry>,
        disk: Disk,
        ledger: &Ledger,
    ) -> Self {
        let mut log = Vec::new();
        let mut txs = Vec::new();
        let mut counts = Vec::new();
        for e in book {
            match e {
                BookEntry::Vote(e) => log.push(e),
                BookEntry::Payment(tx) => txs.push(tx),
                BookEntry::Count(tx, c) => counts.push((tx, c)),
            }
        }
        let member = key
            .as_ref()
            .map(|k| Member::restore(k.commit(), log, disk, ledger.records()));
        let mut v = Self {
            genesis: ledger.genesis_hash(),
            key,
            member,
            counter: Counter::new(),
            known: BTreeMap::new(),
            made: BTreeMap::new(),
            paid: BTreeMap::new(),
            early: VecDeque::new(),
            rivals: BTreeMap::new(),
            asked: BTreeSet::new(),
            started: None,
            parked: BTreeMap::new(),
            reports_since: None,
            said: None,
            voted_ms: 0,
            reported_ms: 0,
            dirty: true,
            echoed: 0,
            later: Vec::new(),
            out: Out::default(),
        };
        for tx in txs {
            // Ours once: the signatures were checked before it was written.
            let _ = v.learn(ledger, tx, true);
        }
        for (tx, raw) in counts {
            let Ok(slip) = v.learn(ledger, tx, true) else {
                continue;
            };
            if let Some(opened) = open(ledger, &raw, &slip) {
                let kept = Arc::new(Kept { raw, opened });
                v.paid.insert(slip.id(), (kept.opened.epoch(), Some(kept)));
            }
        }
        v
    }
    /// Somebody without a vote.
    pub fn follow(ledger: &Ledger) -> Self {
        Self::new(None, Vec::new(), Disk::Newest, ledger)
    }
    /// Is there something for a block: a record that is due, or a payment
    /// that needs one?
    pub fn has_work(&self, l: &Ledger) -> bool {
        let e = l.vote_epoch();
        let due = l.records().list(e).is_some_and(|list| {
            let who = self.counter.reports(e).map(|v| &v.vote().member);
            list.is_quorum(list.weigh(who))
        });
        due || !self.for_block(l).is_empty()
    }
    /// For a leader: what goes into his block, voted payments first, and
    /// what it rests on. `others` need no votes.
    pub fn for_leader(&mut self, l: &Ledger, now: u64, others: Vec<Tx>) -> (Beside, Vec<Tx>) {
        let mut beside = self.record(l, now).unwrap_or_default();
        // A record books by itself what is covered by its reports.
        let named = |id: &PaymentId| beside.payments.contains_key(id);
        let mut txs: Vec<Tx> = self
            .for_block(l)
            .into_iter()
            .filter(|t| !named(&t.hash().into()))
            .map(|t| t.as_ref().clone())
            .collect();
        txs.retain(|t| self.opened(l, &t.hash().into()).is_some());
        beside.counts = self.counts(l, &txs).unwrap_or_default();
        txs.extend(others);
        (beside, txs)
    }
    pub fn retired(&self) -> bool {
        self.member.as_ref().is_some_and(Member::is_retired)
    }
    pub fn epoch(&self) -> Option<Epoch> {
        self.member.as_ref().and_then(Member::epoch)
    }
    pub fn payment(&self, id: &PaymentId) -> Option<&Arc<Tx>> {
        self.known.get(id).map(|k| &k.tx)
    }
    pub fn stand(&self, l: &Ledger, id: &PaymentId) -> Stand {
        if l.records().is_spent_by(id) {
            return Stand::Booked;
        }
        if let Some((epoch, _)) = self.paid.get(id) {
            return Stand::Final { epoch: *epoch };
        }
        if !self.known.contains_key(id) {
            return Stand::Unknown;
        }
        let front = l.vote_epoch().saturating_add(1);
        let best = [front, l.vote_epoch()]
            .into_iter()
            .map(|e| (self.counter.weights(e, id).0, e))
            .max()
            .unwrap_or((0, front));
        let total = l.records().list(best.1).map_or(0, |m| MemberList::total(m));
        Stand::Pending {
            weight: best.0,
            total,
        }
    }
    /// Payments that are final and in no block yet: what a wallet sees on
    /// top of the ledger.
    pub fn ahead(&self) -> impl Iterator<Item = &Arc<Tx>> {
        self.paid.keys().filter_map(|id| self.known.get(id).map(|k| &k.tx))
    }

    /// For a wallet that asks: the payment with its signatures, and the
    /// votes that make it final.
    pub fn show(&self, l: &Ledger, id: &PaymentId) -> Option<(Arc<Tx>, Count)> {
        let k = self.known.get(id).filter(|_| self.paid.contains_key(id))?;
        let one = std::slice::from_ref(&k.slip);
        let now = l.vote_epoch();
        let count = [now, now.saturating_add(1)]
            .into_iter()
            .find_map(|e| self.counter.count(l.records(), one, e).ok())?;
        Some((k.tx.clone(), count))
    }
    /// Everything since the last call.
    pub fn take(&mut self, l: &Ledger) -> Out {
        let mut votes = Vec::new();
        if let (Some(m), Some(key)) = (&mut self.member, &self.key) {
            let step = m.take();
            self.out.forget_before = self.out.forget_before.max(step.forget_before());
            for e in step.write() {
                if let LogEntry::Echo { slip, .. } = e {
                    if let Some(k) = self.known.get(&slip.id()) {
                        self.out.write.push(BookEntry::Payment(k.tx.clone()));
                    }
                }
                self.out.write.push(BookEntry::Vote(e.clone()));
            }
            // Signed here; it leaves only through `Out::written`.
            for b in step.written() {
                if let Ok(vote) = b.sign(&self.genesis, key) {
                    votes.push((vote, b.packets));
                }
            }
        }
        for (vote, packets) in votes {
            // The last guard before anything leaves, apart from the book:
            // no vote may take back what the one before it said.
            let own = Arc::new(vote);
            let known = &self.known;
            let has = |id: &PaymentId| known.contains_key(id) || l.records().is_spent_by(id);
            let full = match self.counter.add(l.records(), own.clone(), &packets, has) {
                Err(AddError::Backwards { .. }) => {
                    if let Some(m) = &mut self.member {
                        m.retire();
                    }
                    continue;
                }
                Err(_) => Vec::new(),
                Ok(full) => full,
            };
            for id in full {
                self.look(l, &id);
            }
            // Only what is new since the last one; whoever lacks that one
            // asks for the whole vote.
            let changes = self.said.as_ref().and_then(|b| {
                let same = b.vote().epoch == own.vote().epoch;
                same.then(|| own.msg_since(b))
            });
            let vote = Box::new(changes.unwrap_or_else(|| own.msg()));
            self.said = Some(own);
            self.out.send.push((None, Gossip::Vote { vote, packets }));
        }
        std::mem::take(&mut self.out)
    }

    // ---- payments ----

    /// A payment from anywhere. `pack`: from a wallet, so this member puts
    /// it into his own stream. `Ok(true)`: new here, pass it on.
    pub fn pay(&mut self, l: &Ledger, tx: Arc<Tx>, pack: bool) -> Result<bool, Refused> {
        let id = PaymentId::from(tx.hash());
        if l.records().is_spent_by(&id) {
            return Ok(false);
        }
        let new = !self.known.contains_key(&id);
        let asked = self.asked.contains(&id);
        let slip = self.learn(l, tx, false)?;
        self.echo(l, &slip, pack);
        self.look(l, &id);
        if asked {
            self.unpark(l);
        }
        // Something may have waited for its outputs.
        if new {
            self.try_early(l);
        }
        Ok(new)
    }
    fn learn(&mut self, l: &Ledger, tx: Arc<Tx>, checked: bool) -> Result<Arc<Slip>, Refused> {
        let id = PaymentId::from(tx.hash());
        if let Some(k) = self.known.get(&id) {
            return Ok(k.slip.clone());
        }
        let find = |n: &NoteId| self.made.get(n).cloned();
        let note = |n: &NoteId| l.note(n).or_else(|| find(n).map(|m| m.1));
        if matches!(l.voted(&tx, note), Ok(None)) {
            return Err(Refused::NotVoted);
        }
        let slip = match l.check_payment(&tx, &find, checked) {
            Ok(s) => s,
            Err(LedgerError::UnknownNote(_)) => {
                if self.early.len() >= MAX_EARLY {
                    self.early.pop_front();
                }
                if !self.early.iter().any(|t| t.hash() == tx.hash()) {
                    self.early.push_back(tx);
                }
                return Err(Refused::TooEarly);
            }
            Err(e) => return Err(Refused::Bad(e)),
        };
        let crowd = slip.payment().spends.iter().map(|s| self.rivals.get(s).copied().unwrap_or(0));
        if !self.asked.remove(&id) && !checked && crowd.max().unwrap_or(0) >= MAX_RIVALS {
            return Err(Refused::Crowded);
        }
        for s in &slip.payment().spends {
            *self.rivals.entry(*s).or_default() += 1;
        }
        if only_pays(&tx) {
            for n in tx.output_notes() {
                self.made.insert(n.id, (id, n));
            }
        }
        let known = Known {
            tx,
            slip: slip.clone(),
        };
        self.known.insert(id, known);
        self.counter.delivered(&id);
        Ok(slip)
    }
    fn try_early(&mut self, l: &Ledger) {
        for tx in std::mem::take(&mut self.early) {
            // What still lacks a note is put back by `learn`.
            if let Ok(slip) = self.learn(l, tx, false) {
                self.echo(l, &slip, false);
                self.look(l, &slip.id());
            }
        }
    }
    fn echo(&mut self, l: &Ledger, slip: &Arc<Slip>, pack: bool) {
        let r = l.records();
        let done = |p: &PaymentId| self.paid.contains_key(p) || r.is_spent_by(p);
        let parents = slip.payment().parents.iter().all(done);
        let size = self.known.get(&slip.id()).map_or(0, |k| record_bytes(&k.tx));
        if self.member.is_some() && self.echoed.saturating_add(size) > MAX_ECHOED {
            self.later.push((slip.id(), pack));
            return;
        }
        if let Some(m) = &mut self.member {
            // A refusal is no fault of anybody: the engine keeps the slip
            // and tries again when a record or a parent changes that.
            if let Ok(e) = m.slip(r, slip.clone(), parents, pack) {
                self.dirty = true;
                if e == Echo::New {
                    self.echoed = self.echoed.saturating_add(size);
                }
            }
        }
    }
    /// Is it final by now?
    fn look(&mut self, l: &Ledger, id: &PaymentId) {
        let r = l.records();
        if self.paid.contains_key(id) || r.is_spent_by(id) {
            return;
        }
        let Some(k) = self.known.get(id) else { return };
        let Some((epoch, _)) = self.counter.is_final(r, &k.slip) else {
            return;
        };
        // P1: a record that is here has the last word.
        let before = epoch.saturating_sub(1);
        if r.newest() >= before && !r.permits(before, &k.slip) {
            return;
        }
        self.finish(l, *id, epoch, None);
    }
    fn finish(&mut self, l: &Ledger, id: PaymentId, epoch: Epoch, count: Option<Arc<Kept>>) {
        self.paid.insert(id, (epoch, count));
        self.out.is_final.push(id);
        if let Some(m) = &mut self.member {
            m.finished(&id);
        }
        let children: Vec<Arc<Slip>> = self
            .known
            .values()
            .filter(|k| k.slip.payment().parents.contains(&id))
            .map(|k| k.slip.clone())
            .collect();
        for c in children {
            self.echo(l, &c, false);
        }
    }

    // ---- from others ----

    /// `Ok(true)`: good and new, pass it on. An error is a message that no
    /// honest node sends.
    pub fn handle(
        &mut self,
        l: &Ledger,
        now: u64,
        from: [u8; 32],
        msg: Gossip,
    ) -> Result<bool, &'static str> {
        match msg {
            Gossip::Vote { vote, packets } => self.on_vote(l, now, from, *vote, packets),
            Gossip::Payment(tx) => match self.pay(l, Arc::new(*tx), false) {
                Ok(new) => Ok(new),
                // Two honest nodes can differ about this for a moment.
                Err(Refused::TooEarly | Refused::NotVoted | Refused::Crowded) => Ok(false),
                Err(Refused::Bad(LedgerError::Core(_))) => Err("broken payment"),
                Err(Refused::Bad(_)) => Ok(false),
            },
            Gossip::WantPayments(ids) => {
                for id in ids {
                    if let Some(k) = self.known.get(&id) {
                        let tx = Gossip::Payment(Box::new(k.tx.as_ref().clone()));
                        self.out.send.push((Some(from), tx));
                    }
                }
                Ok(false)
            }
            Gossip::WantPackets {
                epoch,
                packer,
                from: at,
            } => {
                let vote = self.counter.vote_of(epoch, &packer);
                if let (Some(v), Some(s)) = (vote, self.counter.streams(epoch)) {
                    let at = usize::try_from(at).unwrap_or(usize::MAX);
                    let packets = s.packets(&packer).get(at..).unwrap_or_default().to_vec();
                    let vote = Box::new(v.msg());
                    self.out.send.push((Some(from), Gossip::Vote { vote, packets }));
                }
                Ok(false)
            }
            Gossip::Count(c) => self.on_count(l, now, c.0, &c.1),
        }
    }
    fn on_vote(
        &mut self,
        l: &Ledger,
        now: u64,
        from: [u8; 32],
        vote: VoteMsg,
        packets: Vec<Arc<Packet>>,
    ) -> Result<bool, &'static str> {
        let v = &vote.signed.vote;
        let (epoch, member) = (v.epoch, v.member);
        let newest = l.records().newest();
        let seen = self.counter.vote_of(epoch, &member);
        let old = seen.is_some_and(|s| s.vote().time > v.time || s.vote() == v);
        // P3 for all: a vote from another day is worth nothing here.
        let far = v.time.abs_diff(now) > l.records().times().day_ms;
        if old || far || epoch < newest || epoch > newest.saturating_add(2) {
            return Ok(false);
        }
        let Some(keys) = l.vote_keys(&member) else {
            return Ok(false);
        };
        // The vote its changes start from: the newest one here.
        let before = match self.parked.get(&member) {
            Some((v, _)) if v.vote().epoch == epoch => Some(v.clone()),
            _ => seen.cloned(),
        };
        let has = |t| before.as_ref().is_some_and(|b| b.vote().time == t);
        if vote.since.is_some_and(|t| !has(t)) {
            let have = self.counter.streams(epoch).map_or(0, |s| s.packets(&member).len());
            let want = Gossip::WantPackets {
                epoch,
                packer: member,
                from: u32::try_from(have).unwrap_or(u32::MAX),
            };
            self.out.send.push((Some(from), want));
            return Ok(false);
        }
        let vote = vote
            .verify(&self.genesis, &keys, before.as_deref())
            .map_err(|_| "forged vote")?;
        let vote = Arc::new(vote);
        if self.key.as_ref().is_some_and(|k| k.commit() == member) {
            if let Some(m) = &mut self.member {
                m.hears_himself(&vote);
            }
        }
        match self.add(l, vote.clone(), &packets) {
            Some(lack) => {
                match lack {
                    Lack::Packets(packer, from_there) => {
                        let want = Gossip::WantPackets {
                            epoch,
                            packer,
                            from: from_there,
                        };
                        self.out.send.push((Some(from), want));
                    }
                    Lack::Payments(packer) => {
                        let here = self.counter.streams(epoch).map(|s| s.packets(&packer));
                        let all = here.into_iter().flatten().chain(&packets);
                        let missing = self.missing(l, all);
                        self.want(Some(from), &missing);
                    }
                }
                self.parked.insert(member, (vote, packets));
            }
            None => {
                self.parked.remove(&member);
                let missing = self.missing(l, &packets);
                self.want(Some(from), &missing);
                // Others may have waited for just these packets.
                if !packets.is_empty() {
                    self.unpark(l);
                }
            }
        }
        Ok(true)
    }
    /// Tries the votes again that wait for something.
    fn unpark(&mut self, l: &Ledger) {
        for (_, (v, p)) in std::mem::take(&mut self.parked) {
            if self.add(l, v.clone(), &p).is_some() {
                self.parked.insert(v.vote().member, (v, p));
            }
        }
    }
    fn missing<'p>(
        &self,
        l: &Ledger,
        packets: impl IntoIterator<Item = &'p Arc<Packet>>,
    ) -> Vec<PaymentId> {
        let ids = packets.into_iter().flat_map(|p| p.ids.iter().copied());
        ids.filter(|id| !self.known.contains_key(id) && !l.records().is_spent_by(id))
            .collect()
    }
    fn want(&mut self, from: To, missing: &[PaymentId]) {
        if self.asked.len() < MAX_ASKED {
            self.asked.extend(missing);
        }
        for ids in missing.chunks(MAX_WANTED) {
            let want = Gossip::WantPayments(ids.to_vec());
            self.out.send.push((from, want));
        }
    }
    /// Counts a vote and gives its packets to this member's book. Returns
    /// what is missing for it.
    fn add(
        &mut self,
        l: &Ledger,
        vote: Arc<TrueVote>,
        packets: &[Arc<Packet>],
    ) -> Option<Lack> {
        let r = l.records();
        let known = &self.known;
        let has = |id: &PaymentId| known.contains_key(id) || r.is_spent_by(id);
        let full = match self.counter.add(r, vote.clone(), packets, has) {
            Ok(full) => full,
            // He has echoed payments that are not here. He has them.
            Err(AddError::Stream(StreamError::NoRoom { packer })) => {
                return Some(Lack::Payments(packer));
            }
            Err(AddError::Stream(StreamError::Missing { packer, have })) => {
                return Some(Lack::Packets(packer, have));
            }
            Err(AddError::Backwards { before }) => {
                self.accuse(l, &before, &vote);
                return None;
            }
            Err(_) => return None,
        };
        if let Some(m) = &mut self.member {
            if m.packets(r, &vote, packets).is_ok_and(|_| !packets.is_empty()) {
                self.dirty = true;
            }
        }
        for id in full {
            self.look(l, &id);
        }
        None
    }
    fn accuse(&mut self, l: &Ledger, a: &TrueVote, b: &TrueVote) {
        let slips = self.known.values().map(|k| &k.slip);
        let Some(e) = self.counter.evidence(l.records(), a, b, slips) else {
            return;
        };
        let ids = match &e {
            Evidence::Rivals { first, second } => vec![first.0, second.0],
            Evidence::LeftOut { payment, .. } => vec![*payment],
        };
        let txs = ids.iter().filter_map(|id| Some(self.known.get(id)?.tx.as_ref().clone()));
        let bytes = evidence_bytes(&e, &txs.collect::<Vec<_>>());
        self.out.evidence.push(bytes);
    }
    fn on_count(
        &mut self,
        l: &Ledger,
        now: u64,
        tx: Tx,
        count: &Count,
    ) -> Result<bool, &'static str> {
        let Ok(slip) = self.learn(l, Arc::new(tx), false) else {
            return Ok(false);
        };
        let id = slip.id();
        // P4: a record has passed without it. Then it goes into a block with
        // this count, however old the votes are by now.
        let passed = count.epoch < l.vote_epoch();
        let kept = self.paid.get(&id).map(|p| p.1.is_some());
        if kept == Some(true) || (kept.is_some() && !passed) || l.records().is_spent_by(&id) {
            return Ok(false);
        }
        let opened = open(l, count, &slip).ok_or("forged count")?;
        let good = if passed {
            l.records().as_ref().clone().book(&opened).is_ok()
        } else {
            payee_accepts(l.records(), &opened, now).is_ok()
        };
        if !good {
            return Ok(false);
        }
        let kept = Arc::new(Kept {
            raw: Arc::new(count.clone()),
            opened,
        });
        if passed {
            if let Some(tx) = self.known.get(&id).map(|k| k.tx.clone()) {
                self.keep(tx, &kept, false);
            }
        }
        let epoch = kept.opened.epoch();
        if let (Some(p), true) = (self.paid.get_mut(&id), passed) {
            *p = (epoch, Some(kept));
            return Ok(true);
        }
        self.finish(l, id, epoch, Some(kept));
        Ok(true)
    }
    fn keep(&mut self, tx: Arc<Tx>, c: &Kept, tell: bool) {
        if tell {
            let both = Box::new((tx.as_ref().clone(), c.raw.as_ref().clone()));
            self.out.send.push((None, Gossip::Count(both)));
        }
        self.out.write.push(BookEntry::Count(tx, c.raw.clone()));
    }
    /// Is this payment final and still in no block? Its count has to stay
    /// in the book.
    pub fn is_open(&self, id: &PaymentId) -> bool {
        self.paid.contains_key(id)
    }

    // ---- time and blocks ----

    /// Every few ten milliseconds, and after every message.
    pub fn tick(&mut self, l: &Ledger, now: u64) {
        let r = l.records();
        let start = match self.started {
            Some(at) => at,
            None => {
                self.started = Some(now);
                if let Some(k) = &self.key {
                    for epoch in [l.vote_epoch(), l.vote_epoch().saturating_add(1)] {
                        let (packer, from) = (k.commit(), 0);
                        let ask = Gossip::WantPackets { epoch, packer, from };
                        self.out.send.push((None, ask));
                    }
                }
                now
            }
        };
        if now.saturating_sub(start) < ASK_MS {
            return;
        }
        let front = self.counter.front(r);
        let Some(m) = &mut self.member else { return };
        if m.turn(r, now, front) {
            self.dirty = true;
            self.echoed = 0;
            self.feed(l);
            for (id, pack) in std::mem::take(&mut self.later) {
                if let Some(slip) = self.known.get(&id).map(|k| k.slip.clone()) {
                    self.echo(l, &slip, pack);
                }
            }
        }
        // A lost report would hold up the record.
        let again = now.saturating_sub(self.reported_ms) >= AGAIN_MS;
        let report = self.member.as_ref().and_then(|m| m.report(r));
        if let (true, Some(b), Some(key)) = (again, report, &self.key) {
            if let Ok(vote) = b.sign(&self.genesis, key) {
                let (vote, packets) = (Box::new(vote.msg()), b.packets.clone());
                self.out.send.push((None, Gossip::Vote { vote, packets }));
            }
            self.reported_ms = now;
        }
        let seats = r.list(l.vote_epoch()).map_or(1, |m| m.members().len()) as u64;
        let pause = (seats.saturating_mul(VOTE_BYTES).saturating_mul(1_000) / VOTE_LINE)
            .max(MIN_PAUSE_MS);
        let since = now.saturating_sub(self.voted_ms);
        let waits = self.known.len() > self.paid.len() && since >= AGAIN_MS;
        if (self.dirty && since >= pause) || waits {
            if let Some(m) = &mut self.member {
                m.vote(r, now);
            }
            self.voted_ms = now;
            self.dirty = false;
        }
    }
    /// The book of a new epoch needs the packets that others voted on
    /// before this member came to it.
    fn feed(&mut self, l: &Ledger) {
        let (Some(m), r) = (&mut self.member, l.records()) else {
            return;
        };
        let Some(e) = m.epoch() else { return };
        let Some(s) = self.counter.streams(e) else {
            return;
        };
        for p in s.packers() {
            if let Some(v) = self.counter.vote_of(e, p) {
                let _ = m.packets(r, v, s.packets(p));
            }
        }
    }

    /// The ledger has moved on by a block. `closed`: with a record.
    pub fn on_block(&mut self, l: &Ledger, closed: bool) {
        let r = l.records();
        let known = &self.known;
        self.paid.retain(|id, _| {
            let p = known.get(id).map(|k| k.slip.payment());
            let dead = p.is_some_and(|p| r.fate(id, p.last, &p.spends) == Some(Fate::Dead));
            !dead && !r.is_spent_by(id)
        });
        if closed {
            // P4, for whoever was paid and is away: what was final and is
            // only *held* in the record of its epoch keeps its count, on
            // disk as well. It goes to the others, for any of them may lead,
            // and into the next block that somebody makes who has it.
            let e = l.vote_epoch();
            let left = |p: &&PaymentId| self.paid.get(p).is_some_and(|p| p.0 < e && p.1.is_none());
            let keep: Vec<PaymentId> = self.paid.keys().filter(left).copied().collect();
            for id in keep {
                let (Some(c), Some(k)) = (self.kept(l, &id).map(Arc::new), self.known.get(&id)) else {
                    continue;
                };
                self.keep(k.tx.clone(), &c, true);
                if let Some(p) = self.paid.get_mut(&id) {
                    p.1 = Some(c);
                }
            }
            self.counter.forget(r);
            let newest = r.newest();
            self.parked.retain(|_, (v, _)| v.vote().epoch > newest);
        }
        let newest = r.newest();
        let paid = &self.paid;
        self.known.retain(|id, k| {
            let open = paid.contains_key(id) || r.is_waiting(id) || k.slip.payment().last > newest;
            let spent = k.slip.payment().spends.iter().any(|s| {
                r.current(&s.note).is_some_and(|m| {
                    m.version > s.version
                        || matches!(m.state, bhram_vote::types::State::Spent(p) if p != *id)
                })
            });
            open && !spent && !r.is_spent_by(id)
        });
        self.asked.retain(|id| !r.is_spent_by(id));
        if closed {
            self.asked.clear();
        }
        self.rivals.clear();
        for k in self.known.values() {
            for s in &k.slip.payment().spends {
                *self.rivals.entry(*s).or_default() += 1;
            }
        }
        let known = &self.known;
        self.made.retain(|_, (id, _)| known.contains_key(id));
        if let Some(m) = &mut self.member {
            m.retry(r);
        }
        self.dirty = true;
        self.try_early(l);
    }

    // ---- what a block rests on ----

    fn opened(&self, l: &Ledger, id: &PaymentId) -> Option<Opened> {
        if let Some((_, Some(c))) = self.paid.get(id) {
            return Some(c.opened.clone());
        }
        self.kept(l, id).map(|k| k.opened)
    }
    /// The count of a final payment, from our own counter.
    fn kept(&self, l: &Ledger, id: &PaymentId) -> Option<Kept> {
        let k = self.known.get(id)?;
        let (epoch, _) = self.counter.is_final(l.records(), &k.slip)?;
        let c = self.counter.count(l.records(), std::slice::from_ref(&k.slip), epoch).ok()?;
        let opened = open(l, &c, &k.slip)?;
        Some(Kept {
            raw: Arc::new(c),
            opened,
        })
    }
    /// Final payments that should stand in the next block, parents first:
    /// those that do more than pay, those that a record only holds, and
    /// what they are built on.
    pub fn for_block(&self, l: &Ledger) -> Vec<Arc<Tx>> {
        let r = l.records();
        let mut out: Vec<Arc<Tx>> = Vec::new();
        let mut there = BTreeSet::new();
        let mut todo: Vec<PaymentId> = self
            .paid
            .iter()
            .filter(|(id, (epoch, _))| {
                let acts = self.known.get(id).is_some_and(|k| !only_pays(&k.tx));
                acts || *epoch < l.vote_epoch()
            })
            .map(|(id, _)| *id)
            .rev()
            .collect();
        while let Some(id) = todo.pop() {
            let Some(k) = self.known.get(&id) else { continue };
            if there.contains(&id) || !self.paid.contains_key(&id) {
                continue;
            }
            let open = |p: &&PaymentId| !there.contains(*p) && !r.is_spent_by(p);
            let parents: Vec<PaymentId> =
                k.slip.payment().parents.iter().filter(open).copied().collect();
            if parents.is_empty() {
                there.insert(id);
                out.push(k.tx.clone());
            } else if parents.iter().all(|p| self.paid.contains_key(p)) {
                todo.push(id);
                todo.extend(parents);
            }
        }
        out
    }
    /// Counts for the voted transactions among these. `None`: one of them
    /// has none here (yet).
    pub fn counts(&self, l: &Ledger, txs: &[Tx]) -> Option<Vec<Opened>> {
        txs.iter()
            .filter(|tx| tx.last_epoch > 0)
            .map(|tx| self.opened(l, &tx.hash().into()))
            .collect()
    }

    /// For a leader: everything the record of the present epoch rests on,
    /// once enough reports are here.
    pub fn record(&mut self, l: &Ledger, now: u64) -> Option<Beside> {
        let (r, e) = (l.records(), l.vote_epoch());
        let list = r.list(e)?.clone();
        let mut votes: Vec<Arc<TrueVote>> = self
            .counter
            .reports(e)
            .filter(|v| list.has(&v.vote().member))
            .cloned()
            .collect();
        let here = list.weigh(votes.iter().map(|v| &v.vote().member));
        if !list.is_quorum(here) {
            return None;
        }
        let since = match self.reports_since {
            Some((of, at)) if of == e => at,
            _ => {
                self.reports_since = Some((e, now));
                now
            }
        };
        let waited = now.saturating_sub(since);
        if here < list.total() && waited < REPORT_WAIT_MS {
            return None;
        }
        loop {
            let leave = |votes: &mut Vec<Arc<TrueVote>>, m: OwnerCommit| {
                let before = votes.len();
                votes.retain(|v| v.vote().member != m);
                votes.len() < before
            };
            let reports = match self.resolve(e, &votes) {
                Ok(r) => r,
                Err(m) => {
                    if !leave(&mut votes, m) {
                        return None;
                    }
                    continue;
                }
            };
            let gone = match self.settle(l, reports.clone()) {
                Ok(b) => return Some(b),
                Err(CloseError::Report(m)) => m,
                Err(CloseError::Rivals { member, .. } | CloseError::ParentOpen { member, .. }) => {
                    member
                }
                Err(CloseError::Missing(id)) => {
                    // Ask once more before somebody is left out for it.
                    if waited < REPORT_WAIT_MS.saturating_mul(2) {
                        self.out.send.push((None, Gossip::WantPayments(vec![id])));
                        return None;
                    }
                    reports.iter().find(|r| r.echoed().any(|e| *e == id))?.member()
                }
                Err(_) => return None,
            };
            if !leave(&mut votes, gone) {
                return None;
            }
        }
    }
    fn resolve(&self, e: Epoch, votes: &[Arc<TrueVote>]) -> Result<Vec<Report>, OwnerCommit> {
        let mut out = Vec::with_capacity(votes.len());
        for v in votes {
            let r = self.counter.streams(e).map(|s| s.resolve(v.clone()));
            match r {
                Some(Ok(r)) => out.push(r),
                _ => return Err(v.vote().member),
            }
        }
        Ok(out)
    }
    /// The same reports give the same answer at every member: counts are
    /// added only where a report builds on a payment that needs one.
    fn settle(&self, l: &Ledger, reports: Vec<Report>) -> Result<Beside, CloseError> {
        let mut b = Beside {
            reports,
            ..Beside::default()
        };
        let mut todo: Vec<PaymentId> =
            b.reports.iter().flat_map(|r| r.echoed().copied()).collect();
        loop {
            while let Some(id) = todo.pop() {
                if b.payments.contains_key(&id) {
                    continue;
                }
                if let Some(k) = self.known.get(&id) {
                    b.payments.insert(id, k.tx.clone());
                    b.checked.insert(id);
                    todo.extend(k.slip.payment().parents.iter().copied());
                }
            }
            let why = match l.plan_record(&b) {
                Ok(_) => return Ok(b),
                Err(e) => e,
            };
            let parent = match &why {
                CloseError::ParentOpen { parent, .. }
                | CloseError::Count(_, BookError::ParentOpen(parent)) => *parent,
                _ => return Err(why),
            };
            let had = b.parents.iter().any(|c| c.slip().id() == parent);
            match self.opened(l, &parent) {
                Some(c) if !had => b.parents.insert(0, c),
                _ => return Err(why),
            }
            todo.push(parent);
        }
    }
    /// For a voter: what this proposed block rests on, from what is here.
    /// `None`: something is missing, so there is no vote for it now.
    pub fn beside(&mut self, l: &Ledger, block: &Block) -> Option<Beside> {
        let mut b = match &block.record {
            None => Beside::default(),
            Some(note) => self.named(l, note)?,
        };
        b.counts = self.counts(l, &block.txs)?;
        Some(b)
    }
    fn named(&mut self, l: &Ledger, note: &RecordNote) -> Option<Beside> {
        if note.epoch != l.vote_epoch() {
            return None;
        }
        let mut votes = Vec::with_capacity(note.reporters.len());
        for m in &note.reporters {
            match self.counter.vote_of(note.epoch, m).filter(|v| v.vote().report) {
                Some(v) => votes.push(v.clone()),
                None => {
                    let want = Gossip::WantPackets {
                        epoch: note.epoch,
                        packer: *m,
                        from: 0,
                    };
                    self.out.send.push((None, want));
                }
            }
        }
        if votes.len() < note.reporters.len() {
            return None;
        }
        let reports = self.resolve(note.epoch, &votes).ok()?;
        match self.settle(l, reports) {
            Ok(b) => Some(b),
            Err(CloseError::Missing(id)) => {
                self.out.send.push((None, Gossip::WantPayments(vec![id])));
                None
            }
            Err(_) => None,
        }
    }
    /// The own report of an epoch whose record is made without it, for
    /// `Payload::LateReport`. Ask before [`Votes::on_block`].
    pub fn left_out(&self, note: &RecordNote) -> Option<Vec<u8>> {
        let me = self.key.as_ref()?.commit();
        let v = self.counter.vote_of(note.epoch, &me)?;
        let left = v.vote().report && !note.reporters.contains(&me);
        left.then(|| v.signed().to_bytes())
    }
}

fn open(l: &Ledger, count: &Count, slip: &Arc<Slip>) -> Option<Opened> {
    let mut keys = BTreeMap::new();
    for v in &count.votes {
        let m = v.vote.member;
        keys.insert(m, l.vote_keys(&m)?);
    }
    let find = |id: &PaymentId| (*id == slip.id()).then(|| slip.clone());
    count.open(find, l.records(), |k| keys.get(k)).ok()?.pop()
}
