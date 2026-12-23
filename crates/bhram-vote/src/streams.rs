//! The packets of one epoch, by packer.

use crate::records::Report;
use crate::tree::Tree;
use crate::types::{Epoch, PaymentId};
use crate::vote::{stream_root, Cover, Head, Packet, TrueVote, MAX_PACKET, MAX_PACKETS};
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};
use bhram_core::OwnerCommit;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StreamError {
    Epoch,
    /// Packets of this stream are missing from number `have` on.
    Missing { packer: OwnerCommit, have: u32 },
    /// Not the packets of the stream we know: the packer made two
    /// streams. The first one stays.
    Fork { packer: OwnerCommit },
    /// Empty, too long, or a payment twice in one stream.
    Shape { packer: OwnerCommit },
}

#[derive(Clone, Debug, Default)]
struct Stream {
    packets: Vec<Arc<Packet>>,
    tree: Tree,
    /// Packet and place of each payment.
    at: BTreeMap<PaymentId, (usize, usize)>,
}
impl Stream {
    fn push(&mut self, packet: Arc<Packet>) -> bool {
        let number = self.packets.len();
        let fits = number < MAX_PACKETS
            && usize::try_from(packet.number).is_ok_and(|n| n == number)
            && !packet.ids.is_empty()
            && packet.ids.len() <= MAX_PACKET;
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
            }
        }
        self.tree.truncate(count);
    }
}

#[derive(Clone, Debug)]
pub struct Streams {
    epoch: Epoch,
    streams: BTreeMap<OwnerCommit, Stream>,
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
    /// Packets known of a stream, also for whoever asks for missing ones.
    pub fn packets(&self, packer: &OwnerCommit) -> &[Arc<Packet>] {
        self.streams.get(packer).map_or(&[], |s| &s.packets)
    }
    fn len(&self, packer: &OwnerCommit) -> usize {
        self.packets(packer).len()
    }
    /// The next packet of a stream that needs no proof: our own, or one
    /// from our own log.
    pub(crate) fn push(&mut self, packet: Arc<Packet>) -> bool {
        packet.epoch == self.epoch
            && self
                .streams
                .entry(packet.packer)
                .or_default()
                .push(packet)
    }
    /// Takes the next packets of `by`'s own stream. His vote names the
    /// root of the stream, so it is the signature of the packets. All or
    /// nothing. Packets known already are passed over. Returns the new
    /// ones. The caller has looked whether `by` has a seat.
    pub fn extend(
        &mut self,
        by: &TrueVote,
        packets: &[Arc<Packet>],
    ) -> Result<Vec<Arc<Packet>>, StreamError> {
        let packer = by.vote().member;
        if by.vote().epoch != self.epoch {
            return Err(StreamError::Epoch);
        }
        let Some(head) = by.head(&packer) else {
            return Ok(Vec::new());
        };
        let count = usize::try_from(head.count).unwrap_or(usize::MAX);
        let known = self.len(&packer);
        let mut new = Vec::new();
        if known < count {
            let stream = self.streams.entry(packer).or_default();
            for p in packets {
                let at = usize::try_from(p.number).unwrap_or(usize::MAX);
                if at < stream.packets.len() || at >= count {
                    continue;
                }
                if at > stream.packets.len() {
                    break;
                }
                if p.packer != packer || p.epoch != self.epoch || !stream.push(p.clone()) {
                    stream.truncate(known);
                    return Err(StreamError::Shape { packer });
                }
                new.push(p.clone());
            }
            let have = stream.packets.len();
            if have < count {
                stream.truncate(known);
                return Err(StreamError::Missing {
                    packer,
                    have: u32::try_from(known).unwrap_or(u32::MAX),
                });
            }
        }
        if self.root(&packer, count) != Some(head.root) {
            if let Some(stream) = self.streams.get_mut(&packer) {
                stream.truncate(known);
            }
            return Err(StreamError::Fork { packer });
        }
        Ok(new)
    }
    fn root(&self, packer: &OwnerCommit, count: usize) -> Option<bhram_core::Hash32> {
        stream_root(&self.streams.get(packer)?.tree, count)
    }
    pub(crate) fn head(&self, packer: &OwnerCommit, count: usize) -> Option<Head> {
        Some(Head {
            packer: *packer,
            count: u32::try_from(count).ok()?,
            root: self.root(packer, count)?,
        })
    }
    /// Packets this head stands for, if it is of the stream we know.
    pub(crate) fn matches(&self, head: &Head) -> Result<usize, StreamError> {
        let packer = head.packer;
        let count = usize::try_from(head.count).unwrap_or(usize::MAX);
        let have = self.len(&packer);
        if have < count {
            return Err(StreamError::Missing {
                packer,
                have: u32::try_from(have).unwrap_or(u32::MAX),
            });
        }
        if self.root(&packer, count) == Some(head.root) {
            Ok(count)
        } else {
            Err(StreamError::Fork { packer })
        }
    }
    /// The payments a report echoes. Every node that takes the block
    /// does this for itself.
    pub fn resolve(&self, vote: Arc<TrueVote>) -> Result<Report, StreamError> {
        if vote.vote().epoch != self.epoch {
            return Err(StreamError::Epoch);
        }
        let mut echoed = alloc::collections::BTreeSet::new();
        for head in vote.heads() {
            let count = self.matches(head)?;
            for p in self.packets(&head.packer).iter().take(count) {
                echoed.extend(p.ids.iter().filter(|id| !vote.excepts(id)));
            }
        }
        Ok(Report { vote, echoed })
    }
    fn place(&self, vote: &TrueVote, id: &PaymentId) -> Option<(&Stream, &Arc<Packet>, usize)> {
        if vote.excepts(id) || vote.vote().epoch != self.epoch {
            return None;
        }
        vote.heads().iter().find_map(|h| {
            let s = self.streams.get(&h.packer)?;
            let (number, index) = *s.at.get(id)?;
            if number >= usize::try_from(h.count).ok()? || self.matches(h).is_err() {
                return None;
            }
            Some((s, s.packets.get(number)?, index))
        })
    }
    /// Does the vote echo this payment?
    pub fn covers(&self, vote: &TrueVote, id: &PaymentId) -> bool {
        self.place(vote, id).is_some()
    }
    /// The proof of that for somebody else.
    pub fn cover(&self, vote: &TrueVote, id: &PaymentId) -> Option<Cover> {
        let (stream, packet, index) = self.place(vote, id)?;
        Cover::build(vote, &stream.tree, packet, index)
    }
}
