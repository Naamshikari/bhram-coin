//! The copy proof (owner's point 1): two signatures of one phone over
//! the same note, at the same place in its history, to two different
//! receivers. Nothing less is a proof. Not a failed payment, not a
//! warning, not a wrong clock, not two signatures to the same receiver.
//!
//! Why this is enough to catch every copy: take two histories of one
//! note that end with different holders. Go through both from the start.
//! The first place where the receivers differ was signed by the same
//! phone in both, at the same index. If they never differ, one history
//! is just the longer version of the other, and its last holder either
//! did not know yet or claimed on chain as well, which is a hop to the
//! chain and therefore the same offence.

use crate::error::{ensure, Error, Result};
use crate::types::*;
use bhram_core::encoding::put_length;
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, GenesisHash, Hash32, OwnerCommit, Reader};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// In canonical order, so one offence by one pair has one encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyProof {
    a: SignedHop,
    b: SignedHop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offence {
    /// The phone that signed twice.
    pub device: OwnerCommit,
    pub note: Hash32,
    pub index: u8,
}

fn conflict(a: &Hop, b: &Hop) -> Result<()> {
    ensure(
        a.note == b.note && a.index == b.index,
        "the hops are about different things",
    )?;
    ensure(
        a.to.receiver() != b.to.receiver(),
        "both hops go to the same receiver; that is not a copy",
    )
}

impl CopyProof {
    pub fn new(a: SignedHop, b: SignedHop) -> Result<Self> {
        conflict(&a.hop, &b.hop)?;
        ensure(a.keys == b.keys, "signed by different phones")?;
        let (a, b) = if a.hop.to_bytes() < b.hop.to_bytes() {
            (a, b)
        } else {
            (b, a)
        };
        Ok(Self { a, b })
    }
    pub fn offence(&self) -> Offence {
        Offence {
            device: self.a.signer(),
            note: self.a.hop.note,
            index: self.a.hop.index,
        }
    }
    pub fn hops(&self) -> [&SignedHop; 2] {
        [&self.a, &self.b]
    }
    /// The bonds named in the two hops.
    pub fn lots(&self) -> Vec<Hash32> {
        let mut lots: Vec<Hash32> = self.hops().iter().filter_map(|s| s.hop.to.lot()).collect();
        lots.dedup();
        lots
    }
    /// `chip` is the chip key registered for this phone, if any. If there
    /// is one, both hops need its signature too: a thief who only copied
    /// the software keys cannot get the owner convicted.
    pub fn verify(&self, genesis: &GenesisHash, chip: Option<&ChipKey>) -> Result<Offence> {
        conflict(&self.a.hop, &self.b.hop)?;
        self.a.verify(genesis, chip)?;
        self.b.verify(genesis, chip)?;
        Ok(self.offence())
    }
}
impl Encode for CopyProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.a.encode(o);
        self.b.encode(o);
    }
}
impl Decode for CopyProof {
    const MAX_BYTES: usize = 2 * SignedHop::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let (a, b) = (SignedHop::decode(r)?, SignedHop::decode(r)?);
        let bad = CoreError::Rule("not a copy proof");
        if a.hop.to_bytes() >= b.hop.to_bytes() || a.keys != b.keys {
            return Err(bad);
        }
        conflict(&a.hop, &b.hop).map_err(|_| bad)?;
        Ok(Self { a, b })
    }
}

/// A copy proof that phones pass on. The lot ties the phone key to the
/// wallet, and since the lot is a real bond on chain, flooding phones
/// with flags costs a bond per flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    pub proof: CopyProof,
    pub lot: ProvenLot,
}
impl Flag {
    pub fn owner(&self) -> OwnerCommit {
        self.lot.lot.owner
    }
    pub fn id(&self) -> Hash32 {
        let o = self.proof.offence();
        Hash32(tagged_hash(
            "offline/flag",
            &[&o.device.0, &o.note.0, &[o.index]],
        ))
    }
    pub fn verify(&self, genesis: &GenesisHash, anchor: &dyn Anchor) -> Result<Offence> {
        let lot = &self.lot.lot;
        ensure(
            self.proof.lots().contains(&lot.id) && lot.device == self.proof.offence().device,
            "the bond is not the copier's",
        )?;
        anchor.check(&self.lot)?;
        self.proof.verify(genesis, lot.chip.as_ref())
    }
}
impl Encode for Flag {
    fn encode(&self, o: &mut Vec<u8>) {
        self.proof.encode(o);
        self.lot.encode(o);
    }
}
impl Decode for Flag {
    const MAX_BYTES: usize = CopyProof::MAX_BYTES + ProvenLot::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            proof: Decode::decode(r)?,
            lot: Decode::decode(r)?,
        })
    }
}

/// Full flags kept for passing on.
pub const MAX_FULL_FLAGS: usize = 128;
/// Bytes of full flags kept.
pub const MAX_FLAG_BYTES: usize = 16 * 1024 * 1024;
/// Names remembered from gossip.
pub const MAX_GOSSIP_NAMES: usize = 65_536;
/// Names from the chain itself. When the chain has more, the phone can
/// no longer hold them all and [`FlagStore::sync`] says so.
pub const MAX_CHAIN_NAMES: usize = 1_000_000;
/// Flags handed over in one meeting.
pub const MAX_PER_MEETING: usize = 16;

/// Who a phone knows to be a copier.
#[derive(Default)]
pub struct FlagStore {
    chain: BTreeSet<OwnerCommit>,
    names: BTreeSet<OwnerCommit>,
    order: VecDeque<(OwnerCommit, OwnerCommit)>,
    full: BTreeMap<Hash32, (Flag, usize)>,
    full_order: VecDeque<Hash32>,
    bytes: usize,
}
impl FlagStore {
    pub fn is_flagged(&self, who: &OwnerCommit) -> bool {
        self.chain.contains(who) || self.names.contains(who)
    }
    /// The complete list from the chain after a sync. Gossiped flags the
    /// chain already has are dropped from the passing-on list.
    pub fn sync(&mut self, flagged: impl IntoIterator<Item = OwnerCommit>) -> Result<()> {
        for f in flagged {
            if self.chain.len() >= MAX_CHAIN_NAMES && !self.chain.contains(&f) {
                return Err(Error::Rule("too many flagged wallets for this phone"));
            }
            self.chain.insert(f);
        }
        let done: Vec<Hash32> = self
            .full
            .iter()
            .filter(|(_, (f, _))| self.chain.contains(&f.owner()))
            .map(|(id, _)| *id)
            .collect();
        for id in done {
            self.forget(&id);
        }
        Ok(())
    }
    fn forget(&mut self, id: &Hash32) {
        if let Some((_, n)) = self.full.remove(id) {
            self.bytes = self.bytes.saturating_sub(n);
            self.full_order.retain(|x| x != id);
        }
    }
    /// Check and keep a flag from anywhere. `Ok(false)` if the wallet was
    /// known already; then no signature is checked.
    pub fn learn(
        &mut self,
        genesis: &GenesisHash,
        anchor: &dyn Anchor,
        flag: Flag,
    ) -> Result<bool> {
        if self.is_flagged(&flag.owner()) {
            return Ok(false);
        }
        let offence = flag.verify(genesis, anchor)?;
        let owner = flag.owner();
        while self.order.len() >= MAX_GOSSIP_NAMES {
            if let Some((o, d)) = self.order.pop_front() {
                self.names.remove(&o);
                self.names.remove(&d);
            }
        }
        self.names.insert(owner);
        self.names.insert(offence.device);
        self.order.push_back((owner, offence.device));
        let (id, size) = (flag.id(), flag.to_bytes().len());
        self.full.insert(id, (flag, size));
        self.full_order.push_back(id);
        self.bytes = self.bytes.saturating_add(size);
        while self.full.len() > MAX_FULL_FLAGS || self.bytes > MAX_FLAG_BYTES {
            let Some(old) = self.full_order.front().copied() else {
                break;
            };
            self.forget(&old);
        }
        Ok(true)
    }
    /// Ids to offer another phone, newest first.
    pub fn offer(&self) -> Vec<Hash32> {
        self.full_order.iter().rev().copied().collect()
    }
    /// Full flags the other phone lacks.
    pub fn missing_from(&self, theirs: &[Hash32]) -> Vec<&Flag> {
        let theirs: BTreeSet<&Hash32> = theirs.iter().collect();
        self.full_order
            .iter()
            .rev()
            .filter(|id| !theirs.contains(id))
            .filter_map(|id| self.full.get(id).map(|(f, _)| f))
            .take(MAX_PER_MEETING)
            .collect()
    }
    pub fn full_len(&self) -> usize {
        self.full.len()
    }
}
/// For the phone's own storage. What is read back is not checked again,
/// so never decode a store somebody else sent; single flags from others
/// go through [`FlagStore::learn`].
impl Encode for FlagStore {
    fn encode(&self, o: &mut Vec<u8>) {
        put_length(o, self.chain.len());
        for w in &self.chain {
            w.encode(o);
        }
        put_length(o, self.order.len());
        for (owner, device) in &self.order {
            owner.encode(o);
            device.encode(o);
        }
        put_length(o, self.full_order.len());
        for id in &self.full_order {
            if let Some((flag, _)) = self.full.get(id) {
                flag.encode(o);
            }
        }
    }
}
impl Decode for FlagStore {
    const MAX_BYTES: usize = 12 + MAX_CHAIN_NAMES * 32 + MAX_GOSSIP_NAMES * 64 + MAX_FLAG_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let bad = CoreError::Invalid("flag store");
        let mut s = Self::default();
        for _ in 0..r.length(MAX_CHAIN_NAMES, "flagged names")? {
            let name: OwnerCommit = Decode::decode(r)?;
            if s.chain.last().is_some_and(|l| *l >= name) {
                return Err(bad);
            }
            s.chain.insert(name);
        }
        for _ in 0..r.length(MAX_GOSSIP_NAMES, "flagged names")? {
            let pair: (OwnerCommit, OwnerCommit) = (Decode::decode(r)?, Decode::decode(r)?);
            s.names.extend([pair.0, pair.1]);
            s.order.push_back(pair);
        }
        for _ in 0..r.length(MAX_FULL_FLAGS, "flags")? {
            let before = r.remaining();
            let flag = Flag::decode(r)?;
            let size = before.saturating_sub(r.remaining());
            s.bytes = s.bytes.saturating_add(size);
            let id = flag.id();
            if s.bytes > MAX_FLAG_BYTES || s.full.insert(id, (flag, size)).is_some() {
                return Err(bad);
            }
            s.full_order.push_back(id);
        }
        Ok(s)
    }
}
