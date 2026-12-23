//! Adds up votes: for the payee, for whoever makes the record, and for
//! a member who builds on a payment (M5). No member needs it to vote.

use crate::count::{Count, Counted, Evidence};
use crate::records::{Records, Refusal, Rule};
use crate::streams::{payment_at, Cache, Got, Reading, Shelf, StreamError, Streams};
use crate::types::{Epoch, PaymentId, Slip, Spend};
use crate::vote::{Cover, Head, Opening, TrueVote};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::OwnerCommit;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AddError {
    /// An epoch that is long closed or not open yet.
    Epoch,
    NotMember,
    /// Older than the vote we have, or after his report.
    Stale,
    /// [`StreamError::Missing`]: get the packets, from the packer or from
    /// this voter, and add the vote again together with them.
    Stream(StreamError),
    /// It takes back an echo that `before` made. No honest member does
    /// that; see [`Counter::evidence`].
    Backwards {
        before: Arc<TrueVote>,
    },
}

#[derive(Clone, Debug)]
struct Voter {
    vote: Arc<TrueVote>,
    index: usize,
    /// Weight in `L_e` and `L_{e-1}`.
    weight: (u128, u128),
}
/// Who echoed one payment: a bit per voter, and the weights.
#[derive(Clone, Debug, Default)]
struct Echoes {
    bits: Vec<u64>,
    weight: (u128, u128),
}
fn bit(index: usize) -> (usize, u64) {
    (
        index / 64,
        1u64.checked_shl((index % 64) as u32).unwrap_or(0),
    )
}
impl Echoes {
    fn has(&self, index: usize) -> bool {
        let (at, mask) = bit(index);
        self.bits.get(at).is_some_and(|w| w & mask != 0)
    }
    fn set(&mut self, v: &Voter) -> bool {
        if self.has(v.index) {
            return false;
        }
        let (at, mask) = bit(v.index);
        if self.bits.len() <= at {
            self.bits.resize(at.saturating_add(1), 0);
        }
        if let Some(w) = self.bits.get_mut(at) {
            *w |= mask;
        }
        self.weight.0 = self.weight.0.saturating_add(v.weight.0);
        self.weight.1 = self.weight.1.saturating_add(v.weight.1);
        true
    }
}

#[derive(Clone, Debug)]
struct Page {
    streams: Streams,
    voters: BTreeMap<OwnerCommit, Voter>,
    echoes: BTreeMap<PaymentId, Echoes>,
}

#[derive(Clone, Debug, Default)]
pub struct Counter {
    pages: BTreeMap<Epoch, Page>,
}

impl Counter {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn streams(&self, epoch: Epoch) -> Option<&Streams> {
        self.pages.get(&epoch).map(|p| &p.streams)
    }
    /// The newest vote of a member. For the record: his report.
    pub fn vote_of(&self, epoch: Epoch, member: &OwnerCommit) -> Option<&Arc<TrueVote>> {
        Some(&self.pages.get(&epoch)?.voters.get(member)?.vote)
    }
    pub fn reports(&self, epoch: Epoch) -> impl Iterator<Item = &Arc<TrueVote>> {
        self.pages
            .get(&epoch)
            .into_iter()
            .flat_map(|p| p.voters.values())
            .map(|v| &v.vote)
            .filter(|v| v.vote().report)
    }

    /// Adds a vote. `has_slip`: does the node have a valid slip of this
    /// payment? It should say yes for a few slips of one note only, since
    /// more of them cost their maker nothing. Tell the ones that come later
    /// with [`Counter::delivered`]. Afterwards put `got.packets` of streams
    /// that are [`Streams::is_second`] for this voter on the shelf.
    ///
    /// Returns the payments that now have a quorum of `L_e` and did not
    /// have one before. An error changes nothing that matters: get what it
    /// names, from the voter, and add the vote again. **Never count a vote
    /// or a report without one of its streams:** what is final in that
    /// stream would be forgotten.
    pub fn add(
        &mut self,
        records: &Records,
        vote: Arc<TrueVote>,
        got: Got<'_>,
        has_slip: impl Fn(&PaymentId) -> bool,
    ) -> Result<Vec<PaymentId>, AddError> {
        let v = vote.vote();
        let (epoch, member) = (v.epoch, v.member);
        // Only epochs that can be open or about to be closed: nobody can
        // fill the memory with others.
        if epoch < records.newest() || epoch > records.newest().saturating_add(2) {
            return Err(AddError::Epoch);
        }
        let list = records.list(epoch).ok_or(AddError::Epoch)?;
        if !records.may_vote(epoch, &member) {
            return Err(AddError::NotMember);
        }
        let page = self.pages.entry(epoch).or_insert_with(|| Page {
            streams: Streams::new(epoch),
            voters: BTreeMap::new(),
            echoes: BTreeMap::new(),
        });
        let before = page.voters.get(&member).cloned();
        if let Some(b) = &before {
            if b.vote.vote().report || v.time < b.vote.vote().time {
                return Err(AddError::Stale);
            }
        }
        // A packer without a seat: nobody honest covers his stream.
        let strangers = |h: &Head| !records.may_vote(epoch, &h.packer);
        if vote.heads().iter().any(strangers) {
            return Err(AddError::NotMember);
        }
        let old = before.as_ref().map(|b| &*b.vote);
        let mut read: BTreeMap<OwnerCommit, Reading> = BTreeMap::new();
        for h in vote.heads() {
            let r = page.streams.learn(&vote, h, old, &got, &has_slip);
            if let Some(r) = r.map_err(AddError::Stream)? {
                read.insert(h.packer, r);
            }
        }

        let mut new: Vec<PaymentId> = Vec::new();
        if let Some(b) = &before {
            let goes_on = b.vote.heads().iter().all(|old| {
                vote.head(&old.packer)
                    .is_some_and(|h| match read.get(&old.packer) {
                        Some(r) => r.goes_on,
                        None => page.streams.goes_on(old, h),
                    })
            });
            // Below his old heads a bit may only go from 1 to 0.
            let mut takes_back = false;
            let first = |h: &&Head| goes_on && !read.contains_key(&h.packer);
            for old in b.vote.heads().iter().filter(first) {
                let bits = (b.vote.bits_of(&old.packer), vote.bits_of(&old.packer));
                let (Some(was), Some(is)) = bits else {
                    continue;
                };
                let packets = page.streams.packets_of(old).unwrap_or(&[]);
                for p in is.changed(was) {
                    let Some(id) = payment_at(packets, p) else {
                        break;
                    };
                    takes_back |= is.has(p);
                    // What he had not echoed and has now.
                    new.push(*id);
                }
            }
            if !goes_on || takes_back {
                return Err(AddError::Backwards {
                    before: b.vote.clone(),
                });
            }
        }
        for h in vote
            .heads()
            .iter()
            .filter(|h| !read.contains_key(&h.packer))
        {
            let old = before
                .as_ref()
                .and_then(|b| b.vote.head(&h.packer))
                .map_or(0, |h| usize::try_from(h.count).unwrap_or(usize::MAX));
            let packets = page.streams.packets_of(h).unwrap_or(&[]);
            for p in packets.iter().skip(old) {
                let ids = p.ids.iter().enumerate();
                let ids = ids.filter(|(i, _)| vote.echoes(p, *i));
                new.extend(ids.map(|(_, id)| *id));
            }
        }

        new.extend(read.into_values().flat_map(|r| r.echoed));

        let last = epoch.checked_sub(1).and_then(|e| records.list(e));
        let voter = Voter {
            index: before.map_or(page.voters.len(), |b| b.index),
            weight: (
                list.weight(&member).into(),
                last.map_or(0, |l| l.weight(&member)).into(),
            ),
            vote,
        };
        let mut full = Vec::new();
        for id in new {
            let e = page.echoes.entry(id).or_default();
            let had = list.is_quorum(e.weight.0);
            if e.set(&voter) && !had && list.is_quorum(e.weight.0) {
                full.push(id);
            }
        }
        page.voters.insert(member, voter);
        Ok(full)
    }

    /// A valid slip has come (S7.5).
    pub fn delivered(&mut self, id: &PaymentId) {
        for p in self.pages.values_mut() {
            p.streams.delivered(id);
        }
    }
    /// Weight of the echoes in `L_e` and in `L_{e-1}`.
    pub fn weights(&self, epoch: Epoch, id: &PaymentId) -> (u128, u128) {
        self.pages
            .get(&epoch)
            .and_then(|p| p.echoes.get(id))
            .map_or((0, 0), |e| e.weight)
    }
    /// P1 with the votes at hand, in the newest epoch that has enough.
    pub fn is_final(&self, records: &Records, slip: &Slip) -> Option<(Epoch, Rule)> {
        self.pages
            .keys()
            .rev()
            .find_map(|e| Some((*e, self.judge(records, slip, *e).ok()?)))
    }
    fn judge(&self, records: &Records, slip: &Slip, epoch: Epoch) -> Result<Rule, Refusal> {
        let (now, last) = self.weights(epoch, &slip.id());
        let list = records.list(epoch).ok_or(Refusal::NoEpoch)?;
        let before = epoch.checked_sub(1).and_then(|e| records.list(e));
        records.judge_weights(
            slip,
            epoch,
            list.is_quorum(now),
            before.is_some_and(|l| l.is_quorum(last)),
        )
    }
    /// The votes as a proof for others, for all these payments at once,
    /// heaviest votes first and no more than needed. It carries both
    /// quorums where they are there: it then stays good for somebody
    /// without the last record. `NoQuorum` although
    /// [`Counter::is_final`] says yes: some echoes stand in second streams.
    /// Wait a second, their members pack these payments themselves.
    pub fn count(
        &self,
        records: &Records,
        slips: &[Arc<Slip>],
        epoch: Epoch,
    ) -> Result<Count, Refusal> {
        let page = self.pages.get(&epoch).ok_or(Refusal::NoEpoch)?;
        let list = records.list(epoch).ok_or(Refusal::NoEpoch)?;
        let last = epoch.checked_sub(1).and_then(|e| records.list(e));
        let mut voters: Vec<&Voter> = page.voters.values().collect();
        voters.sort_by_key(|v| core::cmp::Reverse(v.weight.0.saturating_add(v.weight.1)));
        let mut votes = Vec::new();
        let mut cache = Cache::default();
        let mut number: BTreeMap<usize, u32> = BTreeMap::new();
        let mut payments = Vec::new();
        for slip in slips {
            self.judge(records, slip, epoch)?;
            let id = slip.id();
            let echoes = page.echoes.get(&id).ok_or(Refusal::NoQuorum)?;
            let both = last.filter(|l| l.is_quorum(echoes.weight.1));
            let (mut now, mut old) = (0u128, 0u128);
            let mut openings = Vec::new();
            for v in voters.iter().filter(|v| echoes.has(v.index)) {
                if list.is_quorum(now) && both.is_none_or(|l| l.is_quorum(old)) {
                    break;
                }
                let Some(o) = page.streams.open(&v.vote, &id, &mut cache) else {
                    continue;
                };
                now = now.saturating_add(v.weight.0);
                old = old.saturating_add(v.weight.1);
                let at = *number.entry(v.index).or_insert_with(|| {
                    votes.push(v.vote.signed().clone());
                    u32::try_from(votes.len().saturating_sub(1)).unwrap_or(u32::MAX)
                });
                openings.push((at, o));
            }
            if !list.is_quorum(now) {
                return Err(Refusal::NoQuorum);
            }
            openings.sort_by_key(|(at, _)| *at);
            payments.push(Counted {
                payment: id,
                openings,
            });
        }
        Ok(Count {
            epoch,
            votes,
            payments,
        })
    }

    /// The newest epoch from which more than a third of its list has
    /// voted, so that an honest member is in it. See
    /// [`crate::member::Member::turn`].
    pub fn front(&self, records: &Records) -> Epoch {
        let mut seen: BTreeSet<OwnerCommit> = BTreeSet::new();
        for (epoch, page) in self.pages.iter().rev() {
            seen.extend(page.voters.keys());
            let last = epoch.checked_sub(1).and_then(|e| records.list(e));
            let honest = [records.list(*epoch), last]
                .into_iter()
                .flatten()
                .any(|l| l.has_honest(l.weigh(&seen)));
            if honest {
                return *epoch;
            }
        }
        0
    }
    /// S6 for two votes of one member (or one vote twice): G1, G2 or G3.
    /// `slips` are the payments the node knows.
    pub fn evidence<'s>(
        &self,
        records: &Records,
        a: &TrueVote,
        b: &TrueVote,
        slips: impl IntoIterator<Item = &'s Arc<Slip>>,
        shelf: &Shelf<'_>,
    ) -> Option<Evidence> {
        let order = |v: &TrueVote| (v.vote().epoch, v.vote().report);
        let (a, b) = if order(a) <= order(b) { (a, b) } else { (b, a) };
        let (e, f) = (a.vote().epoch, b.vote().epoch);
        if a.vote().member != b.vote().member || f.saturating_sub(e) > 1 {
            return None;
        }
        let (old, new) = (self.streams(e)?, self.streams(f)?);
        if e == f && b.vote().report {
            if let Some((payment, echo, fork)) = old.left_out(a, b, shelf) {
                return Some(Evidence::LeftOut {
                    payment,
                    echo: Cover {
                        signed: a.signed().clone(),
                        opening: echo,
                    },
                    report: b.msg(),
                    fork,
                });
            }
        }
        let cover = |v: &TrueVote, opening: Opening| Cover {
            signed: v.signed().clone(),
            opening,
        };
        let mut notes: BTreeMap<Spend, Vec<&Arc<Slip>>> = BTreeMap::new();
        for s in slips {
            for n in &s.payment().spends {
                notes.entry(*n).or_default().push(s);
            }
        }
        for group in notes.values().filter(|g| g.len() > 1) {
            for x in group {
                let Some(first) = old.open_any(a, &x.id(), shelf) else {
                    continue;
                };
                for y in group.iter().filter(|y| y.id() != x.id()) {
                    if e != f && (!records.knows(e) || records.permits(e, y)) {
                        continue;
                    }
                    if let Some(second) = new.open_any(b, &y.id(), shelf) {
                        return Some(Evidence::Rivals {
                            first: (x.id(), cover(a, first)),
                            second: (y.id(), cover(b, second)),
                        });
                    }
                }
            }
        }
        None
    }
    /// S5: pages nobody votes on any more.
    pub fn forget(&mut self, records: &Records) {
        self.pages.retain(|e, _| *e >= records.newest());
    }
}
