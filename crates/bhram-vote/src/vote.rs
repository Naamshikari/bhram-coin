//! Packets, votes, and the proof that one vote covers one payment.

use crate::tree::Tree;
use crate::types::{Epoch, PaymentId, MAX_MEMBERS};
use alloc::vec::Vec;
use bhram_core::encoding::{put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_path, merkle_root, merkle_root_from_path};
use bhram_core::{
    CoreError, Decode, Encode, GenesisHash, Hash32, HybridSig, KeyPair, KeyRole, OwnerCommit,
    PublicKeys, Reader, SigPurpose,
};

/// Payments in one packet.
pub const MAX_PACKET: usize = 256;
/// Payments in one stream, that is, by one packer in one epoch.
pub const MAX_STREAM: usize = 1 << 20;
/// Exceptions in one vote. Each stream has an equal share of them, see
/// [`crate::member`].
pub const MAX_EXCEPTIONS: usize = 65_536;
/// Streams of the members of two lists.
pub const MAX_HEADS: usize = 2 * MAX_MEMBERS;
const MAX_PATH: usize = 32;

const IDS: &str = "vote-packet-ids";
const STREAM: &str = "vote-stream";
const HEADS: &str = "vote-heads";
const EXCEPT: &str = "vote-exceptions";

fn leaves(ids: &[PaymentId]) -> Vec<[u8; 32]> {
    ids.iter().map(|i| i.0 .0).collect()
}
fn head_leaves(heads: &[Head]) -> Vec<[u8; 32]> {
    heads.iter().map(Head::leaf).collect()
}
fn size(n: usize) -> bhram_core::Result<u32> {
    u32::try_from(n).map_err(|_| CoreError::TooLarge("list"))
}

/// The next payments a member (the packer) hands to all others. A stream
/// is one packer's packets of one epoch, numbered from 0. An epoch has its own
/// streams: whoever wants an unfinished payment in the next one packs it
/// again. A packet has
/// no signature of its own: the packer's next vote names the root of his
/// stream, see [`crate::streams::Streams::learn`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Packet {
    pub epoch: Epoch,
    pub packer: OwnerCommit,
    pub number: u32,
    /// In the packer's order, no id twice.
    pub ids: Vec<PaymentId>,
}
impl Packet {
    fn leaf_of(epoch: Epoch, packer: &OwnerCommit, number: u32, ids: &Hash32) -> [u8; 32] {
        tagged_hash(
            "vote-packet",
            &[
                &epoch.to_le_bytes(),
                &packer.0,
                &number.to_le_bytes(),
                &ids.0,
            ],
        )
    }
    pub fn leaf(&self) -> [u8; 32] {
        let ids = merkle_root(IDS, &leaves(&self.ids));
        Self::leaf_of(self.epoch, &self.packer, self.number, &ids)
    }
}
impl Encode for Packet {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.packer.encode(out);
        self.number.encode(out);
        put_list(out, &self.ids);
    }
}
impl Decode for Packet {
    const MAX_BYTES: usize = 8 + 32 + 4 + 4 + 32 * MAX_PACKET;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            epoch: r.u64()?,
            packer: Decode::decode(r)?,
            number: r.u32()?,
            ids: r.list(MAX_PACKET, "packet")?,
        })
    }
}

/// How far a vote goes in one stream: its first `count` packets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Head {
    pub packer: OwnerCommit,
    pub count: u32,
    pub root: Hash32,
}
impl Head {
    fn leaf(&self) -> [u8; 32] {
        tagged_hash("vote-head", &[&self.to_bytes()])
    }
}
impl Encode for Head {
    fn encode(&self, out: &mut Vec<u8>) {
        self.packer.encode(out);
        self.count.encode(out);
        self.root.encode(out);
    }
}
impl Decode for Head {
    const MAX_BYTES: usize = 68;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            packer: Decode::decode(r)?,
            count: r.u32()?,
            root: Decode::decode(r)?,
        })
    }
}

/// "I have echoed every payment up to these heads, except the listed
/// ones." The list itself travels beside the vote, see [`VoteMsg`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Vote {
    pub epoch: Epoch,
    /// The member's vote key.
    pub member: OwnerCommit,
    /// His clock, unix milliseconds.
    pub time: u64,
    /// S1: his last vote of this epoch.
    pub report: bool,
    /// Streams he covers, and the root of their [`Head`]s.
    pub heads: u32,
    pub heads_root: Hash32,
    pub exceptions: u32,
    pub exceptions_root: Hash32,
}
impl Vote {
    pub fn new(
        epoch: Epoch,
        member: OwnerCommit,
        time: u64,
        report: bool,
        heads: &[Head],
        exceptions: &[PaymentId],
    ) -> Self {
        // A list longer than u32 cannot exist; if it did, the count would
        // not match the root and nobody would take the vote.
        let long = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Self {
            epoch,
            member,
            time,
            report,
            heads: long(heads.len()),
            heads_root: merkle_root(HEADS, &head_leaves(heads)),
            exceptions: long(exceptions.len()),
            exceptions_root: merkle_root(EXCEPT, &leaves(exceptions)),
        }
    }
    pub fn check_shape(&self) -> bhram_core::Result<()> {
        let ok = self.epoch > 0
            && usize::try_from(self.heads).is_ok_and(|n| n <= MAX_HEADS)
            && usize::try_from(self.exceptions).is_ok_and(|n| n <= MAX_EXCEPTIONS);
        if ok {
            Ok(())
        } else {
            Err(CoreError::Invalid("vote"))
        }
    }
    fn digest(&self, genesis: &GenesisHash) -> [u8; 32] {
        tagged_hash("vote-echo", &[&genesis.0, &self.to_bytes()])
    }
}
impl Encode for Vote {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.member.encode(out);
        self.time.encode(out);
        out.push(u8::from(self.report));
        self.heads.encode(out);
        self.heads_root.encode(out);
        self.exceptions.encode(out);
        self.exceptions_root.encode(out);
    }
}
impl Decode for Vote {
    const MAX_BYTES: usize = 8 + 32 + 8 + 1 + 2 * (4 + 32);
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let v = Self {
            epoch: r.u64()?,
            member: Decode::decode(r)?,
            time: r.u64()?,
            report: r.bool()?,
            heads: r.u32()?,
            heads_root: Decode::decode(r)?,
            exceptions: r.u32()?,
            exceptions_root: Decode::decode(r)?,
        };
        v.check_shape()?;
        Ok(v)
    }
}

fn sign(
    key: &KeyPair,
    owner: &OwnerCommit,
    purpose: SigPurpose,
    digest: &[u8; 32],
) -> bhram_core::Result<HybridSig> {
    if key.role() != KeyRole::Validator || key.commit() != *owner {
        return Err(CoreError::Rule("not the vote key named here"));
    }
    key.sign(purpose, digest)
}
fn verify(
    keys: &PublicKeys,
    owner: &OwnerCommit,
    purpose: SigPurpose,
    digest: &[u8; 32],
    sig: &HybridSig,
) -> bhram_core::Result<()> {
    if keys.role() != KeyRole::Validator || keys.commit() != *owner {
        return Err(CoreError::BadSignature);
    }
    keys.verify(purpose, digest, sig)
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignedVote {
    pub vote: Vote,
    pub sig: HybridSig,
}
impl SignedVote {
    pub fn sign(vote: Vote, genesis: &GenesisHash, key: &KeyPair) -> bhram_core::Result<Self> {
        vote.check_shape()?;
        let sig = sign(key, &vote.member, SigPurpose::Echo, &vote.digest(genesis))?;
        Ok(Self { vote, sig })
    }
    pub fn check(&self, genesis: &GenesisHash, keys: &PublicKeys) -> bhram_core::Result<()> {
        self.vote.check_shape()?;
        verify(
            keys,
            &self.vote.member,
            SigPurpose::Echo,
            &self.vote.digest(genesis),
            &self.sig,
        )
    }
}
impl Encode for SignedVote {
    fn encode(&self, out: &mut Vec<u8>) {
        self.vote.encode(out);
        self.sig.encode(out);
    }
}
impl Decode for SignedVote {
    const MAX_BYTES: usize = Vote::MAX_BYTES + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            vote: Decode::decode(r)?,
            sig: Decode::decode(r)?,
        })
    }
}

/// A vote as it travels: with the lists behind its two roots.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VoteMsg {
    pub signed: SignedVote,
    /// Strictly ascending by packer.
    pub heads: Vec<Head>,
    /// Strictly ascending.
    pub exceptions: Vec<PaymentId>,
}
impl VoteMsg {
    pub fn verify(self, genesis: &GenesisHash, keys: &PublicKeys) -> bhram_core::Result<TrueVote> {
        self.verify_with(|v| v.check(genesis, keys))
    }
    pub(crate) fn verify_with(
        self,
        check: impl Fn(&SignedVote) -> bhram_core::Result<()>,
    ) -> bhram_core::Result<TrueVote> {
        self.signed.vote.check_shape()?;
        check(&self.signed)?;
        self.check_lists()?;
        Ok(TrueVote(self))
    }
    fn check_lists(&self) -> bhram_core::Result<()> {
        let v = &self.signed.vote;
        let heads = self
            .heads
            .windows(2)
            .all(|w| matches!(w, [a, b] if a.packer < b.packer))
            && self
                .heads
                .iter()
                .all(|h| usize::try_from(h.count).is_ok_and(|n| n > 0 && n <= MAX_STREAM));
        let exceptions = self
            .exceptions
            .windows(2)
            .all(|w| matches!(w, [a, b] if a < b));
        let same = size(self.heads.len())? == v.heads
            && size(self.exceptions.len())? == v.exceptions
            && merkle_root(HEADS, &head_leaves(&self.heads)) == v.heads_root
            && merkle_root(EXCEPT, &leaves(&self.exceptions)) == v.exceptions_root;
        if heads && exceptions && same {
            Ok(())
        } else {
            Err(CoreError::Rule("not the lists this vote names"))
        }
    }
}
impl Encode for VoteMsg {
    fn encode(&self, out: &mut Vec<u8>) {
        self.signed.encode(out);
        put_list(out, &self.heads);
        put_list(out, &self.exceptions);
    }
}
impl Decode for VoteMsg {
    const MAX_BYTES: usize =
        SignedVote::MAX_BYTES + 8 + Head::MAX_BYTES * MAX_HEADS + 32 * MAX_EXCEPTIONS;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            signed: Decode::decode(r)?,
            heads: r.list(MAX_HEADS, "stream heads")?,
            exceptions: r.list(MAX_EXCEPTIONS, "exceptions")?,
        })
    }
}
/// A vote whose signature and list were checked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TrueVote(VoteMsg);
impl TrueVote {
    pub fn vote(&self) -> &Vote {
        &self.0.signed.vote
    }
    pub fn msg(&self) -> &VoteMsg {
        &self.0
    }
    pub fn signed(&self) -> &SignedVote {
        &self.0.signed
    }
    pub fn heads(&self) -> &[Head] {
        &self.0.heads
    }
    pub fn head(&self, packer: &OwnerCommit) -> Option<&Head> {
        let at = self.head_at(packer)?;
        self.0.heads.get(at)
    }
    fn head_at(&self, packer: &OwnerCommit) -> Option<usize> {
        self.0.heads.binary_search_by(|h| h.packer.cmp(packer)).ok()
    }
    pub fn exceptions(&self) -> &[PaymentId] {
        &self.0.exceptions
    }
    pub(crate) fn excepts(&self, id: &PaymentId) -> bool {
        self.0.exceptions.binary_search(id).is_ok()
    }
}

/// One list entry with its path.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Shown {
    id: PaymentId,
    path: Vec<Hash32>,
}
impl Encode for Shown {
    fn encode(&self, out: &mut Vec<u8>) {
        self.id.encode(out);
        put_list(out, &self.path);
    }
}
impl Decode for Shown {
    const MAX_BYTES: usize = 32 + 4 + 32 * MAX_PATH;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            id: Decode::decode(r)?,
            path: r.list(MAX_PATH, "merkle path")?,
        })
    }
}

/// Proof that an id is not in a sorted list: the two neighbours between
/// which it would stand.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Gap {
    at: u32,
    below: Option<Shown>,
    above: Option<Shown>,
}
impl Gap {
    fn build(list: &[PaymentId], id: &PaymentId) -> Option<Self> {
        let at = list.binary_search(id).err()?;
        let all = leaves(list);
        let show = |i: Option<usize>| -> Option<Shown> {
            let i = i?;
            Some(Shown {
                id: *list.get(i)?,
                path: merkle_path(&all, i).ok()?,
            })
        };
        Some(Self {
            at: u32::try_from(at).ok()?,
            below: show(at.checked_sub(1)),
            above: show(Some(at)),
        })
    }
    fn verify(&self, count: u32, root: &Hash32, id: &PaymentId) -> bhram_core::Result<()> {
        let bad = CoreError::Rule("the payment may be among the exceptions");
        if count == 0 {
            let empty = merkle_root(EXCEPT, &[]) == *root
                && self.at == 0
                && self.below.is_none()
                && self.above.is_none();
            return if empty { Ok(()) } else { Err(bad) };
        }
        let holds = |s: &Shown, at: u32| {
            merkle_root_from_path(EXCEPT, count.into(), at.into(), &s.id.0 .0, &s.path)
                .is_ok_and(|r| r == *root)
        };
        let below = match (&self.below, self.at.checked_sub(1)) {
            (None, None) => true,
            (Some(s), Some(at)) => s.id < *id && holds(s, at),
            _ => false,
        };
        let above = match &self.above {
            None => self.at == count,
            Some(s) => self.at < count && s.id > *id && holds(s, self.at),
        };
        if below && above {
            Ok(())
        } else {
            Err(bad)
        }
    }
}
impl Encode for Gap {
    fn encode(&self, out: &mut Vec<u8>) {
        self.at.encode(out);
        put_option(out, &self.below);
        put_option(out, &self.above);
    }
}
impl Decode for Gap {
    const MAX_BYTES: usize = 6 + 2 * Shown::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            at: r.u32()?,
            below: r.option()?,
            above: r.option()?,
        })
    }
}

/// One opened vote: signature, stream head, path to the payment, and
/// that the payment is not among the exceptions.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cover {
    pub signed: SignedVote,
    head: Head,
    head_at: u32,
    head_path: Vec<Hash32>,
    number: u32,
    index: u32,
    count: u32,
    in_packet: Vec<Hash32>,
    in_stream: Vec<Hash32>,
    gap: Gap,
}
impl Cover {
    /// `packets` are the leaves of the packer's stream; `packet` is the
    /// one with the payment at place `index`.
    pub(crate) fn build(
        vote: &TrueVote,
        packets: &Tree,
        packet: &Packet,
        index: usize,
    ) -> Option<Self> {
        let id = packet.ids.get(index)?;
        let head_at = vote.head_at(&packet.packer)?;
        let head = *vote.heads().get(head_at)?;
        let count = usize::try_from(head.count).ok()?;
        let number = usize::try_from(packet.number).ok()?;
        Some(Self {
            signed: vote.signed().clone(),
            head,
            head_at: u32::try_from(head_at).ok()?,
            head_path: merkle_path(&head_leaves(vote.heads()), head_at).ok()?,
            number: packet.number,
            index: u32::try_from(index).ok()?,
            count: u32::try_from(packet.ids.len()).ok()?,
            in_packet: merkle_path(&leaves(&packet.ids), index).ok()?,
            in_stream: packets.path(count, number)?,
            gap: Gap::build(vote.exceptions(), id)?,
        })
    }
    /// Leaf of the packet with the payment.
    fn leaf(&self, id: &PaymentId) -> bhram_core::Result<[u8; 32]> {
        let ids = merkle_root_from_path(
            IDS,
            self.count.into(),
            self.index.into(),
            &id.0 .0,
            &self.in_packet,
        )?;
        let (epoch, packer) = (self.signed.vote.epoch, &self.head.packer);
        Ok(Packet::leaf_of(epoch, packer, self.number, &ids))
    }
    /// The paths only; the signature is checked by [`SignedVote::check`].
    pub fn check_paths(&self, id: &PaymentId) -> bhram_core::Result<()> {
        let v = &self.signed.vote;
        let heads = merkle_root_from_path(
            HEADS,
            v.heads.into(),
            self.head_at.into(),
            &self.head.leaf(),
            &self.head_path,
        )?;
        let leaf = self.leaf(id)?;
        let root = merkle_root_from_path(
            STREAM,
            self.head.count.into(),
            self.number.into(),
            &leaf,
            &self.in_stream,
        )?;
        if heads != v.heads_root || root != self.head.root {
            return Err(CoreError::Rule("the vote does not cover the payment"));
        }
        self.gap.verify(v.exceptions, &v.exceptions_root, id)
    }
}
impl Encode for Cover {
    fn encode(&self, out: &mut Vec<u8>) {
        self.signed.encode(out);
        self.head.encode(out);
        self.head_at.encode(out);
        put_list(out, &self.head_path);
        self.number.encode(out);
        self.index.encode(out);
        self.count.encode(out);
        put_list(out, &self.in_packet);
        put_list(out, &self.in_stream);
        self.gap.encode(out);
    }
}
impl Decode for Cover {
    const MAX_BYTES: usize =
        SignedVote::MAX_BYTES + Head::MAX_BYTES + 16 + 3 * (4 + 32 * MAX_PATH) + Gap::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            signed: Decode::decode(r)?,
            head: Decode::decode(r)?,
            head_at: r.u32()?,
            head_path: r.list(MAX_PATH, "merkle path")?,
            number: r.u32()?,
            index: r.u32()?,
            count: r.u32()?,
            in_packet: r.list(MAX_PATH, "merkle path")?,
            in_stream: r.list(MAX_PATH, "merkle path")?,
            gap: Decode::decode(r)?,
        })
    }
}

/// Root of a stream's first `count` packets.
pub(crate) fn stream_root(packets: &Tree, count: usize) -> Option<Hash32> {
    packets.root(STREAM, count)
}
pub(crate) fn stream_path(packets: &Tree, count: usize, number: usize) -> Option<Vec<Hash32>> {
    packets.path(count, number)
}

/// G3, last case: at the place of the packet the report has another one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fork {
    pub(crate) leaf: Hash32,
    pub(crate) path: Vec<Hash32>,
}
impl Encode for Fork {
    fn encode(&self, out: &mut Vec<u8>) {
        self.leaf.encode(out);
        put_list(out, &self.path);
    }
}
impl Decode for Fork {
    const MAX_BYTES: usize = 36 + 32 * MAX_PATH;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            leaf: Decode::decode(r)?,
            path: r.list(MAX_PATH, "merkle path")?,
        })
    }
}
/// G3: the report does not echo payment `id`, which `cover` shows in
/// another vote. An honest member's streams only grow, so it is enough
/// to look at the place where that vote has it.
pub(crate) fn leaves_out(
    report: &TrueVote,
    id: &PaymentId,
    cover: &Cover,
    fork: &Option<Fork>,
) -> bool {
    if report.excepts(id) {
        return true;
    }
    let Some(head) = report.head(&cover.head.packer) else {
        return true;
    };
    if head.count <= cover.number {
        return true;
    }
    let (Some(fork), Ok(leaf)) = (fork, cover.leaf(id)) else {
        return false;
    };
    let (count, at) = (head.count.into(), cover.number.into());
    fork.leaf.0 != leaf
        && merkle_root_from_path(STREAM, count, at, &fork.leaf.0, &fork.path)
            .is_ok_and(|r| r == head.root)
}
