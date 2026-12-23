//! The packets of one epoch, by packer.
//!
//! A crooked packer can make two streams and send each to half of the
//! members. Their votes then name different roots for him, and a report
//! that nobody else can read would stop the record. So a second stream
//! is kept as well, for the voter who named it: one per voter, so that
//! crooks fill only their own share.

use crate::records::Report;
use crate::tree::Tree;
use crate::types::{Epoch, PaymentId};
use crate::vote::{
    stream_path, stream_root, Fork, Head, Opening, Packet, TrueVote, MAX_PACKET, MAX_PACKETS,
    MAX_STREAM,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::{Hash32, OwnerCommit};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StreamError {
    Epoch,
    /// Get the packets of this stream from number `have` on, from the
    /// packer or from the voter, and try again with them.
    Missing {
        packer: OwnerCommit,
        have: u32,
    },
    /// This voter named another stream of this packer before. No honest
    /// member does that.
    Fork {
        packer: OwnerCommit,
    },
    /// S7: he has no room for more. Not a fault of the vote.
    NoRoom {
        packer: OwnerCommit,
    },
    /// Empty, too long, or a payment twice in one stream.
    Shape {
        packer: OwnerCommit,
    },
}

#[derive(Clone, Debug, Default)]
struct Stream {
    packets: Vec<Arc<Packet>>,
    tree: Tree,
    /// Packet and place of each payment.
    at: BTreeMap<PaymentId, (usize, usize)>,
    /// Those of them for which no valid slip has come.
    bare: BTreeSet<PaymentId>,
}
impl Stream {
    fn push(&mut self, packet: Arc<Packet>) -> bool {
        let number = self.packets.len();
        let fits = wide(packet.number) == number
            && wide(packet.first) == self.at.len()
            && number < MAX_PACKETS
            && !packet.ids.is_empty()
            && packet.ids.len() <= MAX_PACKET
            && self.at.len().saturating_add(packet.ids.len()) <= MAX_STREAM;
        if !fits {
            return false;
        }
        for (i, id) in packet.ids.iter().enumerate() {
            if self.at.contains_key(id) {
                for old in packet.ids.iter().take(i) {
                    self.at.remove(old);
                }
                return false;
            }
            self.at.insert(*id, (number, i));
        }
        self.tree.push(&packet.leaf());
        self.packets.push(packet);
        true
    }
    fn truncate(&mut self, count: usize) {
        for p in self.packets.drain(count.min(self.packets.len())..) {
            for id in &p.ids {
                self.at.remove(id);
                self.bare.remove(id);
            }
        }
        self.tree.truncate(count);
    }
    fn is(&self, head: &Head) -> bool {
        stream_root(&self.tree, wide(head.count)) == Some(head.root)
    }
}

/// The payment at this place.
pub(crate) fn payment_at(packets: &[Arc<Packet>], place: u32) -> Option<&PaymentId> {
    let after = packets.partition_point(|p| p.first <= place);
    let packet = packets.get(after.checked_sub(1)?)?;
    packet.ids.get(wide(place.checked_sub(packet.first)?))
}
fn wide(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}
fn narrow(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[derive(Clone, Debug)]
pub struct Streams {
    epoch: Epoch,
    /// By packer, then by whose votes may make it longer: the packer
    /// himself, or a voter who named another stream of his.
    streams: BTreeMap<OwnerCommit, BTreeMap<OwnerCommit, Stream>>,
}

impl Streams {
    pub fn new(epoch: Epoch) -> Self {
        Self {
            epoch,
            streams: BTreeMap::new(),
        }
    }
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }
    pub fn packers(&self) -> impl Iterator<Item = &OwnerCommit> {
        self.streams.keys()
    }
    fn stream(&self, packer: &OwnerCommit, by: &OwnerCommit) -> Option<&Stream> {
        self.streams.get(packer)?.get(by)
    }
    /// The stream a head stands for.
    fn find(&self, head: &Head) -> Option<&Stream> {
        let all = self.streams.get(&head.packer)?;
        // Nearly always the packer's own.
        all.get(&head.packer)
            .filter(|s| s.is(head))
            .or_else(|| all.values().find(|s| s.is(head)))
    }
    /// A packer's stream as he signed it, for whoever asks for packets.
    pub fn packets(&self, packer: &OwnerCommit) -> &[Arc<Packet>] {
        self.stream(packer, packer).map_or(&[], |s| &s.packets)
    }
    /// The packets a head stands for, also those of a second stream.
    pub fn packets_of(&self, head: &Head) -> Option<&[Arc<Packet>]> {
        self.find(head)?.packets.get(..wide(head.count))
    }
    fn of(&mut self, packer: OwnerCommit, by: OwnerCommit) -> &mut Stream {
        self.streams
            .entry(packer)
            .or_default()
            .entry(by)
            .or_default()
    }
    /// The next packet of a stream that needs no proof: our own, or one
    /// from our own log.
    pub(crate) fn push(&mut self, packet: Arc<Packet>) -> bool {
        packet.epoch == self.epoch && self.of(packet.packer, packet.packer).push(packet)
    }

    /// Makes sure that the stream of `head`, a head of `vote`, is known;
    /// `packets` may bring what is missing. The vote names the root, so
    /// it stands in for a signature of the packets. All or nothing.
    /// Returns the packets that are new. The caller has looked whether
    /// voter and packer have a seat. `room`: how many payments the stream
    /// may have for which `has` says no.
    pub fn learn(
        &mut self,
        vote: &TrueVote,
        head: &Head,
        packets: &[Arc<Packet>],
        room: usize,
        has: impl Fn(&Packet, usize, &PaymentId) -> bool,
    ) -> Result<Vec<Arc<Packet>>, StreamError> {
        let (packer, by) = (head.packer, vote.vote().member);
        if vote.vote().epoch != self.epoch {
            return Err(StreamError::Epoch);
        }
        if self.find(head).is_some() {
            return Ok(Vec::new());
        }
        let count = wide(head.count);
        let own = self.stream(&packer, &by).map(|s| s.packets.len());
        if own.is_some_and(|n| n >= count) {
            return Err(StreamError::Fork { packer });
        }
        let mut given: Vec<&Arc<Packet>> = packets
            .iter()
            .filter(|p| p.packer == packer && wide(p.number) < count)
            .collect();
        given.sort_by_key(|p| p.number);
        let Some(first) = given.first().map(|p| wide(p.number)) else {
            let have = own.unwrap_or_else(|| self.packets(&packer).len().min(count));
            return Err(StreamError::Missing {
                packer,
                have: narrow(have),
            });
        };
        // A voter's own stream starts as a copy of what the packer sent
        // us, up to where the given packets begin.
        let base: Vec<Arc<Packet>> = if own.is_some() || by == packer {
            Vec::new()
        } else {
            self.packets(&packer).iter().take(first).cloned().collect()
        };
        let epoch = self.epoch;
        let stream = self.of(packer, by);
        let known = stream.packets.len();
        let mut new = Vec::new();
        let mut bad = false;
        let mut bare: BTreeSet<PaymentId> = BTreeSet::new();
        let bare_in = |p: &Packet| -> Vec<PaymentId> {
            let ids = p.ids.iter().enumerate();
            ids.filter(|(i, id)| !has(p, *i, id))
                .map(|(_, id)| *id)
                .collect()
        };
        for p in base {
            bare.extend(bare_in(&p));
            bad |= !stream.push(p);
        }
        for p in given {
            let at = wide(p.number);
            if bad || at < stream.packets.len() {
                continue;
            }
            if at > stream.packets.len() {
                break;
            }
            bad = p.epoch != epoch || !stream.push(p.clone());
            bare.extend(bare_in(p));
            new.push(p.clone());
        }
        let full = stream.bare.len().saturating_add(bare.len()) > room;
        let have = stream.packets.len();
        if !bad && !full && have == count && stream.is(head) {
            stream.bare.append(&mut bare);
            return Ok(new);
        }
        stream.truncate(known);
        if known == 0 {
            if let Some(all) = self.streams.get_mut(&packer) {
                all.remove(&by);
                if all.is_empty() {
                    self.streams.remove(&packer);
                }
            }
        }
        Err(if bad {
            StreamError::Shape { packer }
        } else if have < count {
            let have = narrow(have);
            StreamError::Missing { packer, have }
        } else if full {
            StreamError::NoRoom { packer }
        } else if known > 0 || first == 0 {
            StreamError::Fork { packer }
        } else {
            // Our copy of the beginning is not his.
            StreamError::Missing { packer, have: 0 }
        })
    }
    /// The slip has come (S7.5): for a member one that he echoes or keeps.
    pub(crate) fn delivered(&mut self, id: &PaymentId) {
        for s in self.streams.values_mut().flat_map(BTreeMap::values_mut) {
            s.bare.remove(id);
        }
    }
    /// Ids of a packer's stream without a slip.
    pub(crate) fn bare(&self, packer: &OwnerCommit) -> usize {
        self.stream(packer, packer).map_or(0, |s| s.bare.len())
    }
    /// Is it in the packer's own stream?
    pub(crate) fn is_in(&self, packer: &OwnerCommit, id: &PaymentId) -> bool {
        self.stream(packer, packer)
            .is_some_and(|s| s.at.contains_key(id))
    }
    pub(crate) fn head(&self, packer: &OwnerCommit, count: usize, open: Hash32) -> Option<Head> {
        Some(Head {
            open,
            packer: *packer,
            count: u32::try_from(count).ok()?,
            root: stream_root(&self.stream(packer, packer)?.tree, count)?,
        })
    }
    /// Is `old` the beginning of `new`?
    pub(crate) fn goes_on(&self, old: &Head, new: &Head) -> bool {
        old.count <= new.count && self.find(new).is_some_and(|s| s.is(old))
    }
    /// Payment ids in memory, those of second streams included.
    pub fn held(&self) -> usize {
        let all = self.streams.values().flat_map(BTreeMap::values);
        all.fold(0usize, |n, s| n.saturating_add(s.at.len()))
    }
    /// The payments a report echoes. Every node that votes for the block
    /// does this for itself.
    pub fn resolve(&self, vote: Arc<TrueVote>) -> Result<Report, StreamError> {
        if vote.vote().epoch != self.epoch {
            return Err(StreamError::Epoch);
        }
        let mut echoed: BTreeMap<PaymentId, (u32, OwnerCommit)> = BTreeMap::new();
        for head in vote.heads() {
            let packets = self.packets_of(head).ok_or(StreamError::Missing {
                packer: head.packer,
                have: 0,
            })?;
            for p in packets {
                let ids = p.ids.iter().enumerate();
                for (i, id) in ids.filter(|(i, _)| vote.echoes(p, *i)) {
                    // S7.1: the lowest place, then the lowest key.
                    let here = (p.place(i).unwrap_or(u32::MAX), head.packer);
                    let first = echoed.entry(*id).or_insert(here);
                    *first = here.min(*first);
                }
            }
        }
        Ok(Report { vote, echoed })
    }
    fn place(&self, vote: &TrueVote, id: &PaymentId) -> Option<(&Stream, &Arc<Packet>, usize)> {
        if vote.vote().epoch != self.epoch {
            return None;
        }
        vote.heads().iter().find_map(|h| {
            let any = self.streams.get(&h.packer)?;
            if !any.values().any(|s| s.at.contains_key(id)) {
                return None;
            }
            let s = self.find(h)?;
            let (number, index) = *s.at.get(id)?;
            let packet = s.packets.get(number)?;
            if number >= wide(h.count) || !vote.echoes(packet, index) {
                return None;
            }
            Some((s, packet, index))
        })
    }
    /// Does the vote echo this payment?
    pub fn covers(&self, vote: &TrueVote, id: &PaymentId) -> bool {
        self.place(vote, id).is_some()
    }
    /// The proof of that for somebody else.
    pub fn open(&self, vote: &TrueVote, id: &PaymentId) -> Option<Opening> {
        let (stream, packet, index) = self.place(vote, id)?;
        Opening::build(vote, &stream.tree, packet, index)
    }
    /// G3: a payment that `vote` echoes and `report` does not, at the
    /// place where the vote has it.
    pub(crate) fn left_out(
        &self,
        vote: &TrueVote,
        report: &TrueVote,
    ) -> Option<(PaymentId, Opening, Option<Fork>)> {
        for head in vote.heads() {
            let (Some(stream), Some(packets)) = (self.find(head), self.packets_of(head)) else {
                continue;
            };
            let theirs = report.head(&head.packer);
            for (n, p) in packets.iter().enumerate() {
                let short = theirs.is_none_or(|h| wide(h.count) <= n);
                let fork = theirs.filter(|_| !short).and_then(|h| {
                    let s = self.find(h)?;
                    let q = s.packets.get(n).filter(|q| *q != p)?;
                    Some(Fork {
                        leaf: Hash32(q.leaf()),
                        path: stream_path(&s.tree, wide(h.count), n)?,
                    })
                });
                let missing = |i: &usize| {
                    vote.echoes(p, *i) && (short || fork.is_some() || !report.echoes(p, *i))
                };
                if let Some(index) = (0..p.ids.len()).find(missing) {
                    let echo = Opening::build(vote, &stream.tree, p, index)?;
                    return Some((*p.ids.get(index)?, echo, fork));
                }
            }
        }
        None
    }
}
