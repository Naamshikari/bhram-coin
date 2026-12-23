//! Adds up votes: for the payee, for whoever makes the record, and for
//! a member who builds on a payment (M5). No member needs it to vote.

use crate::count::{Count, Evidence};
use crate::records::{Records, Refusal, Rule};
use crate::streams::{StreamError, Streams};
use crate::types::{Epoch, PaymentId, Slip, Spend};
use crate::vote::{Packet, TrueVote};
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
    /// Get the missing packets and add the vote again.
    Stream(StreamError),
    /// It takes back an echo that `before` made. No honest member does
    /// that. [`Counter::evidence`] tells whether it costs him his bond.
    Backwards { before: Arc<TrueVote> },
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
    (index / 64, 1u64.checked_shl((index % 64) as u32).unwrap_or(0))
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

    /// Adds a vote, and the new packets of the voter's own stream.
    /// Returns the payments that now have a quorum of `L_e` and did not
    /// have one before.
    pub fn add(
        &mut self,
        records: &Records,
        vote: Arc<TrueVote>,
        packets: &[Arc<Packet>],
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
        match page.streams.extend(&vote, packets) {
            Ok(_) | Err(StreamError::Fork { .. }) => {}
            Err(e) => return Err(AddError::Stream(e)),
        }
        let before = page.voters.get(&member).cloned();
        if let Some(b) = &before {
            if b.vote.vote().report || v.time < b.vote.vote().time {
                return Err(AddError::Stale);
            }
        }

        // How far he goes in the streams we know. A head of a fork is
        // worth nothing here, the rest of his vote counts.
        let mut new: Vec<PaymentId> = Vec::new();
        let mut behind = false;
        let old_count = |packer: &OwnerCommit| -> usize {
            before
                .as_ref()
                .and_then(|b| b.vote.head(packer))
                .and_then(|h| page.streams.matches(h).ok())
                .unwrap_or(0)
        };
        for h in vote.heads() {
            if !records.may_vote(epoch, &h.packer) {
                continue;
            }
            let count = match page.streams.matches(h) {
                Ok(n) => n,
                Err(StreamError::Fork { .. }) => 0,
                Err(e) => return Err(AddError::Stream(e)),
            };
            let old = old_count(&h.packer);
            behind |= count < old;
            let packets = page.streams.packets(&h.packer);
            for p in packets.iter().take(count).skip(old) {
                new.extend(p.ids.iter().filter(|id| !vote.excepts(id)));
            }
        }
        if let Some(b) = &before {
            behind |= b
                .vote
                .heads()
                .iter()
                .any(|h| vote.head(&h.packer).is_none());
            behind |= vote
                .exceptions()
                .iter()
                .any(|id| page.echoes.get(id).is_some_and(|e| e.has(b.index)));
            if behind {
                return Err(AddError::Backwards {
                    before: b.vote.clone(),
                });
            }
            // What was an exception and is one no more.
            new.extend(
                b.vote
                    .exceptions()
                    .iter()
                    .filter(|id| page.streams.covers(&vote, id)),
            );
        }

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
    /// The votes as a proof for others, heaviest first and no more than
    /// needed. For P4 it carries both quorums where they are there: it
    /// then stays good for somebody without the last record.
    pub fn count(&self, records: &Records, slip: &Slip, epoch: Epoch) -> Result<Count, Refusal> {
        self.judge(records, slip, epoch)?;
        let id = slip.id();
        let page = self.pages.get(&epoch).ok_or(Refusal::NoEpoch)?;
        let echoes = page.echoes.get(&id).ok_or(Refusal::NoQuorum)?;
        let list = records.list(epoch).ok_or(Refusal::NoEpoch)?;
        let last = epoch.checked_sub(1).and_then(|e| records.list(e));
        let both = last.filter(|l| l.is_quorum(echoes.weight.1));
        let mut voters: Vec<&Voter> = page
            .voters
            .values()
            .filter(|v| echoes.has(v.index))
            .collect();
        voters.sort_by_key(|v| core::cmp::Reverse(v.weight.0.saturating_add(v.weight.1)));
        let (mut now, mut old) = (0u128, 0u128);
        let mut covers = Vec::new();
        for v in voters {
            if list.is_quorum(now) && both.is_none_or(|l| l.is_quorum(old)) {
                break;
            }
            let Some(c) = page.streams.cover(&v.vote, &id) else {
                continue;
            };
            now = now.saturating_add(v.weight.0);
            old = old.saturating_add(v.weight.1);
            covers.push(c);
        }
        Ok(Count {
            payment: id,
            epoch,
            covers,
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
    /// S6: do two votes of one member (or one vote twice) echo rivals?
    /// `slips` are the payments the node knows.
    pub fn evidence<'s>(
        &self,
        a: &TrueVote,
        b: &TrueVote,
        slips: impl IntoIterator<Item = &'s Arc<Slip>>,
    ) -> Option<Evidence> {
        let page = self.pages.get(&a.vote().epoch)?;
        if a.vote().member != b.vote().member {
            return None;
        }
        let mut notes: BTreeMap<Spend, Vec<&Arc<Slip>>> = BTreeMap::new();
        for s in slips {
            for n in &s.payment().spends {
                notes.entry(*n).or_default().push(s);
            }
        }
        for group in notes.values().filter(|g| g.len() > 1) {
            for x in group {
                let Some(first) = page.streams.cover(a, &x.id()) else {
                    continue;
                };
                for y in group.iter().filter(|y| y.id() != x.id()) {
                    if let Some(second) = page.streams.cover(b, &y.id()) {
                        return Some(Evidence {
                            first: (x.id(), first),
                            second: (y.id(), second),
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
