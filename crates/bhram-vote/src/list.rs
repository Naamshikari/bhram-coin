//! Member lists and their changes.

use crate::types::{Epoch, MAX_MEMBERS};
use alloc::{collections::BTreeSet, vec::Vec};
use bhram_core::encoding::put_list;
use bhram_core::hash::tagged_hash;
use bhram_core::{
    CoreError, Decode, Encode, GenesisHash, Hash32, HybridSig, KeyPair, OwnerCommit, PublicKeys,
    Reader, SigPurpose,
};

/// One seat: who owns the bond, which key votes, how much it weighs. In
/// votes and counts a member *is* his vote key: a new key after a lost
/// disk is a new member (M4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Member {
    pub bond: OwnerCommit,
    pub vote_key: OwnerCommit,
    /// Bonded micro-BHRAM, above zero.
    pub weight: u64,
}
impl Encode for Member {
    fn encode(&self, out: &mut Vec<u8>) {
        self.bond.encode(out);
        self.vote_key.encode(out);
        self.weight.encode(out);
    }
}
impl Decode for Member {
    const MAX_BYTES: usize = 72;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            bond: Decode::decode(r)?,
            vote_key: Decode::decode(r)?,
            weight: r.u64()?,
        })
    }
}

/// Members and bonds of one epoch, sorted by vote key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MemberList {
    members: Vec<Member>,
    total: u128,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListError {
    Nobody,
    /// More than [`MAX_MEMBERS`]. Such lists need counting by sample,
    /// which this version does not have.
    TooMany,
    NoWeight,
    /// Two seats with one bond or one vote key.
    Twice,
    /// This bond has no seat.
    Unknown,
    /// M4: this vote key was used before. A new key must be new.
    OldKey,
}

/// What a record changes in the list of the epoch after the next.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Join(Member),
    /// The bond goes, also when it was taken for an offence (S6).
    Leave {
        bond: OwnerCommit,
    },
    Weight {
        bond: OwnerCommit,
        weight: u64,
    },
    /// M4. Made by [`NewKey::verify`] only.
    Key(NewKeyOk),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NewKeyOk(NewKey);

/// M4: a member gives up his vote key and enters a new one, signed with
/// his bond key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NewKey {
    pub bond: OwnerCommit,
    pub old: OwnerCommit,
    pub new: OwnerCommit,
}
impl NewKey {
    fn digest(&self, genesis: &GenesisHash) -> [u8; 32] {
        tagged_hash(
            "vote-new-key",
            &[&genesis.0, &self.bond.0, &self.old.0, &self.new.0],
        )
    }
    pub fn sign(&self, genesis: &GenesisHash, bond: &KeyPair) -> bhram_core::Result<HybridSig> {
        if bond.commit() != self.bond {
            return Err(CoreError::Rule("not the bond key"));
        }
        bond.sign(SigPurpose::Bond, &self.digest(genesis))
    }
    pub fn verify(
        self,
        genesis: &GenesisHash,
        bond: &PublicKeys,
        sig: &HybridSig,
    ) -> bhram_core::Result<Change> {
        if bond.commit() != self.bond {
            return Err(CoreError::BadSignature);
        }
        bond.verify(SigPurpose::Bond, &self.digest(genesis), sig)?;
        Ok(Change::Key(NewKeyOk(self)))
    }
}
impl Encode for NewKey {
    fn encode(&self, out: &mut Vec<u8>) {
        self.bond.encode(out);
        self.old.encode(out);
        self.new.encode(out);
    }
}
impl Decode for NewKey {
    const MAX_BYTES: usize = 96;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            bond: Decode::decode(r)?,
            old: Decode::decode(r)?,
            new: Decode::decode(r)?,
        })
    }
}

impl MemberList {
    pub fn new(members: Vec<Member>) -> Result<Self, ListError> {
        if members.len() > MAX_MEMBERS {
            return Err(ListError::TooMany);
        }
        Self::of_any_size(members)
    }
    /// Longer lists, to study them in the simulator only.
    #[cfg(any(test, feature = "sim"))]
    pub fn simulated(members: Vec<Member>) -> Result<Self, ListError> {
        Self::of_any_size(members)
    }
    fn of_any_size(mut members: Vec<Member>) -> Result<Self, ListError> {
        if members.is_empty() {
            return Err(ListError::Nobody);
        }
        if members.iter().any(|m| m.weight == 0) {
            return Err(ListError::NoWeight);
        }
        members.sort_by_key(|m| m.vote_key);
        let keys: BTreeSet<_> = members.iter().map(|m| m.vote_key).collect();
        let bonds: BTreeSet<_> = members.iter().map(|m| m.bond).collect();
        if keys.len() != members.len() || bonds.len() != members.len() {
            return Err(ListError::Twice);
        }
        let total = members
            .iter()
            .fold(0u128, |a, m| a.saturating_add(m.weight.into()));
        Ok(Self { members, total })
    }
    pub fn members(&self) -> &[Member] {
        &self.members
    }
    /// Zero for somebody who is not in the list.
    pub fn weight(&self, vote_key: &OwnerCommit) -> u64 {
        self.members
            .binary_search_by(|m| m.vote_key.cmp(vote_key))
            .ok()
            .and_then(|i| self.members.get(i))
            .map_or(0, |m| m.weight)
    }
    /// Bond and weight behind a vote key.
    pub fn seat(&self, vote_key: &OwnerCommit) -> Option<&Member> {
        let find = |m: &Member| m.vote_key.cmp(vote_key);
        self.members.get(self.members.binary_search_by(find).ok()?)
    }
    pub fn has(&self, vote_key: &OwnerCommit) -> bool {
        self.weight(vote_key) > 0
    }
    pub fn total(&self) -> u128 {
        self.total
    }
    pub fn weigh<'a>(&self, keys: impl IntoIterator<Item = &'a OwnerCommit>) -> u128 {
        keys.into_iter()
            .fold(0u128, |a, k| a.saturating_add(self.weight(k).into()))
    }
    /// More than two thirds of all bonds, silent and crooked ones
    /// counted in the whole.
    pub fn is_quorum(&self, weight: u128) -> bool {
        // At most MAX_MEMBERS * u64::MAX, far below u128.
        weight.saturating_mul(3) > self.total.saturating_mul(2)
    }
    /// More than a third: at least one honest member, by A1.
    pub fn has_honest(&self, weight: u128) -> bool {
        weight.saturating_mul(3) > self.total
    }
    pub fn root(&self) -> Hash32 {
        Hash32(tagged_hash("vote-members", &[&self.to_bytes()]))
    }
    /// The list after `changes`. `used` holds every vote key ever seen;
    /// `new` gets the ones that come in.
    pub(crate) fn changed(
        &self,
        changes: &[Change],
        used: &BTreeSet<OwnerCommit>,
        new: &mut BTreeSet<OwnerCommit>,
    ) -> Result<Self, ListError> {
        let mut members = self.members.clone();
        let find = |members: &[Member], bond: &OwnerCommit| {
            members
                .iter()
                .position(|m| m.bond == *bond)
                .ok_or(ListError::Unknown)
        };
        for c in changes {
            match c {
                Change::Join(m) => {
                    if used.contains(&m.vote_key) || !new.insert(m.vote_key) {
                        return Err(ListError::OldKey);
                    }
                    members.push(*m);
                }
                Change::Leave { bond } => {
                    let at = find(&members, bond)?;
                    members.remove(at);
                }
                Change::Weight { bond, weight } => {
                    let at = find(&members, bond)?;
                    if let Some(m) = members.get_mut(at) {
                        m.weight = *weight;
                    }
                }
                Change::Key(NewKeyOk(k)) => {
                    let at = find(&members, &k.bond)?;
                    if used.contains(&k.new) || !new.insert(k.new) {
                        return Err(ListError::OldKey);
                    }
                    match members.get_mut(at) {
                        Some(m) if m.vote_key == k.old => m.vote_key = k.new,
                        _ => return Err(ListError::Unknown),
                    }
                }
            }
        }
        Self::new(members)
    }
}

impl Encode for MemberList {
    fn encode(&self, out: &mut Vec<u8>) {
        put_list(out, &self.members);
    }
}
impl Decode for MemberList {
    const MAX_BYTES: usize = 4 + MAX_MEMBERS * Member::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let members: Vec<Member> = r.list(MAX_MEMBERS, "members")?;
        let list = Self::new(members.clone()).map_err(|_| CoreError::Invalid("member list"))?;
        if list.members != members {
            return Err(CoreError::Invalid("order"));
        }
        Ok(list)
    }
}

/// First epoch in which a change booked in record `record` counts.
pub fn counts_from(record: Epoch) -> Epoch {
    record.saturating_add(2)
}
