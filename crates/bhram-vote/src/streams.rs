//! The packets of one epoch, by packer.
//!
//! A crooked packer can sign two streams and send each to half of the
//! members. Their votes then name different roots for him, and a report
//! that nobody else can read would stop the record. So a second stream
//! counts too, if the voter shows the packer's signature for it
//! ([`StreamProof`]). It is read once, up to its root, and only count and
//! root stay in memory: crooks cannot fill it. The node keeps the packets
//! on its [`Shelf`].

use crate::bits::Bits;
use crate::records::Report;
use crate::tree::Tree;
use crate::types::{Epoch, PaymentId};
use crate::vote::{
    stream_path, stream_root, Fork, Head, Opening, Packet, SignedHead, StreamProof, TrueVote,
    MAX_PACKET, MAX_PACKETS, MAX_STREAM, ROOM,
};
use alloc::{
    borrow::Cow,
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
    /// The packer signed another stream before, or this voter named
    /// another one. No honest member does that.
    Fork {
        packer: OwnerCommit,
    },
    /// This is not the stream we have, and nobody has shown the packer's
    /// signature for it. Get the [`StreamProof`] from the voter and add the
    /// vote again with it. An honest voter has one.
    NoProof {
        packer: OwnerCommit,
    },
    /// S7: too many payments whose slips we do not have. Not a fault of
    /// the vote: get them (from whoever echoed them), and try again.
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
    /// Those of them for which no good slip has come.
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
        if count == 0 {
            *self = Self::default();
            return;
        }
        for p in self.packets.drain(count.min(self.packets.len())..) {
            for id in &p.ids {
                self.at.remove(id);
                self.bare.remove(id);
            }
        }
        self.tree.truncate(count);
    }
    /// Appends these packets, as far as they fit on. False: one is bad.
    fn grow<'a>(
        &mut self,
        epoch: Epoch,
        head: &Head,
        packets: impl IntoIterator<Item = &'a Arc<Packet>>,
    ) -> bool {
        for p in packets {
            let (at, have) = (wide(p.number), self.packets.len());
            if p.packer != head.packer || at < have || at >= wide(head.count) {
                continue;
            }
            if at > have {
                break;
            }
            if p.epoch != epoch || !self.push(p.clone()) {
                return false;
            }
        }
        true
    }
    fn is(&self, head: &Head) -> bool {
        stream_root(&self.tree, wide(head.count)) == Some(head.root)
    }
}

fn echoed_at(s: &Stream, h: &Head, vote: &TrueVote, number: usize, index: usize) -> bool {
    number < wide(h.count) && s.packets.get(number).is_some_and(|p| vote.echoes(p, index))
}
/// Two streams that one packer signed: the first number at which they
/// differ, and what stands there.
pub(crate) fn difference(
    a: (&StreamProof, &[Arc<Packet>]),
    b: (&StreamProof, &[Arc<Packet>]),
) -> Option<(u32, Fork, Fork)> {
    let whole = |(p, packets): (&StreamProof, &[Arc<Packet>])| {
        let mut s = Stream::default();
        (s.grow(p.epoch(), &p.head, packets) && s.is(&p.head)).then_some(s)
    };
    let (s, t) = (whole(a)?, whole(b)?);
    let n = s.packets.iter().zip(&t.packets).position(|(p, q)| p != q)?;
    let fork = |s: &Stream, h: &Head| {
        Some(Fork {
            leaf: Hash32(s.packets.get(n)?.leaf()),
            path: stream_path(&s.tree, wide(h.count), n)?,
        })
    };
    Some((
        u32::try_from(n).ok()?,
        fork(&s, &a.0.head)?,
        fork(&t, &b.0.head)?,
    ))
}

/// What came with a vote.
#[derive(Clone, Copy)]
pub struct Got<'a> {
    /// The new packets of the voter's own stream, and those that an
    /// earlier try asked for.
    pub packets: &'a [Arc<Packet>],
    /// Packers' signatures, for streams that are not the ones we have.
    pub proofs: &'a [SignedHead],
    pub shelf: &'a Shelf<'a>,
}
/// Bits of a few votes as a tree, for many proofs in a row.
#[derive(Default)]
pub(crate) struct Cache(BTreeMap<(OwnerCommit, OwnerCommit), Bits>);
impl Cache {
    /// One can take 200 kB when a stream is full of gaps.
    const MOST: usize = 128;
    fn bits(&mut self, vote: &TrueVote, packer: &OwnerCommit) -> Option<&Bits> {
        let key = (vote.vote().member, *packer);
        if !self.0.contains_key(&key) {
            if self.0.len() >= Self::MOST {
                self.0.clear();
            }
            self.0.insert(key, vote.bits_of(packer)?.bits());
        }
        self.0.get(&key)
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

/// Gives back the packets of a voter's second stream of a packer: first
/// the voter, then the packer. What a node put there after
/// [`crate::counter::Counter::add`]; empty if it has none. It is checked
/// against the root again, so it may be any disk or the voter himself.
pub type Shelf<'a> = dyn Fn(&OwnerCommit, &OwnerCommit) -> Vec<Arc<Packet>> + 'a;

/// What stays of a second stream.
#[derive(Clone, Copy, Debug)]
struct Second {
    count: u32,
    root: Hash32,
}
/// What reading one has given.
#[derive(Debug)]
pub(crate) struct Reading {
    /// Everything the voter echoes in it.
    pub echoed: Vec<PaymentId>,
    /// It continues his earlier vote and takes nothing back.
    pub goes_on: bool,
}

#[derive(Clone, Debug)]
pub struct Streams {
    epoch: Epoch,
    /// The first stream of each packer that we saw.
    streams: BTreeMap<OwnerCommit, Stream>,
    /// Another one, by packer and voter.
    second: BTreeMap<(OwnerCommit, OwnerCommit), Second>,
    /// A member keeps the packers' signatures, to show them.
    proofs: BTreeMap<OwnerCommit, Arc<StreamProof>>,
}

impl Streams {
    pub fn new(epoch: Epoch) -> Self {
        Self {
            epoch,
            streams: BTreeMap::new(),
            second: BTreeMap::new(),
            proofs: BTreeMap::new(),
        }
    }
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }
    pub fn packers(&self) -> impl Iterator<Item = &OwnerCommit> {
        self.streams.keys()
    }
    /// The first stream if this head is its beginning.
    fn find(&self, head: &Head) -> Option<&Stream> {
        self.streams.get(&head.packer).filter(|s| s.is(head))
    }
    /// The stream a vote names, also a second one.
    fn read(&self, voter: &OwnerCommit, head: &Head, shelf: &Shelf<'_>) -> Option<Cow<'_, Stream>> {
        if let Some(s) = self.find(head) {
            return Some(Cow::Borrowed(s));
        }
        let known = self.second.get(&(head.packer, *voter))?;
        if (known.count, known.root) != (head.count, head.root) {
            return None;
        }
        let mut s = Stream::default();
        let good = s.grow(self.epoch, head, &shelf(voter, &head.packer));
        (good && s.is(head)).then_some(Cow::Owned(s))
    }
    /// A packer's stream as we have it, for whoever asks for packets.
    pub fn packets(&self, packer: &OwnerCommit) -> &[Arc<Packet>] {
        self.streams.get(packer).map_or(&[], |s| &s.packets)
    }
    /// The packets a head stands for, if they are of the first stream.
    pub(crate) fn packets_of(&self, head: &Head) -> Option<&[Arc<Packet>]> {
        self.find(head)?.packets.get(..wide(head.count))
    }
    /// Is this a second stream? Then its packets belong on the [`Shelf`].
    pub fn is_second(&self, packer: &OwnerCommit, voter: &OwnerCommit) -> bool {
        self.second.contains_key(&(*packer, *voter))
    }
    /// The packer's signature for what a member's votes name.
    pub fn proof(&self, packer: &OwnerCommit) -> Option<&Arc<StreamProof>> {
        self.proofs.get(packer)
    }
    pub(crate) fn proved(&mut self, proof: Arc<StreamProof>) {
        if proof.epoch() == self.epoch {
            self.proofs.insert(*proof.packer(), proof);
        }
    }
    /// After a stop: nothing without the packer's signature.
    pub(crate) fn only_proved(&mut self, me: &OwnerCommit) {
        for (packer, s) in self.streams.iter_mut().filter(|(p, _)| *p != me) {
            let count = self.proofs.get(packer).map_or(0, |p| p.head.count);
            s.truncate(wide(count));
        }
        self.streams.retain(|_, s| !s.packets.is_empty());
    }
    /// The next packet of a stream that needs no proof: our own, or one
    /// from our own log.
    pub(crate) fn push(&mut self, packet: Arc<Packet>) -> bool {
        packet.epoch == self.epoch && self.streams.entry(packet.packer).or_default().push(packet)
    }

    /// Makes the first stream of a packer longer, up to this head that he
    /// signed. All or nothing. Returns the packets that are new. `room`:
    /// how many payments it may have for which `has` says no.
    pub(crate) fn extend(
        &mut self,
        head: &Head,
        packets: &[Arc<Packet>],
        room: usize,
        has: impl Fn(&PaymentId) -> bool,
    ) -> Result<Vec<Arc<Packet>>, StreamError> {
        if self.find(head).is_some() {
            return Ok(Vec::new());
        }
        let (packer, count) = (head.packer, wide(head.count));
        let mut given: Vec<&Arc<Packet>> = packets.iter().filter(|p| p.packer == packer).collect();
        given.sort_by_key(|p| p.number);
        let epoch = self.epoch;
        let stream = self.streams.entry(packer).or_default();
        let known = stream.packets.len();
        if known >= count {
            return Err(StreamError::Fork { packer });
        }
        let good = stream.grow(epoch, head, given.iter().copied());
        let have = stream.packets.len();
        let new: Vec<Arc<Packet>> = stream.packets.iter().skip(known).cloned().collect();
        let is = good && stream.is(head);
        let mut bare: BTreeSet<PaymentId> = new
            .iter()
            .flat_map(|p| p.ids.iter().copied())
            .filter(|id| !has(id))
            .collect();
        let full = stream.bare.len().saturating_add(bare.len()) > room;
        if is && !full {
            stream.bare.append(&mut bare);
            return Ok(new);
        }
        stream.truncate(known);
        if known == 0 {
            self.streams.remove(&packer);
        }
        Err(if is {
            StreamError::NoRoom { packer }
        } else if !good {
            StreamError::Shape { packer }
        } else if have < count {
            let have = narrow(known);
            StreamError::Missing { packer, have }
        } else {
            // What we have is not his beginning, or somebody handed us
            // wrong packets. From 0 on we shall see.
            let mut other = Stream::default();
            let good = other.grow(epoch, head, given.iter().copied());
            if good && other.is(head) {
                StreamError::Fork { packer }
            } else {
                StreamError::Missing { packer, have: 0 }
            }
        })
    }

    /// Makes sure that the stream of `head`, a head of `vote`, can be read
    /// by everybody who reads this. `Ok(None)`: it is the first one.
    /// Otherwise it was read once, here, and forgotten. The caller has
    /// looked whether voter and packer have a seat.
    pub(crate) fn learn(
        &mut self,
        vote: &TrueVote,
        head: &Head,
        before: Option<&TrueVote>,
        got: &Got<'_>,
        has: impl Fn(&PaymentId) -> bool,
    ) -> Result<Option<Reading>, StreamError> {
        let (packer, voter) = (head.packer, vote.vote().member);
        if vote.vote().epoch != self.epoch {
            return Err(StreamError::Epoch);
        }
        if self.find(head).is_some() {
            return Ok(None);
        }
        if voter != packer && !got.proofs.iter().any(|p| p.is(self.epoch, head)) {
            return Err(StreamError::NoProof { packer });
        }
        let first = match self.extend(head, got.packets, ROOM, &has) {
            Ok(_) => return Ok(None),
            Err(why) => why,
        };
        // What the packets go on from: his second stream, or the first.
        let mut given: Vec<&Arc<Packet>> =
            got.packets.iter().filter(|p| p.packer == packer).collect();
        given.sort_by_key(|p| p.number);
        let mut s = Stream::default();
        let mut good = true;
        if self.is_second(&packer, &voter) {
            good = s.grow(self.epoch, head, &(got.shelf)(&voter, &packer));
        } else if let Some(p) = given.first() {
            good = s.grow(
                self.epoch,
                head,
                self.packets(&packer).iter().take(wide(p.number)),
            );
        }
        good = good && s.grow(self.epoch, head, given);
        if !good || !s.is(head) {
            return Err(match first {
                StreamError::Missing { .. } => first,
                _ => StreamError::Missing { packer, have: 0 },
            });
        }
        let echoed: Vec<PaymentId> = vote.echoed_in(&s.packets).copied().collect();
        // These are payments with a fee, not junk. The voter has them.
        if !echoed.iter().all(&has) {
            return Err(StreamError::NoRoom { packer });
        }
        let goes_on = before.is_none_or(|b| {
            let (Some(old), Some(was)) = (b.head(&packer), b.bits_of(&packer)) else {
                return true;
            };
            let end = s.packets.get(wide(old.count)).map_or(u32::MAX, |p| p.first);
            let back = |p: &u32| *p < end && vote.bits_of(&packer).is_some_and(|is| is.has(*p));
            let is = vote.bits_of(&packer);
            s.is(old) && !is.is_some_and(|is| is.changed(was).iter().any(back))
        });
        if goes_on {
            let (count, root) = (head.count, head.root);
            self.second.insert((packer, voter), Second { count, root });
        }
        Ok(Some(Reading { echoed, goes_on }))
    }
    /// The slip has come (S7.5): for a member one that he echoes or keeps.
    pub(crate) fn delivered(&mut self, id: &PaymentId) {
        for s in self.streams.values_mut() {
            s.bare.remove(id);
        }
    }
    /// Ids of a packer's stream without a slip.
    pub(crate) fn bare(&self, packer: &OwnerCommit) -> usize {
        self.streams.get(packer).map_or(0, |s| s.bare.len())
    }
    /// Is it in the packer's own stream?
    pub(crate) fn is_in(&self, packer: &OwnerCommit, id: &PaymentId) -> bool {
        self.streams
            .get(packer)
            .is_some_and(|s| s.at.contains_key(id))
    }
    pub(crate) fn head(&self, packer: &OwnerCommit, count: usize, open: Hash32) -> Option<Head> {
        Some(Head {
            open,
            packer: *packer,
            count: u32::try_from(count).ok()?,
            root: stream_root(&self.streams.get(packer)?.tree, count)?,
        })
    }
    /// Is `old` the beginning of `new`?
    pub(crate) fn goes_on(&self, old: &Head, new: &Head) -> bool {
        old.count <= new.count && self.find(new).is_some_and(|s| s.is(old))
    }
    /// Payment ids in memory.
    pub fn held(&self) -> usize {
        self.streams
            .values()
            .fold(0, |n, s| n.saturating_add(s.at.len()))
    }
    /// The payments a report echoes. Every node that votes for the block
    /// does this for itself. `shelf`: for second streams.
    pub fn resolve(&self, vote: Arc<TrueVote>, shelf: &Shelf<'_>) -> Result<Report, StreamError> {
        if vote.vote().epoch != self.epoch {
            return Err(StreamError::Epoch);
        }
        let mut echoed: BTreeMap<PaymentId, (u32, OwnerCommit)> = BTreeMap::new();
        for head in vote.heads() {
            let stream = self.read(&vote.vote().member, head, shelf);
            let stream = stream.ok_or(StreamError::Missing {
                packer: head.packer,
                have: 0,
            })?;
            for p in stream.packets.iter().take(wide(head.count)) {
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
    /// In one of the first streams.
    fn place(&self, vote: &TrueVote, id: &PaymentId) -> Option<(&Stream, usize, usize)> {
        if vote.vote().epoch != self.epoch {
            return None;
        }
        vote.heads().iter().find_map(|h| {
            let (number, index) = *self.streams.get(&h.packer)?.at.get(id)?;
            let s = self.find(h)?;
            echoed_at(s, h, vote, number, index).then_some((s, number, index))
        })
    }
    /// The proof that this vote echoes the payment, for somebody else.
    /// Only from first streams: whoever echoed something in a second one
    /// packs it himself as soon as he knows
    /// ([`crate::member::Member::packets`]). `cache` keeps what is made
    /// for each vote.
    pub(crate) fn open(
        &self,
        vote: &TrueVote,
        id: &PaymentId,
        cache: &mut Cache,
    ) -> Option<Opening> {
        let (stream, number, index) = self.place(vote, id)?;
        let packet = stream.packets.get(number)?;
        let bits = cache.bits(vote, &packet.packer)?;
        Opening::build(vote, bits, &stream.tree, packet, index)
    }
    /// The same from any stream.
    pub(crate) fn open_any(
        &self,
        vote: &TrueVote,
        id: &PaymentId,
        shelf: &Shelf<'_>,
    ) -> Option<Opening> {
        let mut cache = Cache::default();
        if let Some(o) = self.open(vote, id, &mut cache) {
            return Some(o);
        }
        let voter = vote.vote().member;
        let second = |h: &&Head| self.is_second(&h.packer, &voter);
        vote.heads().iter().filter(second).find_map(|h| {
            let s = self.read(&voter, h, shelf)?;
            let (number, index) = *s.at.get(id)?;
            let packet = s.packets.get(number)?;
            let bits = cache.bits(vote, &h.packer)?;
            echoed_at(&s, h, vote, number, index)
                .then(|| Opening::build(vote, bits, &s.tree, packet, index))?
        })
    }
    /// G3: a payment that `vote` echoes and `report` does not, at the
    /// place where the vote has it.
    pub(crate) fn left_out(
        &self,
        vote: &TrueVote,
        report: &TrueVote,
        shelf: &Shelf<'_>,
    ) -> Option<(PaymentId, Opening, Option<Fork>)> {
        for head in vote.heads() {
            let voter = &vote.vote().member;
            let Some(stream) = self.read(voter, head, shelf) else {
                continue;
            };
            let theirs = report.head(&head.packer);
            let other = theirs.and_then(|h| self.read(voter, h, shelf));
            let packets = stream.packets.iter().take(wide(head.count));
            for (n, p) in packets.enumerate() {
                let short = theirs.is_none_or(|h| wide(h.count) <= n);
                let fork = theirs.filter(|_| !short).and_then(|h| {
                    let s = other.as_ref()?;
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
                    let bits = vote.bits_of(&head.packer)?.bits();
                    let echo = Opening::build(vote, &bits, &stream.tree, p, index)?;
                    return Some((*p.ids.get(index)?, echo, fork));
                }
            }
        }
        None
    }
}
