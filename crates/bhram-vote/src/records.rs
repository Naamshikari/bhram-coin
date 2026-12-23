//! The closing records and everything they decide: what is spent, held
//! or free, who is a member, which rules hold. Every node applies the
//! same blocks to it and gets the same answer.

use crate::codec::{self, Shared, Two};
use crate::count::Opened;
use crate::eras::{era_of, record_id, ClaimProof, MarkProof, Marks, Was};
use crate::list::{counts_from, Change, ListError, MemberList};
use crate::map::Map;
use crate::types::*;
use crate::vote::TrueVote;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::encoding::put_list;
use bhram_core::hash::tagged_hash;
use bhram_core::{Decode, Encode, GenesisHash, Hash32, OwnerCommit, Reader};

/// The rule that made a count valid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    /// Record `e-1` permits the payment.
    C1,
    /// Record `e-2` permits it, and the votes are a quorum of both lists.
    C3,
}

/// Why votes are not a valid count.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    NoEpoch,
    /// Voted after the payment's last epoch.
    RanOut,
    NoQuorum,
    /// The records needed are not here yet.
    NeedRecord,
    /// Neither C1 nor C3.
    NotPermitted,
}

/// Why a shown count is not booked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BookError {
    Refused(Refusal),
    /// The note was freed; this payment is of an older version.
    TooLate(NoteKey),
    /// E4: nothing is known about the note, and the payment's claim does
    /// not reach far enough.
    TooOld(NoteKey),
    /// Two rivals with valid counts: more than a third of the bonds is
    /// crooked (A1 is broken). The first stays.
    BoundBroken {
        note: NoteKey,
        other: PaymentId,
    },
    /// The parent has to be shown first, or in the same block before it.
    ParentOpen(PaymentId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CloseError {
    /// Not a report, for another epoch, twice, or not from the list.
    Report(OwnerCommit),
    /// This report names two rivals. It breaks M1, so it is evidence
    /// (S6) and no report.
    Rivals {
        member: OwnerCommit,
        first: PaymentId,
        second: PaymentId,
    },
    NoQuorum,
    /// Nobody told what this payment is.
    Missing(PaymentId),
    Count(PaymentId, BookError),
    /// A report names a payment built on one that is not final here. The
    /// honest reporter brings the count of the parent with his report;
    /// a block takes both or neither.
    ParentOpen {
        member: OwnerCommit,
        payment: PaymentId,
        parent: PaymentId,
    },
    List(ListError),
    /// This closing was planned on other records.
    Stale,
    /// Its root is not the one its changes give.
    Marks,
}

/// What the rules say about a payment named in a report. It has to be a
/// function of the chain, and must say `Good` for everything that an
/// honest member may have echoed: an input counts as existing when a
/// record up to this one has made it, spent or not.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Judged {
    Good(Arc<Slip>),
    Bad,
}

/// A report with the payments it echoes. Made
/// by [`crate::streams::Streams::resolve`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Report {
    pub(crate) vote: Arc<TrueVote>,
    /// With the lowest place where it stands, and whose stream that is.
    pub(crate) echoed: BTreeMap<PaymentId, (u32, OwnerCommit)>,
}
impl Report {
    pub fn member(&self) -> OwnerCommit {
        self.vote.vote().member
    }
    pub fn vote(&self) -> &Arc<TrueVote> {
        &self.vote
    }
    pub fn echoed(&self) -> impl Iterator<Item = &PaymentId> {
        self.echoed.keys()
    }
}

/// What the block with the record decides besides the payments.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Orders {
    /// In the member list of epoch `number + 2`.
    pub changes: Vec<Change>,
    /// Rules of epoch `number + 2`; `None`: as before.
    pub rules: Option<Hash32>,
    /// From this record on; `None`: as before.
    pub bars: Option<Bars>,
}

/// The record of one epoch, as others see it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Record {
    pub number: Epoch,
    /// S4: weighted middle of the report times, never before the time of
    /// the record before.
    pub time: u64,
    pub previous: Hash32,
    /// Every mark that is not as the record before had it, by note.
    pub marks: Vec<(NoteKey, Mark)>,
    /// Payments booked as *spent* since the record before.
    pub spent: Vec<PaymentId>,
    /// Notes the week freed.
    pub freed: Vec<NoteKey>,
    /// Rivals that both had a quorum: proof that A1 is broken.
    pub broken: Vec<(PaymentId, PaymentId)>,
    /// S7.4: payments without a proof, and the bond that pays for each.
    pub late: Vec<(PaymentId, OwnerCommit)>,
    /// The era that ended with the record before, and the root of its
    /// marks. Its tree stays with [`Records::closed_era`] for two eras;
    /// an archive takes it from there.
    pub closed: Option<(Era, Hash32)>,
}

/// S7.1: a payment whose proof has not come.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Open {
    /// Who answers for it.
    bond: OwnerCommit,
    since: Epoch,
    /// The record has named it as late already.
    late: bool,
}
impl Encode for Open {
    fn encode(&self, out: &mut Vec<u8>) {
        self.bond.encode(out);
        self.since.encode(out);
        out.push(u8::from(self.late));
    }
}
impl Decode for Open {
    const MAX_BYTES: usize = 41;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            bond: Decode::decode(r)?,
            since: r.u64()?,
            late: r.bool()?,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Quarrel {
    /// First record that shows it as it is.
    first: Epoch,
    /// Record and time where the week starts.
    start: Option<(Epoch, u64)>,
    notes: Vec<NoteKey>,
}
impl Encode for Quarrel {
    fn encode(&self, out: &mut Vec<u8>) {
        self.first.encode(out);
        let (record, time) = self.start.unwrap_or_default();
        record.encode(out);
        time.encode(out);
        put_list(out, &self.notes);
    }
}
impl Decode for Quarrel {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let (first, record, time) = (r.u64()?, r.u64()?, r.u64()?);
        // Record 0 starts no week.
        let start = (record > 0).then_some((record, time));
        let notes = r.list(usize::MAX, "quarrel")?;
        Ok(Self {
            first,
            start,
            notes,
        })
    }
}

/// All records up to the newest, as far as they are still needed.
#[derive(Clone, Debug)]
pub struct Records {
    genesis: GenesisHash,
    times: Times,
    newest: Epoch,
    time: u64,
    id: Hash32,
    lists: BTreeMap<Epoch, Shared<MemberList>>,
    rules: BTreeMap<Epoch, Hash32>,
    bars: BTreeMap<Epoch, Shared<Bars>>,
    /// As the newest record has them. All maps share what did not
    /// change, so a copy of the records costs little.
    marks: Marks,
    /// Roots of the closed eras, for ever.
    eras: Vec<Hash32>,
    /// From counts booked since the newest record, for the next one.
    fresh: Map<NoteKey, Mark, true>,
    /// For each record: what the marks it changed were before.
    undo: BTreeMap<Epoch, Map<NoteKey, Was, true>>,
    /// The marks of the last records before the newest, for proofs. Not
    /// in a snapshot.
    earlier: BTreeMap<Epoch, Marks>,
    /// The other half of the ids of these records and the newest.
    rests: BTreeMap<Epoch, Hash32>,
    /// Notes that are held, and since which record.
    held: BTreeMap<NoteKey, Epoch>,
    /// Payments that hold a note.
    waiting: BTreeMap<PaymentId, Shared<Slip>>,
    /// Payments booked as spent, and since which record. The first map
    /// has all; the others are the same by record, and of the next one.
    done: Map<PaymentId, Epoch, false>,
    done_at: BTreeMap<Epoch, Map<PaymentId, Epoch, true>>,
    done_fresh: Map<PaymentId, Epoch, true>,
    /// S7: payments without a proof, how many each bond answers for, and
    /// proofs that came before their payment.
    open: Map<PaymentId, Open, true>,
    owing: BTreeMap<OwnerCommit, u64>,
    proven: Map<PaymentId, Epoch, true>,
    quarrels: BTreeMap<Hash32, Quarrel>,
    /// M4: every vote key that ever had a seat.
    used_keys: BTreeSet<OwnerCommit>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Changes {
    marks: BTreeMap<NoteKey, Mark>,
    waiting: BTreeMap<PaymentId, Shared<Slip>>,
    done: BTreeSet<PaymentId>,
}

/// A record that was worked out and not booked yet. As bytes it is what
/// a node needs that applies the block without the reports.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Closing {
    /// Newest record it was planned on, and what was booked since.
    previous: Hash32,
    booked: Hash32,
    number: Epoch,
    time: u64,
    changes: Changes,
    quarrels: BTreeMap<Hash32, Quarrel>,
    new_keys: BTreeSet<OwnerCommit>,
    list: Shared<MemberList>,
    rules: Hash32,
    bars: Shared<Bars>,
    freed: BTreeSet<NoteKey>,
    broken: Vec<Two<PaymentId, PaymentId>>,
    /// S7: new open payments and who answers, and those named as late.
    opened: BTreeMap<PaymentId, OwnerCommit>,
    late: BTreeSet<PaymentId>,
    /// Over all marks with this record.
    marks_root: Hash32,
}
impl Closing {
    pub fn number(&self) -> Epoch {
        self.number
    }
    /// Id of the record: over the root of all marks, and over the rest.
    pub fn id(&self) -> Hash32 {
        record_id(&self.marks_root, &self.rest())
    }
    fn rest(&self) -> Hash32 {
        let mut bytes = Vec::new();
        codec::put_map(&mut bytes, &self.changes.marks);
        self.encode_rest(&mut bytes);
        Hash32(tagged_hash("vote-record-rest", &[&bytes]))
    }
    fn encode_rest(&self, out: &mut Vec<u8>) {
        self.previous.encode(out);
        self.booked.encode(out);
        self.number.encode(out);
        self.time.encode(out);
        codec::put_map(out, &self.changes.waiting);
        codec::put_set(out, &self.changes.done);
        codec::put_map(out, &self.quarrels);
        codec::put_set(out, &self.new_keys);
        self.list.encode(out);
        self.rules.encode(out);
        self.bars.encode(out);
        codec::put_set(out, &self.freed);
        put_list(out, &self.broken);
        codec::put_map(out, &self.opened);
        codec::put_set(out, &self.late);
    }
}
impl Encode for Closing {
    fn encode(&self, out: &mut Vec<u8>) {
        codec::put_map(out, &self.changes.marks);
        self.encode_rest(out);
        self.marks_root.encode(out);
    }
}
impl Decode for Closing {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let marks = codec::map(r)?;
        let (previous, booked) = (Decode::decode(r)?, Decode::decode(r)?);
        let (number, time) = (r.u64()?, r.u64()?);
        Ok(Self {
            previous,
            booked,
            number,
            time,
            changes: Changes {
                marks,
                waiting: codec::map(r)?,
                done: codec::set(r)?,
            },
            quarrels: codec::map(r)?,
            new_keys: codec::set(r)?,
            list: Decode::decode(r)?,
            rules: Decode::decode(r)?,
            bars: Decode::decode(r)?,
            freed: codec::set(r)?,
            broken: r.list(usize::MAX, "broken pairs")?,
            opened: codec::map(r)?,
            late: codec::set(r)?,
            marks_root: Decode::decode(r)?,
        })
    }
}

/// E4: a note nobody knows counts as its payment says, if the claim
/// covers all eras before `reach`.
fn claimed(s: &Spend, until: Era, reach: Era) -> Option<Mark> {
    (until >= reach).then_some(Mark {
        version: if until == 0 { 0 } else { s.version },
        state: State::Nothing,
    })
}

/// Changes of one block over the records: an error leaves the records
/// as they were.
struct Draft<'a> {
    base: &'a Records,
    new: Changes,
}
impl Draft<'_> {
    fn mark(&self, note: &NoteKey) -> Option<Mark> {
        let new = self.new.marks.get(note).cloned();
        new.or_else(|| self.base.current(note))
    }
    /// The mark of a spent note as this record finds it. `None`: too old.
    /// It asks less than E4 does of this record, namely what E4 asked of
    /// the oldest record a count can stand on: with a count from before
    /// the border of two eras a payment can be final, so it has to be
    /// held.
    fn view(&self, s: &Spend, until: Era) -> Option<Mark> {
        let reach = self.base.era(self.base.newest.saturating_add(1));
        self.mark(&s.note)
            .or_else(|| claimed(s, until, reach.saturating_sub(2)))
    }
    fn slip(&self, id: &PaymentId) -> Option<&Arc<Slip>> {
        self.new
            .waiting
            .get(id)
            .or_else(|| self.base.waiting.get(id))
            .map(|s| &s.0)
    }
    fn is_done(&self, id: &PaymentId) -> bool {
        self.new.done.contains(id) || self.base.is_spent_by(id)
    }
    fn open_parent(&self, p: &Payment) -> Option<PaymentId> {
        p.parents.iter().find(|q| !self.is_done(q)).copied()
    }
    /// S2: *spent*, with all its notes. S3: everything that lost a note
    /// to it is struck from its other notes. The caller has checked the
    /// count.
    fn spend(&mut self, slip: &Slip) -> Result<(), BookError> {
        let (id, p) = (slip.id(), slip.payment());
        if self.is_done(&id) {
            return Ok(());
        }
        let mut losers = BTreeSet::new();
        for (s, until) in p.claims() {
            let m = self.view(s, until).ok_or(BookError::TooOld(s.note))?;
            if m.version != s.version {
                return Err(BookError::TooLate(s.note));
            }
            match m.state {
                State::Nothing => {}
                State::Spent(other) => {
                    return Err(BookError::BoundBroken {
                        note: s.note,
                        other,
                    });
                }
                State::Held(set) => losers.extend(set),
            }
        }
        if let Some(q) = self.open_parent(p) {
            return Err(BookError::ParentOpen(q));
        }
        losers.remove(&id);
        for s in &p.spends {
            let mark = Mark {
                version: s.version,
                state: State::Spent(id),
            };
            self.new.marks.insert(s.note, mark);
        }
        self.new.done.insert(id);
        for l in losers {
            self.strike(&l);
        }
        Ok(())
    }
    /// S3.
    fn strike(&mut self, id: &PaymentId) {
        let Some(slip) = self.slip(id).cloned() else {
            return;
        };
        for s in &slip.payment().spends {
            let Some(mut m) = self.mark(&s.note) else {
                continue;
            };
            if let State::Held(set) = &mut m.state {
                if set.remove(id) {
                    if set.is_empty() {
                        m.state = State::Nothing;
                    }
                    self.new.marks.insert(s.note, m);
                }
            }
        }
    }
    /// S2: *held* for all its notes, unless it can never finish.
    fn hold(&mut self, slip: &Arc<Slip>) {
        let id = slip.id();
        let alive = slip.payment().claims().all(|(s, until)| {
            self.view(s, until)
                .is_some_and(|m| m.version == s.version && !matches!(m.state, State::Spent(_)))
        });
        if !alive {
            return;
        }
        for (s, until) in slip.payment().claims() {
            let Some(mut m) = self.view(s, until) else {
                continue;
            };
            match &mut m.state {
                State::Held(set) => {
                    if !set.insert(id) {
                        continue;
                    }
                }
                state => *state = State::Held(BTreeSet::from([id])),
            }
            self.new.marks.insert(s.note, m);
        }
        if !self.base.waiting.contains_key(&id) {
            self.new.waiting.insert(id, Shared(slip.clone()));
        }
    }
    /// Section 6: the quarrels after record `number`, each with all
    /// notes that hang on it, by a name that changes when it changes.
    fn quarrels(&self, number: Epoch, bars: &Bars) -> BTreeMap<Hash32, Vec<(NoteKey, Mark)>> {
        let held: BTreeMap<NoteKey, (Mark, BTreeSet<PaymentId>)> = self
            .base
            .held
            .keys()
            .chain(self.new.marks.keys())
            .filter_map(|n| {
                let m = self.mark(n)?;
                let State::Held(set) = &m.state else {
                    return None;
                };
                let set = set.clone();
                Some((*n, (m, set)))
            })
            .collect();
        // Ran out, or its owner is being recovered. The emergency lock
        // passes; it starts no week. The backup key is not barred, so its
        // payment is over only when it ran out.
        let over = |id: &PaymentId| {
            self.slip(id).is_none_or(|slip| {
                let barred = !slip.by_backup() && bars.owners.contains(&slip.owner());
                slip.payment().last <= number || barred
            })
        };
        let mut seen: BTreeSet<NoteKey> = BTreeSet::new();
        let mut found = BTreeMap::new();
        for (start, (_, set)) in &held {
            let quarrels = set.len() > 1 || set.iter().any(over);
            if !quarrels || !seen.insert(*start) {
                continue;
            }
            let mut todo = Vec::from([*start]);
            let mut notes: BTreeMap<NoteKey, Mark> = BTreeMap::new();
            while let Some(n) = todo.pop() {
                let Some((mark, set)) = held.get(&n) else {
                    continue;
                };
                notes.insert(n, mark.clone());
                for slip in set.iter().filter_map(|p| self.slip(p)) {
                    for s in &slip.payment().spends {
                        if held.contains_key(&s.note) && seen.insert(s.note) {
                            todo.push(s.note);
                        }
                    }
                }
            }
            let mut bytes = Vec::new();
            for (n, m) in &notes {
                n.encode(&mut bytes);
                m.encode(&mut bytes);
            }
            found.insert(
                Hash32(tagged_hash("vote-quarrel", &[&bytes])),
                notes.into_iter().collect(),
            );
        }
        found
    }
}

impl Records {
    /// The empty record before the first epoch. `first` is the list of
    /// epochs 1 and 2.
    pub fn genesis(
        genesis: GenesisHash,
        times: Times,
        first: MemberList,
        rules: Hash32,
        time: u64,
    ) -> Self {
        let used_keys = first.members().iter().map(|m| m.vote_key).collect();
        let rest = Hash32(tagged_hash(
            "vote-record-0",
            &[&genesis.0, &times.to_bytes(), &first.root().0, &rules.0],
        ));
        let marks = Marks::default();
        let id = record_id(&marks.id(), &rest);
        let first = Shared(Arc::new(first));
        Self {
            genesis,
            times,
            newest: 0,
            time,
            id,
            lists: BTreeMap::from([(1, first.clone()), (2, first)]),
            rules: BTreeMap::from([(1, rules), (2, rules)]),
            bars: BTreeMap::from([(0, Shared(Arc::new(Bars::default())))]),
            marks,
            eras: Vec::new(),
            open: Map::default(),
            owing: BTreeMap::new(),
            proven: Map::default(),
            fresh: Map::default(),
            undo: BTreeMap::new(),
            earlier: BTreeMap::new(),
            rests: BTreeMap::from([(0, rest)]),
            held: BTreeMap::new(),
            waiting: BTreeMap::new(),
            done: Map::default(),
            done_at: BTreeMap::new(),
            done_fresh: Map::default(),
            quarrels: BTreeMap::new(),
            used_keys,
        }
    }
    pub fn network(&self) -> &GenesisHash {
        &self.genesis
    }
    pub fn times(&self) -> &Times {
        &self.times
    }
    /// Number of the newest record. Epochs up to `newest + 2` have lists.
    pub fn newest(&self) -> Epoch {
        self.newest
    }
    pub fn time(&self) -> u64 {
        self.time
    }
    /// Id of the newest record.
    pub fn id(&self) -> Hash32 {
        self.id
    }
    /// Hash over everything, to compare two nodes or to check a snapshot.
    /// The maps give their roots, so it does not read them.
    pub fn root(&self) -> Hash32 {
        let mut b = Vec::new();
        self.encode_small(&mut b);
        self.marks.all_roots(&mut b);
        for root in [self.fresh.root(), self.open.root(), self.proven.root()] {
            root.encode(&mut b);
        }
        for (e, m) in &self.undo {
            e.encode(&mut b);
            m.root().encode(&mut b);
        }
        for (e, m) in &self.done_at {
            e.encode(&mut b);
            m.root().encode(&mut b);
        }
        self.done_fresh.root().encode(&mut b);
        Hash32(tagged_hash("vote-records", &[&b]))
    }
    pub fn list(&self, epoch: Epoch) -> Option<&Arc<MemberList>> {
        self.lists.get(&epoch).map(|l| &l.0)
    }
    /// M6: members of the epoch, and whoever left with it.
    pub fn may_vote(&self, epoch: Epoch, vote_key: &OwnerCommit) -> bool {
        [Some(epoch), epoch.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|e| self.list(e))
            .any(|l| l.has(vote_key))
    }
    pub fn rules(&self, epoch: Epoch) -> Option<&Hash32> {
        self.rules.get(&epoch)
    }
    fn era(&self, record: Epoch) -> Era {
        era_of(record, self.times.era_records.max(3))
    }
    /// E2: what record `record` says about a note. `None`: it does not
    /// know the note, or it cannot be asked any more.
    pub fn mark(&self, record: Epoch, note: &NoteKey) -> Option<Mark> {
        self.view(record, note)?
    }
    /// The outer `None`: the record is not made yet, or so old that this
    /// note cannot be answered.
    fn view(&self, record: Epoch, note: &NoteKey) -> Option<Option<Mark>> {
        if record > self.newest {
            return None;
        }
        let oldest = self.era(record).saturating_sub(1);
        // The first later record that changed it knows what it was.
        let mut later = self.undo.range(record.saturating_add(1)..);
        let known = match later.find_map(|(_, m)| m.get(note)) {
            Some(Was(was)) => was.clone(),
            // The tree of the oldest era has to be in memory.
            None if oldest.saturating_add(2) < self.marks.era => return None,
            None => self.marks.get(note),
        };
        Some(known.filter(|k| k.era >= oldest).map(|k| k.mark))
    }
    /// Shows somebody without the records what record `record`, one of
    /// the last three, says about a note. After a snapshot the older two
    /// are missing until two more records are made.
    pub fn prove(&self, record: Epoch, note: &NoteKey) -> Option<MarkProof> {
        let marks = if record == self.newest {
            &self.marks
        } else {
            self.earlier.get(&record)?
        };
        Some(MarkProof::build(marks, *self.rests.get(&record)?, note))
    }
    /// The tree of a closed era, while it is in memory: for archives, and
    /// for wallets that keep the paths of their notes (E3).
    pub fn closed_era(&self, era: Era) -> Option<&Map<NoteKey, Mark, true>> {
        self.marks.tree(era).filter(|_| era < self.marks.era)
    }
    /// Roots of all closed eras, from era 0.
    pub fn era_roots(&self) -> &[Hash32] {
        &self.eras
    }
    /// E3: is this claim of a payment true? `born`: the era in which the
    /// note was made, if the rules know it. A true claim stays true.
    pub fn claim_holds(
        &self,
        spend: &Spend,
        until: Era,
        born: Option<Era>,
        proof: &ClaimProof,
    ) -> bool {
        proof.holds(&self.eras, spend, until, born)
    }
    /// The marks with the next record, what they were before it, and the
    /// root of the era that ended.
    fn next_marks(
        &self,
        new: &BTreeMap<NoteKey, Mark>,
    ) -> (Marks, Map<NoteKey, Was, true>, Option<Hash32>) {
        let (mut marks, mut undo) = (self.marks.clone(), Map::default());
        let ends = self.era(self.newest.saturating_add(1)) > self.marks.era;
        let closed = ends.then(|| marks.next_era(self.held.keys()));
        let booked = self.fresh.iter().filter(|(n, _)| !new.contains_key(n));
        for (note, mark) in booked.chain(new) {
            let old = self.marks.get(note);
            if old.as_ref().is_some_and(|k| k.mark == *mark) {
                continue;
            }
            undo.insert(*note, Was(old));
            marks.set(*note, mark.clone());
        }
        (marks, undo, closed)
    }

    /// S7: which bond a packer votes for, and how many open payments it
    /// may have.
    pub fn room(&self, epoch: Epoch, packer: &OwnerCommit) -> Option<(OwnerCommit, u64)> {
        let (list, m) = [Some(epoch), epoch.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|e| self.list(e))
            .find_map(|l| Some((l, l.seat(packer)?)))?;
        let room = u128::from(self.times.room)
            .saturating_mul(m.weight.into())
            .checked_div(list.total())?;
        Some((m.bond, u64::try_from(room).unwrap_or(u64::MAX)))
    }
    /// S7.3: open payments this bond answers for.
    pub fn owing(&self, bond: &OwnerCommit) -> u64 {
        self.owing.get(bond).copied().unwrap_or(0)
    }
    /// S7.1: is it booked or held, and without its proof?
    pub fn is_open(&self, id: &PaymentId) -> bool {
        self.open.contains(id)
    }
    /// S7.4: may a report of `epoch` say that there is no proof?
    pub fn is_due(&self, epoch: Epoch, id: &PaymentId) -> bool {
        self.open
            .get(id)
            .is_some_and(|o| !o.late && o.since.saturating_add(self.times.grace) <= epoch)
    }
    /// S7: a block has booked the proof of this payment, whoever brought
    /// it, before the payment or after.
    pub fn book_proof(&mut self, id: &PaymentId) {
        if self.open.contains(id) {
            self.close_open(id);
        } else {
            self.proven.insert(*id, self.newest.saturating_add(1));
        }
    }
    fn close_open(&mut self, id: &PaymentId) {
        let Some(o) = self.open.get(id).cloned() else {
            return;
        };
        self.open.remove(id);
        if let Some(n) = self.owing.get_mut(&o.bond) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.owing.remove(&o.bond);
            }
        }
    }
    /// Oldest record that can still be asked about every note. Evidence
    /// (G2) needs it as long as a bond is held, C3 for two records.
    fn floor(&self) -> Epoch {
        let window = self.times.max_life_epochs.max(3);
        self.newest.saturating_sub(window)
    }
    /// Can [`Records::permits`] speak for this record?
    pub(crate) fn knows(&self, record: Epoch) -> bool {
        (self.floor()..=self.newest).contains(&record)
            && self.era(record).saturating_add(1) >= self.marks.era
    }
    /// The newest record and every count booked since.
    pub fn current(&self, note: &NoteKey) -> Option<Mark> {
        let old = || self.marks.get(note).map(|k| k.mark);
        self.fresh.get(note).cloned().or_else(old)
    }
    /// Bars in force in a record. Kept as long as the lists.
    fn bars(&self, record: Epoch) -> Option<&Arc<Bars>> {
        self.bars.range(..=record).next_back().map(|(_, b)| &b.0)
    }
    /// "Spent by P". Known by P's id for twice the longest life of a
    /// payment, and longer while something is held that may name it; nobody has to name an older parent.
    pub fn is_spent_by(&self, id: &PaymentId) -> bool {
        self.done.contains(id) || self.done_fresh.contains(id)
    }
    /// Is it still held for a note?
    pub fn is_waiting(&self, id: &PaymentId) -> bool {
        self.waiting.contains_key(id)
    }
    /// The payments that hold notes. Whoever has a count of one of them
    /// shows it (P4).
    pub fn waiting(&self) -> impl Iterator<Item = &Arc<Slip>> {
        self.waiting.values().map(|s| &s.0)
    }
    /// Section 6: does the newest record show a quarrel that touches this
    /// payment? Whoever was paid with it shows his count now (P4).
    pub fn in_quarrel(&self, slip: &Slip) -> bool {
        let spends = &slip.payment().spends;
        let touched = |n: &NoteKey| spends.iter().any(|s| s.note == *n);
        self.quarrels.values().flat_map(|q| &q.notes).any(touched)
    }
    /// "Record `record` permits P", without the last epoch, which
    /// [`Records::judge`] looks at.
    pub fn permits(&self, record: Epoch, slip: &Slip) -> bool {
        let id = slip.id();
        let reach = self.era(record).saturating_sub(1);
        let free = |(s, until): (&Spend, Era)| {
            self.view(record, &s.note)
                .and_then(|known| known.or_else(|| claimed(s, until, reach)))
                .is_some_and(|m| m.permits(&id, s.version))
        };
        self.bars(record).is_some_and(|b| b.permits(slip)) && slip.payment().claims().all(free)
    }
    /// 7b.3: rules of the epoch, or a payment that already waits.
    pub fn rules_fit(&self, epoch: Epoch, slip: &Slip) -> bool {
        self.rules(epoch) == Some(&slip.payment().rules) || self.is_waiting(&slip.id())
    }

    /// P1: are the votes of `voters` in `epoch` a valid count?
    pub fn judge(
        &self,
        slip: &Slip,
        epoch: Epoch,
        voters: &BTreeSet<OwnerCommit>,
    ) -> Result<Rule, Refusal> {
        let list = self.list(epoch).ok_or(Refusal::NoEpoch)?;
        let now = list.is_quorum(list.weigh(voters));
        let before = epoch.checked_sub(1).and_then(|e| self.list(e));
        let both = before.is_some_and(|l| l.is_quorum(l.weigh(voters)));
        self.judge_weights(slip, epoch, now, both)
    }
    /// The same when it is known already whether the votes are a quorum
    /// of `L_e` and of `L_{e-1}`.
    pub fn judge_weights(
        &self,
        slip: &Slip,
        epoch: Epoch,
        quorum: bool,
        quorum_before: bool,
    ) -> Result<Rule, Refusal> {
        if epoch > slip.payment().last {
            return Err(Refusal::RanOut);
        }
        if !quorum {
            return Err(Refusal::NoQuorum);
        }
        let before = epoch.checked_sub(1).ok_or(Refusal::NoEpoch)?;
        if self.permits(before, slip) {
            return Ok(Rule::C1);
        }
        let missing = if before > self.newest {
            Refusal::NeedRecord
        } else {
            Refusal::NotPermitted
        };
        let two_before = epoch.checked_sub(2).ok_or(missing)?;
        if quorum_before && self.permits(two_before, slip) {
            Ok(Rule::C3)
        } else {
            Err(missing)
        }
    }

    fn draft(&self) -> Draft<'_> {
        Draft {
            base: self,
            new: Changes::default(),
        }
    }
    fn book_into(&self, d: &mut Draft<'_>, c: &Opened) -> Result<(), BookError> {
        if d.is_done(&c.slip.id()) {
            return Ok(());
        }
        // After the freeing a count of the old version is dead (T3).
        for (s, until) in c.slip.payment().claims() {
            let m = d.view(s, until).ok_or(BookError::TooOld(s.note))?;
            if m.version != s.version {
                return Err(BookError::TooLate(s.note));
            }
        }
        self.judge(&c.slip, c.epoch, &c.voters())
            .map_err(BookError::Refused)?;
        d.spend(&c.slip)
    }

    /// S2 and section 6: a valid count shown in any block turns the
    /// payment into *spent*. It becomes part of the next record. P3 is
    /// not asked here: during the week a count may be old.
    pub fn book(&mut self, count: &Opened) -> Result<(), BookError> {
        let mut d = self.draft();
        self.book_into(&mut d, count)?;
        let changes = d.new;
        self.commit(changes);
        Ok(())
    }

    /// The same for a block that is final: a quorum has seen the count, and
    /// whoever only follows the chain does not have it.
    pub fn book_final(&mut self, slip: &Arc<Slip>) -> Result<(), BookError> {
        let mut d = self.draft();
        d.spend(slip)?;
        let changes = d.new;
        self.commit(changes);
        Ok(())
    }
    /// M4: did this vote key ever have a seat?
    pub fn key_was_used(&self, vote_key: &OwnerCommit) -> bool {
        self.used_keys.contains(vote_key)
    }

    /// S1 to S5: works out the record of epoch `newest + 1` and changes
    /// nothing. `counts` are booked first, in order, so a parent stands
    /// before what is built on it. `judged` tells what the rules say
    /// about a payment; `None` means that its data is missing. An error
    /// names what the maker of the block has to leave out or add.
    pub fn plan(
        &self,
        reports: &[Report],
        counts: &[Opened],
        judged: impl Fn(&PaymentId) -> Option<Judged>,
        orders: &Orders,
    ) -> Result<Closing, CloseError> {
        let before = self.newest;
        let e = before.saturating_add(1);
        let list = self.list(e).ok_or(CloseError::NoQuorum)?;
        let time = self.report_time(e, list, reports)?;

        let mut d = self.draft();
        for c in counts {
            self.book_into(&mut d, c)
                .map_err(|why| CloseError::Count(c.slip.id(), why))?;
        }

        // Everything named in any of the reports.
        let mut named: BTreeMap<PaymentId, Vec<OwnerCommit>> = BTreeMap::new();
        for r in reports {
            for id in r.echoed() {
                named.entry(*id).or_default().push(r.member());
            }
        }
        let mut good: BTreeMap<PaymentId, Arc<Slip>> = BTreeMap::new();
        for id in named.keys().filter(|id| !d.is_done(id)) {
            match judged(id).ok_or(CloseError::Missing(*id))? {
                Judged::Good(slip) if slip.id() == *id => {
                    good.insert(*id, slip);
                }
                _ => {}
            }
        }
        for r in reports {
            one_payment_per_note(r, &good)?;
        }
        good.retain(|_, slip| {
            let last = slip.payment().last;
            last >= e
                && last.saturating_sub(e) <= self.times.max_life_epochs
                && self.rules_fit(e, slip)
        });

        // A report is a vote: a quorum of reports is a count (C1 only,
        // so that everybody computes the same record).
        let mut broken = Vec::new();
        let mut paid: Vec<Arc<Slip>> = good
            .iter()
            .filter(|(id, slip)| {
                let voters = named.get(id).map(Vec::as_slice).unwrap_or_default();
                list.is_quorum(list.weigh(voters)) && self.permits(before, slip)
            })
            .map(|(_, slip)| slip.clone())
            .collect();
        loop {
            let left = paid.len();
            paid.retain(|slip| match d.spend(slip) {
                Err(BookError::ParentOpen(_)) => true,
                Err(BookError::BoundBroken { other, .. }) => {
                    broken.push(Two(other, slip.id()));
                    false
                }
                _ => false,
            });
            if paid.len() == left {
                break;
            }
        }

        // S2: the rest is held. A payment that neither record e-1 nor
        // e-2 permits cannot have a count from epoch e, so it is not:
        // nobody can feed a quarrel with new rivals.
        for (id, slip) in &good {
            let possible = self.permits(before, slip)
                || before.checked_sub(1).is_some_and(|r| self.permits(r, slip));
            if d.is_done(id) || !possible {
                continue;
            }
            if let Some(parent) = d.open_parent(slip.payment()) {
                let member = named
                    .get(id)
                    .and_then(|m| m.first())
                    .copied()
                    .unwrap_or_default();
                return Err(CloseError::ParentOpen {
                    member,
                    payment: *id,
                    parent,
                });
            }
            d.hold(slip);
        }

        let after = e.saturating_add(1);
        let bars = match &orders.bars {
            Some(b) => Shared(Arc::new(b.clone())),
            None => Shared(self.bars(before).cloned().unwrap_or_default()),
        };
        let (quarrels, freed) = self.run_weeks(&mut d, e, time, &bars.0);
        let mut new_keys = BTreeSet::new();
        let next = self.list(after).ok_or(CloseError::NoQuorum)?;
        let next = if orders.changes.is_empty() {
            next.clone()
        } else {
            let list = next
                .changed(&orders.changes, &self.used_keys, &mut new_keys)
                .map_err(CloseError::List)?;
            Arc::new(list)
        };
        let rules = orders
            .rules
            .or_else(|| self.rules(after).copied())
            .unwrap_or_default();
        // S7.1: who answers for what is new and has no proof.
        let mut opened = BTreeMap::new();
        for (id, slip) in &good {
            let booked = d.is_done(id) || d.slip(id).is_some();
            let has = self.open.contains(id) || self.proven.contains(id);
            if !slip.payment().proof_later || !booked || has {
                continue;
            }
            let first = reports.iter().filter_map(|r| r.echoed.get(id)).min();
            if let Some((bond, _)) = first.and_then(|(_, packer)| self.room(e, packer)) {
                opened.insert(*id, bond);
            }
        }
        // S7.4.
        let mut in_vain: BTreeMap<PaymentId, u128> = BTreeMap::new();
        for r in reports {
            for id in r.vote.missing().iter().filter(|id| self.is_due(e, id)) {
                let sum = in_vain.entry(*id).or_default();
                *sum = sum.saturating_add(list.weight(&r.member()).into());
            }
        }
        in_vain.retain(|_, w| list.is_quorum(*w));
        let late = in_vain.into_keys().collect();

        let marks_root = self.next_marks(&d.new.marks).0.id();
        Ok(Closing {
            opened,
            late,
            marks_root,
            previous: self.id,
            booked: self.booked(),
            number: e,
            time,
            changes: d.new,
            quarrels,
            new_keys,
            list: Shared(next),
            rules,
            bars,
            freed,
            broken,
        })
    }
    /// What was booked since the newest record.
    fn booked(&self) -> Hash32 {
        let mut b = Vec::new();
        for root in [
            self.fresh.root(),
            self.done_fresh.root(),
            self.open.root(),
            self.proven.root(),
        ] {
            root.encode(&mut b);
        }
        Hash32(tagged_hash("vote-booked", &[&b]))
    }

    /// Books a planned record once its block is final. The block has
    /// [`Closing::id`]; whoever did not plan it himself compares that.
    pub fn apply(&mut self, closing: Closing) -> Result<Record, CloseError> {
        let e = self.newest.saturating_add(1);
        if closing.previous != self.id || closing.booked != self.booked() || closing.number != e {
            return Err(CloseError::Stale);
        }
        let (marks, undo, closed) = self.next_marks(&closing.changes.marks);
        if marks.id() != closing.marks_root {
            return Err(CloseError::Marks);
        }
        let (id, rest) = (closing.id(), closing.rest());
        self.commit(closing.changes);
        for (id, bond) in closing.opened {
            let n = self.owing.entry(bond).or_default();
            *n = n.saturating_add(1);
            let (since, late) = (e, false);
            self.open.insert(id, Open { bond, since, late });
        }
        let mut late = Vec::new();
        for id in closing.late {
            if let Some(mut o) = self.open.get(&id).cloned() {
                late.push((id, o.bond));
                o.late = true;
                self.open.insert(id, o);
            }
        }
        let closed = closed.map(|root| (self.marks.era, root));
        self.eras.extend(closed.map(|(_, root)| root));
        let done = core::mem::take(&mut self.done_fresh);
        for (id, _) in done.iter() {
            self.done.insert(*id, e);
        }
        self.fresh = Map::default();
        self.earlier.insert(self.newest, self.marks.clone());
        self.marks = marks;
        self.rests.insert(e, rest);
        self.quarrels = closing.quarrels;
        self.used_keys.extend(closing.new_keys);
        self.lists.insert(counts_from(e), closing.list);
        self.rules.insert(counts_from(e), closing.rules);
        if self.bars(e) != Some(&closing.bars.0) {
            self.bars.insert(e, closing.bars);
        }
        let changed = undo.iter().map(|(n, _)| *n);
        let marks = changed
            .filter_map(|n| Some((n, self.current(&n)?)))
            .collect();
        let record = Record {
            number: e,
            time: closing.time,
            previous: self.id,
            marks,
            spent: done.iter().map(|(id, _)| *id).collect(),
            freed: closing.freed.into_iter().collect(),
            broken: closing.broken.iter().map(|Two(a, b)| (*a, *b)).collect(),
            late,
            closed,
        };
        self.undo.insert(e, undo);
        self.done_at.insert(e, done);
        self.newest = e;
        self.time = closing.time;
        self.id = id;
        self.forget();
        Ok(record)
    }

    /// Checks the reports and gives their weighted middle time (S4).
    fn report_time(
        &self,
        e: Epoch,
        list: &MemberList,
        reports: &[Report],
    ) -> Result<u64, CloseError> {
        let mut members = BTreeSet::new();
        let mut times = Vec::new();
        for r in reports {
            let v = r.vote.vote();
            let weight = u128::from(list.weight(&v.member));
            if !v.report || v.epoch != e || weight == 0 || !members.insert(v.member) {
                return Err(CloseError::Report(v.member));
            }
            times.push((v.time, weight));
        }
        let all = list.weigh(&members);
        if !list.is_quorum(all) {
            return Err(CloseError::NoQuorum);
        }
        times.sort_unstable();
        let mut sum = 0u128;
        for (t, w) in times {
            sum = sum.saturating_add(w);
            if sum.saturating_mul(2) >= all {
                return Ok(t.max(self.time));
            }
        }
        Err(CloseError::NoQuorum)
    }

    /// Section 6. `h` is the first record that shows the quarrel as it
    /// is; the week is counted from the time in record `h+2`.
    fn run_weeks(
        &self,
        d: &mut Draft<'_>,
        e: Epoch,
        time: u64,
        bars: &Bars,
    ) -> (BTreeMap<Hash32, Quarrel>, BTreeSet<NoteKey>) {
        let mut next = BTreeMap::new();
        let mut freed = BTreeSet::new();
        for (name, notes) in d.quarrels(e, bars) {
            let mut q = self.quarrels.get(&name).cloned().unwrap_or(Quarrel {
                first: e,
                start: None,
                notes: notes.iter().map(|(n, _)| *n).collect(),
            });
            if q.start.is_none() && e.saturating_sub(q.first) >= 2 {
                q.start = Some((e, time));
            }
            let over = q.start.is_some_and(|(record, at)| {
                e.saturating_sub(record) >= self.times.week_records
                    && time.saturating_sub(at) >= self.times.week_ms
            });
            // A version that cannot grow stays held; 2^32 weeks.
            if !over || notes.iter().any(|(_, m)| m.version == Version::MAX) {
                next.insert(name, q);
                continue;
            }
            for (n, m) in notes {
                let version = m.version.saturating_add(1);
                let state = State::Nothing;
                d.new.marks.insert(n, Mark { version, state });
                freed.insert(n);
            }
        }
        (next, freed)
    }

    /// Changes for the next record.
    fn commit(&mut self, changes: Changes) {
        let number = self.newest.saturating_add(1);
        let Changes {
            marks,
            waiting,
            done,
        } = changes;
        self.waiting.extend(waiting);
        let mut losing: BTreeSet<PaymentId> = BTreeSet::new();
        for (note, mark) in marks {
            let before = self.current(&note);
            if before.as_ref() == Some(&mark) {
                continue;
            }
            if let Some(State::Held(set)) = before.map(|m| m.state) {
                losing.extend(set);
            }
            if matches!(mark.state, State::Held(_)) {
                self.held.entry(note).or_insert(number);
            } else {
                self.held.remove(&note);
            }
            self.fresh.insert(note, mark);
        }
        for id in losing {
            let still = self.waiting.get(&id).is_some_and(|slip| {
                slip.0.payment().spends.iter().any(|s| {
                    let holds = |m: Mark| {
                        m.version == s.version
                            && matches!(&m.state, State::Held(set) if set.contains(&id))
                    };
                    self.current(&s.note).is_some_and(holds)
                })
            });
            if !still {
                self.waiting.remove(&id);
                // Struck or freed: nobody owes a proof of it.
                if !done.contains(&id) && !self.is_spent_by(&id) {
                    self.close_open(&id);
                }
            }
        }
        for id in done {
            self.done_fresh.insert(id, number);
        }
    }

    /// S5 for the records themselves: views nobody can still ask for.
    fn forget(&mut self) {
        // A held note can still get a count of the epoch in which it was
        // first held, and that needs the lists and marks of two epochs
        // before.
        let held = self.held.values().min().copied().unwrap_or(self.newest);
        let oldest = held.min(self.floor()).saturating_sub(2);
        self.undo.retain(|e, _| *e > oldest);
        self.lists.retain(|e, _| *e >= oldest);
        self.rules.retain(|e, _| *e >= oldest);
        let bars = self.bars.range(..=oldest).next_back().map(|(e, _)| *e);
        self.bars.retain(|e, _| bars.is_none_or(|b| *e >= b));
        let shown = self.newest.saturating_sub(2);
        self.earlier.retain(|e, _| *e >= shown);
        self.rests.retain(|e, _| *e >= shown);
        let early = self.newest.saturating_sub(self.times.max_life_epochs);
        let old: Vec<PaymentId> = self
            .proven
            .iter()
            .filter(|(_, at)| **at < early)
            .map(|(id, _)| *id)
            .collect();
        for id in old {
            self.proven.remove(&id);
        }
        // A child names a parent that was not booked when it was signed,
        // at most one life before it is first held; and it can still be
        // booked as long as it is held.
        let life = self.times.max_life_epochs;
        let parents = self
            .newest
            .saturating_sub(life)
            .min(held)
            .saturating_sub(life)
            .saturating_sub(4);
        let old: Vec<Epoch> = self.done_at.range(..parents).map(|(e, _)| *e).collect();
        for e in old {
            for (id, _) in self.done_at.remove(&e).unwrap_or_default().iter() {
                self.done.remove(id);
            }
        }
    }
}

/// A report that names two rivals breaks M1. Without this check one
/// crook could hold a note for any number of payments.
fn one_payment_per_note(
    r: &Report,
    good: &BTreeMap<PaymentId, Arc<Slip>>,
) -> Result<(), CloseError> {
    let mut spent: BTreeMap<Spend, PaymentId> = BTreeMap::new();
    for (id, slip) in r.echoed().filter_map(|id| Some((id, good.get(id)?))) {
        for s in &slip.payment().spends {
            if let Some(first) = spent.insert(*s, *id) {
                return Err(CloseError::Rivals {
                    member: r.member(),
                    first,
                    second: *id,
                });
            }
        }
    }
    Ok(())
}

impl Records {
    fn encode_small(&self, out: &mut Vec<u8>) {
        self.genesis.encode(out);
        self.times.encode(out);
        self.newest.encode(out);
        self.time.encode(out);
        self.id.encode(out);
        codec::put_map(out, &self.lists);
        codec::put_map(out, &self.rules);
        codec::put_map(out, &self.bars);
        codec::put_map(out, &self.rests);
        codec::put_map(out, &self.held);
        codec::put_map(out, &self.waiting);
        codec::put_map(out, &self.quarrels);
        codec::put_set(out, &self.used_keys);
        put_list(out, &self.eras);
    }
}
/// The same content; [`Records::prove`] may reach less far back.
impl PartialEq for Records {
    fn eq(&self, other: &Self) -> bool {
        self.root() == other.root()
    }
}
impl Eq for Records {}
/// A snapshot. It is read back as it was written; whoever takes one from
/// somebody else compares [`Records::root`] with the block.
impl Encode for Records {
    fn encode(&self, out: &mut Vec<u8>) {
        self.encode_small(out);
        self.marks.encode(out);
        self.fresh.encode(out);
        codec::put_map(out, &self.undo);
        codec::put_map(out, &self.done_at);
        self.done_fresh.encode(out);
        self.open.encode(out);
        self.proven.encode(out);
    }
}
impl Decode for Records {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let mut new = Self {
            genesis: Decode::decode(r)?,
            times: Decode::decode(r)?,
            newest: r.u64()?,
            time: r.u64()?,
            id: Decode::decode(r)?,
            lists: codec::map(r)?,
            rules: codec::map(r)?,
            bars: codec::map(r)?,
            rests: codec::map(r)?,
            held: codec::map(r)?,
            waiting: codec::map(r)?,
            quarrels: codec::map(r)?,
            used_keys: codec::set(r)?,
            eras: r.list(usize::MAX, "eras")?,
            marks: Decode::decode(r)?,
            fresh: Decode::decode(r)?,
            undo: codec::map(r)?,
            done_at: codec::map(r)?,
            done_fresh: Decode::decode(r)?,
            open: Decode::decode(r)?,
            proven: Decode::decode(r)?,
            owing: BTreeMap::new(),
            earlier: BTreeMap::new(),
            done: Map::default(),
        };
        for (e, all) in &new.done_at {
            for (id, _) in all.iter() {
                new.done.insert(*id, *e);
            }
        }
        for (_, o) in new.open.iter() {
            let n = new.owing.entry(o.bond).or_default();
            *n = n.saturating_add(1);
        }
        Ok(new)
    }
}
