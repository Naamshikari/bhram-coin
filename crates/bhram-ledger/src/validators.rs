//! Who votes, with what weight, and who leads. This module is the only
//! place that knows what a quorum is; it depends on nothing but
//! bhram-core and builds for wasm32.

use crate::error::{Error, Result};
use crate::params::MAX_VALIDATORS;
use bhram_core::hash::tagged_hash;
use bhram_core::{
    Commit, CoreError, Decode, Encode, GenesisHash, Hash32, OwnerCommit, PublicKeys, Reader, Vote,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Commitment to `keys`; the name votes use.
    pub id: OwnerCommit,
    pub keys: PublicKeys,
    pub weight: u64,
}

/// Sorted by id, 1 to 100 members, every weight above zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatorSet {
    members: Vec<Member>,
    total: u64,
    /// From the beacon, new with every epoch: nobody knew it when these
    /// members chose their keys. Decides who leads.
    seed: Hash32,
}

impl ValidatorSet {
    pub fn new(mut members: Vec<Member>, seed: Hash32) -> Result<Self> {
        members.sort_by_key(|m| m.id);
        let distinct = members
            .windows(2)
            .all(|w| matches!(w, [a, b] if a.id < b.id))
            && members.iter().all(|m| m.keys.commit() == m.id);
        if members.is_empty()
            || members.len() > MAX_VALIDATORS
            || !distinct
            || members.iter().any(|m| m.weight == 0)
        {
            return Err(Error::Genesis("validator set"));
        }
        let total = members
            .iter()
            .try_fold(0u64, |t, m| t.checked_add(m.weight))
            .ok_or(Error::Overflow)?;
        Ok(Self {
            members,
            total,
            seed,
        })
    }
    pub fn members(&self) -> &[Member] {
        &self.members
    }
    pub fn seed(&self) -> &Hash32 {
        &self.seed
    }
    pub fn total(&self) -> u64 {
        self.total
    }
    /// floor(2n/3) + 1 by weight, i.e. strictly more than two thirds.
    pub fn quorum(&self) -> u64 {
        (self.total as u128 * 2 / 3 + 1) as u64
    }
    pub fn get(&self, id: &OwnerCommit) -> Option<&Member> {
        self.members
            .binary_search_by(|m| m.id.cmp(id))
            .ok()
            .and_then(|i| self.members.get(i))
    }
    pub fn hash(&self) -> Hash32 {
        Hash32(tagged_hash("validator-set", &[&self.to_bytes()]))
    }

    /// Leader of a round. Every node computes the same answer without
    /// talking. Round 0 is drawn by weight; each further round draws
    /// again among those not yet tried, so f broken leaders cost at
    /// most f rounds.
    pub fn proposer(&self, genesis: &GenesisHash, height: u64, round: u32) -> &Member {
        let n = self.members.len();
        let cycle = round as usize / n.max(1);
        let mut left: Vec<&Member> = self.members.iter().collect();
        let mut total = self.total as u128;
        let mut pick = left.first().copied();
        for step in 0..=(round as usize % n.max(1)) {
            let h = tagged_hash(
                "proposer",
                &[
                    &genesis.0,
                    &self.seed.0,
                    &height.to_le_bytes(),
                    &(cycle as u64).to_le_bytes(),
                    &(step as u64).to_le_bytes(),
                ],
            );
            let mut wide = [0u8; 16];
            wide.iter_mut().zip(h).for_each(|(a, b)| *a = b);
            let mut at = u128::from_le_bytes(wide) % total.max(1);
            let mut found = 0;
            for (i, m) in left.iter().enumerate() {
                if at < m.weight as u128 {
                    found = i;
                    break;
                }
                at -= m.weight as u128;
            }
            let m = left.remove(found);
            total -= m.weight as u128;
            pick = Some(m);
        }
        // The set is never empty (checked in `new`, the only way in).
        pick.unwrap_or(&self.members[0])
    }

    pub fn verify_vote(&self, genesis: &GenesisHash, v: &Vote) -> Result<()> {
        let m = self.get(&v.validator).ok_or(Error::UnknownValidator)?;
        Ok(v.verify(genesis, &m.keys)?)
    }

    /// Members with a quorum of weight; the caller knows they are
    /// distinct.
    pub fn check_signers<'a>(&self, who: impl Iterator<Item = &'a OwnerCommit>) -> Result<()> {
        let mut weight = 0u64;
        for id in who {
            let m = self
                .get(id)
                .ok_or(Error::Commit("signer is not a validator"))?;
            weight = weight.checked_add(m.weight).ok_or(Error::Overflow)?;
        }
        if weight < self.quorum() {
            return Err(Error::Commit("less than a quorum"));
        }
        Ok(())
    }

    /// A commit is final when members holding a quorum of weight signed
    /// a precommit for exactly this block, height and round. Weight is
    /// counted first, so junk costs no signature work.
    pub fn verify_commit(&self, genesis: &GenesisHash, c: &Commit) -> Result<()> {
        self.check_signers(c.sigs.iter().map(|s| &s.validator))?;
        // Also refuses repeated or unsorted signers.
        c.verify_signatures(genesis, |id| self.get(id).map(|m| &m.keys))
            .map_err(|_| Error::Commit("bad signature"))?;
        Ok(())
    }
}

impl Encode for ValidatorSet {
    fn encode(&self, o: &mut Vec<u8>) {
        (self.members.len() as u32).encode(o);
        for m in &self.members {
            m.id.encode(o);
            m.keys.encode(o);
            m.weight.encode(o);
        }
        self.seed.encode(o);
    }
}
/// Canonical: exactly the bytes `encode` writes, and only sets `new`
/// accepts.
impl Decode for ValidatorSet {
    const MAX_BYTES: usize = 36 + MAX_VALIDATORS * (40 + PublicKeys::MAX_BYTES);
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let n = r.length(MAX_VALIDATORS, "validators")?;
        let mut members: Vec<Member> = Vec::new();
        for _ in 0..n {
            let m = Member {
                id: Decode::decode(r)?,
                keys: Decode::decode(r)?,
                weight: r.u64()?,
            };
            if members.last().is_some_and(|l| l.id >= m.id) {
                return Err(CoreError::Invalid("validator order"));
            }
            members.push(m);
        }
        Self::new(members, Decode::decode(r)?).map_err(|_| CoreError::Invalid("validator set"))
    }
}
