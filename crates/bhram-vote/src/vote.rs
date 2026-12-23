//! Packets, votes, and the proof that one vote covers one payment.

use crate::bits::{Bits, Left, Piece, Run, Shown};
use crate::tree::Tree;
use crate::types::{Epoch, PaymentId, MAX_MEMBERS};
use alloc::{sync::Arc, vec::Vec};
use bhram_core::encoding::{put_length, put_list, put_option};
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
/// Packets in one stream, see [`packets_until`].
pub const MAX_PACKETS: usize = 4_096;
/// Streams in a real vote: the members of two lists.
const STREAMS: usize = 2 * MAX_MEMBERS;
/// Streams in one vote. Far above two lists; it only bounds memory.
pub const MAX_HEADS: usize = 20_000;
/// S7.5: payments of one stream that an honest member may have without an
/// echo. He takes no packets beyond that, so no vote that says more is
/// taken from anybody.
pub const ROOM: usize = 2_048;
/// S7.5: ids without a valid slip after an epoch in which the packer did
/// not deliver.
pub const SMALL_ROOM: usize = MAX_PACKET;
/// S7.4: open payments one report can speak of.
pub const MAX_MISSING: usize = 65_536;
const MAX_PATH: usize = 32;

/// How many packets a stream may have after `passed` ms of an epoch that
/// should last `epoch` ms. Three quarters for the planned time; after it
/// they get rarer and never run out, however long the epoch lasts. A
/// report may use all.
pub(crate) fn packets_until(passed: u64, epoch: u64) -> usize {
    const AT_ONCE: u128 = 64;
    const PLANNED: u128 = 3_072;
    const AFTER: u128 = 1_024;
    let (t, epoch) = (u128::from(passed), u128::from(epoch.max(1)));
    let part = |all: u128, of: u128| all.saturating_mul(t).checked_div(of).unwrap_or(0);
    let n = if t <= epoch {
        AT_ONCE.saturating_add(part(PLANNED.saturating_sub(AT_ONCE), epoch))
    } else {
        let late = AFTER.saturating_mul(t.saturating_sub(epoch));
        PLANNED.saturating_add(late.checked_div(t).unwrap_or(0))
    };
    usize::try_from(n).unwrap_or(0)
}

const IDS: &str = "vote-packet-ids";
const STREAM: &str = "vote-stream";
const HEADS: &str = "vote-heads";
const MISSING: &str = "vote-missing";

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
    /// Place of its first payment: how many the packets before it have.
    pub first: u32,
    /// In the packer's order, no id twice.
    pub ids: Vec<PaymentId>,
}
impl Packet {
    fn leaf_of(
        epoch: Epoch,
        packer: &OwnerCommit,
        number: u32,
        first: u32,
        ids: &Hash32,
    ) -> [u8; 32] {
        tagged_hash(
            "vote-packet",
            &[
                &epoch.to_le_bytes(),
                &packer.0,
                &number.to_le_bytes(),
                &first.to_le_bytes(),
                &ids.0,
            ],
        )
    }
    pub fn leaf(&self) -> [u8; 32] {
        let ids = merkle_root(IDS, &leaves(&self.ids));
        Self::leaf_of(self.epoch, &self.packer, self.number, self.first, &ids)
    }
    /// Place in the stream of the payment at `index`.
    pub fn place(&self, index: usize) -> Option<u32> {
        self.first.checked_add(u32::try_from(index).ok()?)
    }
}
impl Encode for Packet {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.packer.encode(out);
        self.number.encode(out);
        self.first.encode(out);
        put_list(out, &self.ids);
    }
}
impl Decode for Packet {
    const MAX_BYTES: usize = 8 + 32 + 4 + 4 + 4 + 32 * MAX_PACKET;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            epoch: r.u64()?,
            packer: Decode::decode(r)?,
            number: r.u32()?,
            first: r.u32()?,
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
    /// Root of the [`Bits`]: which of these payments he has not echoed.
    pub open: Hash32,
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
        self.open.encode(out);
    }
}
impl Decode for Head {
    const MAX_BYTES: usize = 100;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            packer: Decode::decode(r)?,
            count: r.u32()?,
            root: Decode::decode(r)?,
            open: Decode::decode(r)?,
        })
    }
}

/// "I have echoed every payment up to these heads, except those whose bit
/// is 1." Heads and bits travel beside the vote, see [`VoteMsg`].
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
    /// S7.4, reports only: root of the payments whose proof he asked for
    /// and did not find. Zero: he says nothing.
    pub missing: Hash32,
}
fn missing_root(ids: &[PaymentId]) -> Hash32 {
    if ids.is_empty() {
        Hash32::ZERO
    } else {
        merkle_root(MISSING, &leaves(ids))
    }
}
impl Vote {
    pub fn new(
        epoch: Epoch,
        member: OwnerCommit,
        time: u64,
        report: bool,
        heads: &[Head],
        missing: &[PaymentId],
    ) -> Self {
        // A list longer than u32 cannot exist; if it did, the count would
        // not match the root and nobody would take the vote.
        let count = u32::try_from(heads.len()).unwrap_or(u32::MAX);
        Self {
            epoch,
            member,
            time,
            report,
            heads: count,
            heads_root: merkle_root(HEADS, &head_leaves(heads)),
            missing: missing_root(missing),
        }
    }
    pub fn check_shape(&self) -> bhram_core::Result<()> {
        let ok = self.epoch > 0
            && (self.report || self.missing.is_zero())
            && usize::try_from(self.heads).is_ok_and(|n| n <= MAX_HEADS);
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
        self.missing.encode(out);
    }
}
impl Decode for Vote {
    const MAX_BYTES: usize = 8 + 32 + 8 + 1 + 4 + 64;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let v = Self {
            epoch: r.u64()?,
            member: Decode::decode(r)?,
            time: r.u64()?,
            report: r.bool()?,
            heads: r.u32()?,
            heads_root: Decode::decode(r)?,
            missing: Decode::decode(r)?,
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

/// A vote as it travels: with its heads, and the bits as [`Piece`]s or
/// as what has changed since an earlier vote.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VoteMsg {
    pub signed: SignedVote,
    /// Strictly ascending by packer.
    pub heads: Vec<Head>,
    /// Time of the same member's vote in the same epoch from which the
    /// bits count; `None`: from all 0.
    pub since: Option<u64>,
    /// For each head.
    pub runs: Vec<Vec<Piece>>,
    /// S7.4, strictly ascending.
    pub missing: Vec<PaymentId>,
}
impl VoteMsg {
    /// `before` is the newest vote of this member that we have. If it is
    /// not the one that `since` names, ask him for the whole vote.
    pub fn verify(
        self,
        genesis: &GenesisHash,
        keys: &PublicKeys,
        before: Option<&TrueVote>,
    ) -> bhram_core::Result<TrueVote> {
        self.verify_with(before, |v| v.check(genesis, keys))
    }
    pub(crate) fn verify_with(
        self,
        before: Option<&TrueVote>,
        check: impl Fn(&SignedVote) -> bhram_core::Result<()>,
    ) -> bhram_core::Result<TrueVote> {
        const LISTS: CoreError = CoreError::Rule("not the heads and bits this vote names");
        let v = &self.signed.vote;
        v.check_shape()?;
        let before = match self.since {
            None => None,
            Some(t) => Some(
                before
                    .filter(|b| {
                        let b = b.vote();
                        b.time == t && b.epoch == v.epoch && b.member == v.member
                    })
                    .ok_or(CoreError::Rule("changes of a vote we do not have"))?,
            ),
        };
        let sorted = self
            .heads
            .windows(2)
            .all(|w| matches!(w, [a, b] if a.packer < b.packer));
        let same = size(self.heads.len())? == v.heads
            && self.runs.len() == self.heads.len()
            && merkle_root(HEADS, &head_leaves(&self.heads)) == v.heads_root;
        let ascending = self
            .missing
            .windows(2)
            .all(|w| matches!(w, [a, b] if a < b));
        let same = same && ascending && missing_root(&self.missing) == v.missing;
        if !sorted || !same {
            return Err(LISTS);
        }
        // The signature before the bits: they can be large.
        check(&self.signed)?;
        let mut bits = Vec::new();
        for (h, runs) in self.heads.iter().zip(&self.runs) {
            let count = usize::try_from(h.count).unwrap_or(usize::MAX);
            if count == 0 || count > MAX_PACKETS {
                return Err(LISTS);
            }
            let end = count.saturating_mul(MAX_PACKET);
            let end = u32::try_from(end).map_err(|_| LISTS)?;
            let old = before.and_then(|b| b.bits_of(&h.packer));
            let b = old.cloned().unwrap_or_default().turn(runs, end, 2 * ROOM)?;
            if b.count() > ROOM {
                return Err(CoreError::Rule("more left out than an honest member takes"));
            }
            if b.root() != h.open {
                return Err(LISTS);
            }
            bits.push(b);
        }
        Ok(TrueVote {
            signed: self.signed,
            heads: self.heads,
            bits,
            missing: self.missing,
        })
    }
}
impl Encode for VoteMsg {
    fn encode(&self, out: &mut Vec<u8>) {
        self.signed.encode(out);
        put_list(out, &self.heads);
        put_option(out, &self.since);
        put_length(out, self.runs.len());
        for r in &self.runs {
            put_list(out, r);
        }
        put_list(out, &self.missing);
    }
}
impl Decode for VoteMsg {
    /// The vote of an honest member is never longer. A stream has at most
    /// [`ROOM`] ones, twice that can change between two votes, and no bit
    /// costs more than one run.
    const MAX_BYTES: usize = SignedVote::MAX_BYTES
        + MAX_HEADS * (Head::MAX_BYTES + 4)
        + STREAMS * 2 * ROOM * (1 + Run::MAX_BYTES)
        + 32 * MAX_MISSING
        + 21;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let signed = Decode::decode(r)?;
        let heads: Vec<Head> = r.list(MAX_HEADS, "stream heads")?;
        let since = r.option()?;
        let n = r.length(MAX_HEADS, "bits")?;
        let mut runs = Vec::new();
        for _ in 0..n {
            runs.push(r.list(MAX_STREAM, "runs")?);
        }
        Ok(Self {
            signed,
            heads,
            since,
            runs,
            missing: r.list(MAX_MISSING, "missing proofs")?,
        })
    }
}

/// A vote whose signature, heads and bits were checked, or our own.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TrueVote {
    signed: SignedVote,
    heads: Vec<Head>,
    /// For each head.
    bits: Vec<Left>,
    missing: Vec<PaymentId>,
}
impl TrueVote {
    pub(crate) fn own(
        signed: SignedVote,
        heads: Vec<Head>,
        bits: Vec<Bits>,
        missing: Vec<PaymentId>,
    ) -> Self {
        Self {
            signed,
            heads,
            bits: bits.iter().map(Left::from).collect(),
            missing,
        }
    }
    /// S7.4: payments he says there is no proof of.
    pub fn missing(&self) -> &[PaymentId] {
        &self.missing
    }
    pub fn vote(&self) -> &Vote {
        &self.signed.vote
    }
    pub fn signed(&self) -> &SignedVote {
        &self.signed
    }
    /// The whole vote, for whoever has no earlier one.
    pub fn msg(&self) -> VoteMsg {
        VoteMsg {
            signed: self.signed.clone(),
            heads: self.heads.clone(),
            since: None,
            runs: self.bits.iter().map(Left::pieces).collect(),
            missing: self.missing.clone(),
        }
    }
    /// Only what has changed since `before`, an earlier vote of the same
    /// member in the same epoch; else the whole vote.
    pub fn msg_since(&self, before: &Self) -> VoteMsg {
        let (a, b) = (self.vote(), before.vote());
        if a.member != b.member || a.epoch != b.epoch {
            return self.msg();
        }
        let none = Left::default();
        VoteMsg {
            signed: self.signed.clone(),
            heads: self.heads.clone(),
            since: Some(b.time),
            runs: self
                .heads
                .iter()
                .zip(&self.bits)
                .map(|(h, bits)| bits.pieces_since(before.bits_of(&h.packer).unwrap_or(&none)))
                .collect(),
            missing: self.missing.clone(),
        }
    }
    /// What he echoes of these packets: whose slips a reader needs.
    pub fn echoed_in<'a>(
        &'a self,
        packets: &'a [Arc<Packet>],
    ) -> impl Iterator<Item = &'a PaymentId> {
        packets.iter().flat_map(move |p| {
            let ids = p.ids.iter().enumerate();
            ids.filter(move |(i, _)| self.echoes(p, *i))
                .map(|(_, id)| id)
        })
    }
    /// The packer's own word for his stream, to be shown to others.
    pub fn stream_proof(&self) -> Option<StreamProof> {
        let at = self.head_at(&self.vote().member)?;
        Some(StreamProof {
            signed: self.signed.clone(),
            head: *self.heads.get(at)?,
            at: u32::try_from(at).ok()?,
            path: merkle_path(&head_leaves(&self.heads), at).ok()?,
        })
    }
    pub fn heads(&self) -> &[Head] {
        &self.heads
    }
    pub fn head(&self, packer: &OwnerCommit) -> Option<&Head> {
        self.heads.get(self.head_at(packer)?)
    }
    fn head_at(&self, packer: &OwnerCommit) -> Option<usize> {
        self.heads.binary_search_by(|h| h.packer.cmp(packer)).ok()
    }
    /// What he has not echoed of this packer's stream.
    pub fn bits_of(&self, packer: &OwnerCommit) -> Option<&Left> {
        self.bits.get(self.head_at(packer)?)
    }
    /// Does he echo what stands at this place, below his head?
    pub(crate) fn echoes(&self, packet: &Packet, index: usize) -> bool {
        self.echoes_at(&packet.packer, packet.place(index))
    }
    pub(crate) fn echoes_at(&self, packer: &OwnerCommit, place: Option<u32>) -> bool {
        match (self.bits_of(packer), place) {
            (Some(b), Some(p)) => !b.has(p),
            _ => false,
        }
    }
}

/// "These are the first `count` packets of my stream", signed by the
/// packer with his vote. It stands alone: what else that vote says is not
/// looked at, for that would be the packer's fault and not the fault of
/// whoever shows this.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StreamProof {
    pub(crate) signed: SignedVote,
    pub(crate) head: Head,
    at: u32,
    path: Vec<Hash32>,
}
/// The same with everything checked but the seat.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SignedHead {
    epoch: Epoch,
    packer: OwnerCommit,
    count: u32,
    root: Hash32,
}
impl SignedHead {
    pub(crate) fn is(&self, epoch: Epoch, head: &Head) -> bool {
        self.epoch == epoch
            && self.packer == head.packer
            && self.count == head.count
            && self.root == head.root
    }
    pub(crate) fn of(epoch: Epoch, head: &Head) -> Self {
        Self {
            epoch,
            packer: head.packer,
            count: head.count,
            root: head.root,
        }
    }
}
impl StreamProof {
    /// `keys` of the packer.
    pub fn verify(
        &self,
        genesis: &GenesisHash,
        keys: &PublicKeys,
    ) -> bhram_core::Result<SignedHead> {
        self.verify_with(|v| v.check(genesis, keys))
    }
    pub(crate) fn verify_with(
        &self,
        check: impl Fn(&SignedVote) -> bhram_core::Result<()>,
    ) -> bhram_core::Result<SignedHead> {
        let v = &self.signed.vote;
        v.check_shape()?;
        let (n, at) = (v.heads.into(), self.at.into());
        let root = merkle_root_from_path(HEADS, n, at, &self.head.leaf(), &self.path)?;
        if root != v.heads_root || self.head.packer != v.member {
            return Err(CoreError::Rule("not the packer's word for this stream"));
        }
        check(&self.signed)?;
        Ok(SignedHead::of(v.epoch, &self.head))
    }
    pub fn packer(&self) -> &OwnerCommit {
        &self.head.packer
    }
    pub fn epoch(&self) -> Epoch {
        self.signed.vote.epoch
    }
}
impl Encode for StreamProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.signed.encode(out);
        self.head.encode(out);
        self.at.encode(out);
        put_list(out, &self.path);
    }
}
impl Decode for StreamProof {
    const MAX_BYTES: usize = SignedVote::MAX_BYTES + Head::MAX_BYTES + 8 + 32 * MAX_PATH;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            signed: Decode::decode(r)?,
            head: Decode::decode(r)?,
            at: r.u32()?,
            path: r.list(MAX_PATH, "merkle path")?,
        })
    }
}

/// Where a vote has a payment: stream head, path to the payment, and
/// that its bit is 0.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Opening {
    head: Head,
    head_at: u32,
    head_path: Vec<Hash32>,
    number: u32,
    first: u32,
    index: u32,
    count: u32,
    in_packet: Vec<Hash32>,
    in_stream: Vec<Hash32>,
    bit: Shown,
}
impl Opening {
    /// `packets` are the leaves of the packer's stream; `packet` is the
    /// one with the payment at place `index`.
    pub(crate) fn build(
        vote: &TrueVote,
        bits: &Bits,
        packets: &Tree,
        packet: &Packet,
        index: usize,
    ) -> Option<Self> {
        let head_at = vote.head_at(&packet.packer)?;
        let head = *vote.heads.get(head_at)?;
        let count = usize::try_from(head.count).ok()?;
        let number = usize::try_from(packet.number).ok()?;
        Some(Self {
            head,
            head_at: u32::try_from(head_at).ok()?,
            head_path: merkle_path(&head_leaves(&vote.heads), head_at).ok()?,
            number: packet.number,
            first: packet.first,
            index: u32::try_from(index).ok()?,
            count: u32::try_from(packet.ids.len()).ok()?,
            in_packet: merkle_path(&leaves(&packet.ids), index).ok()?,
            in_stream: packets.path(count, number)?,
            bit: bits.show(packet.place(index)?),
        })
    }
    fn place(&self) -> Option<u32> {
        self.first.checked_add(self.index)
    }
    /// Leaf of the packet with the payment.
    fn leaf(&self, epoch: Epoch, id: &PaymentId) -> bhram_core::Result<[u8; 32]> {
        let ids = merkle_root_from_path(
            IDS,
            self.count.into(),
            self.index.into(),
            &id.0 .0,
            &self.in_packet,
        )?;
        Ok(Packet::leaf_of(
            epoch,
            &self.head.packer,
            self.number,
            self.first,
            &ids,
        ))
    }
    /// `vote` echoes payment `id`. The signature of the vote is another
    /// matter, see [`SignedVote::check`].
    pub fn check(&self, vote: &Vote, id: &PaymentId) -> bhram_core::Result<()> {
        const NO: CoreError = CoreError::Rule("the vote does not echo the payment");
        let heads = merkle_root_from_path(
            HEADS,
            vote.heads.into(),
            self.head_at.into(),
            &self.head.leaf(),
            &self.head_path,
        )?;
        let root = merkle_root_from_path(
            STREAM,
            self.head.count.into(),
            self.number.into(),
            &self.leaf(vote.epoch, id)?,
            &self.in_stream,
        )?;
        let zero = |p| self.bit.is_zero(&self.head.open, p);
        if heads == vote.heads_root && root == self.head.root && self.place().is_some_and(zero) {
            Ok(())
        } else {
            Err(NO)
        }
    }
}
impl Encode for Opening {
    fn encode(&self, out: &mut Vec<u8>) {
        self.head.encode(out);
        self.head_at.encode(out);
        put_list(out, &self.head_path);
        self.number.encode(out);
        self.first.encode(out);
        self.index.encode(out);
        self.count.encode(out);
        put_list(out, &self.in_packet);
        put_list(out, &self.in_stream);
        self.bit.encode(out);
    }
}
impl Decode for Opening {
    const MAX_BYTES: usize = Head::MAX_BYTES + 20 + 3 * (4 + 32 * MAX_PATH) + Shown::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            head: Decode::decode(r)?,
            head_at: r.u32()?,
            head_path: r.list(MAX_PATH, "merkle path")?,
            number: r.u32()?,
            first: r.u32()?,
            index: r.u32()?,
            count: r.u32()?,
            in_packet: r.list(MAX_PATH, "merkle path")?,
            in_stream: r.list(MAX_PATH, "merkle path")?,
            bit: Decode::decode(r)?,
        })
    }
}

/// One vote opened for one payment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cover {
    pub signed: SignedVote,
    pub opening: Opening,
}
impl Encode for Cover {
    fn encode(&self, out: &mut Vec<u8>) {
        self.signed.encode(out);
        self.opening.encode(out);
    }
}
impl Decode for Cover {
    const MAX_BYTES: usize = SignedVote::MAX_BYTES + Opening::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            signed: Decode::decode(r)?,
            opening: Decode::decode(r)?,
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
/// Does the fork's leaf stand at this place of the stream?
pub(crate) fn stands(fork: &Fork, head: &Head, number: u32) -> bool {
    merkle_root_from_path(
        STREAM,
        head.count.into(),
        number.into(),
        &fork.leaf.0,
        &fork.path,
    )
    .is_ok_and(|r| r == head.root)
}
/// G3: the report does not echo payment `id`, which `echo` shows in
/// another vote. An honest member's streams only grow and his bits only
/// go from 1 to 0, so it is enough to look at the same place.
pub(crate) fn leaves_out(
    report: &TrueVote,
    id: &PaymentId,
    echo: &Opening,
    fork: &Option<Fork>,
) -> bool {
    let packer = &echo.head.packer;
    let (Some(head), Some(bits)) = (report.head(packer), report.bits_of(packer)) else {
        return true;
    };
    if head.count <= echo.number || echo.place().is_some_and(|p| bits.has(p)) {
        return true;
    }
    let (Some(fork), Ok(leaf)) = (fork, echo.leaf(report.vote().epoch, id)) else {
        return false;
    };
    let (count, at) = (head.count.into(), echo.number.into());
    fork.leaf.0 != leaf
        && merkle_root_from_path(STREAM, count, at, &fork.leaf.0, &fork.path)
            .is_ok_and(|r| r == head.root)
}
