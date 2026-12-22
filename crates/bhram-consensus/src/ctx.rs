//! BHRAM types dressed as Malachite's `Context`.

use crate::wire::Sealed;
use arc_malachitebft_core_types as mc;
use bhram_core::{
    BlockHash, Encode, GenesisHash, HybridSig, OwnerCommit, PublicKeys, Vote, VoteKind,
};
use bhram_ledger::ValidatorSet;
use mc::{NilOrVal, Round, VoteType};
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Ctx {
    pub genesis: GenesisHash,
}

#[derive(Copy, Clone, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Height(pub u64);
impl fmt::Display for Height {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl mc::Height for Height {
    const ZERO: Self = Self(0);
    const INITIAL: Self = Self(1);
    fn increment_by(&self, n: u64) -> Self {
        Self(self.0.saturating_add(n))
    }
    fn decrement_by(&self, n: u64) -> Option<Self> {
        self.0.checked_sub(n).map(Self)
    }
    fn as_u64(&self) -> u64 {
        self.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Addr(pub OwnerCommit);
impl fmt::Display for Addr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl mc::Address for Addr {}

/// A whole block; its id is the header hash, which covers the body.
#[derive(Clone)]
pub struct Value {
    pub id: BlockHash,
    pub block: Arc<Sealed>,
}
impl Value {
    pub fn new(block: Arc<Sealed>) -> Self {
        Self {
            id: block.hash(),
            block,
        }
    }
}
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Block({})", self.id)
    }
}
impl PartialEq for Value {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}
impl Eq for Value {}
impl PartialOrd for Value {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Value {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.id.cmp(&o.id)
    }
}
impl mc::Value for Value {
    type Id = BlockHash;
    fn id(&self) -> BlockHash {
        self.id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoParts;
impl mc::ProposalPart<Ctx> for NoParts {
    fn is_first(&self) -> bool {
        true
    }
    fn is_last(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub height: Height,
    pub round: Round,
    pub value: Value,
    pub pol_round: Round,
    pub from: Addr,
}
impl mc::Proposal<Ctx> for Proposal {
    fn height(&self) -> Height {
        self.height
    }
    fn round(&self) -> Round {
        self.round
    }
    fn value(&self) -> &Value {
        &self.value
    }
    fn take_value(self) -> Value {
        self.value
    }
    fn pol_round(&self) -> Round {
        self.pol_round
    }
    fn validator_address(&self) -> &Addr {
        &self.from
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ballot {
    pub kind: VoteType,
    pub height: Height,
    pub round: Round,
    pub value: NilOrVal<BlockHash>,
    pub from: Addr,
}
impl mc::Vote<Ctx> for Ballot {
    fn height(&self) -> Height {
        self.height
    }
    fn round(&self) -> Round {
        self.round
    }
    fn value(&self) -> &NilOrVal<BlockHash> {
        &self.value
    }
    fn take_value(self) -> NilOrVal<BlockHash> {
        self.value
    }
    fn vote_type(&self) -> VoteType {
        self.kind
    }
    fn validator_address(&self) -> &Addr {
        &self.from
    }
    // Vote extensions are not used: the policy is always `Disabled`.
    fn extension(&self) -> Option<&mc::SignedExtension<Ctx>> {
        None
    }
    fn take_extension(&mut self) -> Option<mc::SignedExtension<Ctx>> {
        None
    }
    fn extend(self, _: mc::SignedExtension<Ctx>) -> Self {
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key(pub PublicKeys);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Val {
    pub id: Addr,
    pub key: Key,
    pub weight: u64,
}
impl mc::Validator<Ctx> for Val {
    fn address(&self) -> &Addr {
        &self.id
    }
    fn public_key(&self) -> &Key {
        &self.key
    }
    fn voting_power(&self) -> u64 {
        self.weight
    }
}

/// The ledger's set, plus the same members in the form Malachite wants
/// references to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub inner: Arc<ValidatorSet>,
    vals: Arc<Vec<Val>>,
}
impl Set {
    pub fn new(inner: Arc<ValidatorSet>) -> Self {
        let vals = inner
            .members()
            .iter()
            .map(|m| Val {
                id: Addr(m.id),
                key: Key(m.keys.clone()),
                weight: m.weight,
            })
            .collect();
        Self {
            inner,
            vals: Arc::new(vals),
        }
    }
}
impl mc::ValidatorSet<Ctx> for Set {
    fn count(&self) -> usize {
        self.vals.len()
    }
    fn total_voting_power(&self) -> u64 {
        self.inner.total()
    }
    fn get_by_address(&self, a: &Addr) -> Option<&Val> {
        self.vals
            .binary_search_by(|v| v.id.cmp(a))
            .ok()
            .and_then(|i| self.vals.get(i))
    }
    fn get_by_index(&self, i: usize) -> Option<&Val> {
        self.vals.get(i)
    }
}

/// Both halves, always. Ordered by bytes because Malachite asks for an
/// order; nothing depends on which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sig(pub HybridSig);
impl PartialOrd for Sig {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Sig {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.to_bytes().cmp(&o.0.to_bytes())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hybrid;
impl mc::SigningScheme for Hybrid {
    type DecodingError = bhram_core::CoreError;
    type Signature = Sig;
    type PublicKey = Key;
    /// Private keys never enter the state machine; see `app::Signer`.
    type PrivateKey = ();
    fn decode_signature(b: &[u8]) -> Result<Sig, Self::DecodingError> {
        bhram_core::Decode::from_bytes(b).map(Sig)
    }
    fn encode_signature(s: &Sig) -> Vec<u8> {
        s.0.to_bytes()
    }
    fn decode_public_key(b: &[u8]) -> Result<Key, Self::DecodingError> {
        bhram_core::Decode::from_bytes(b).map(Key)
    }
    fn encode_public_key(k: &Key) -> Vec<u8> {
        k.0.to_bytes()
    }
}

impl mc::Context for Ctx {
    type Address = Addr;
    type Height = Height;
    type ProposalPart = NoParts;
    type Proposal = Proposal;
    type Validator = Val;
    type ValidatorSet = Set;
    type Timeouts = mc::LinearTimeouts;
    type Value = Value;
    type Vote = Ballot;
    type Extension = ();
    type SigningScheme = Hybrid;

    fn select_proposer<'a>(&self, set: &'a Set, height: Height, round: Round) -> &'a Val {
        let p = set
            .inner
            .proposer(&self.genesis, height.0, round.as_u32().unwrap_or(0));
        // The proposer is a member of the same set, and a set is never
        // empty.
        mc::ValidatorSet::get_by_address(set, &Addr(p.id)).unwrap_or(&set.vals[0])
    }
    fn new_proposal(
        &self,
        height: Height,
        round: Round,
        value: Value,
        pol_round: Round,
        from: Addr,
    ) -> Proposal {
        Proposal {
            height,
            round,
            value,
            pol_round,
            from,
        }
    }
    fn new_prevote(
        &self,
        height: Height,
        round: Round,
        value: NilOrVal<BlockHash>,
        from: Addr,
    ) -> Ballot {
        Ballot {
            kind: VoteType::Prevote,
            height,
            round,
            value,
            from,
        }
    }
    fn new_precommit(
        &self,
        height: Height,
        round: Round,
        value: NilOrVal<BlockHash>,
        from: Addr,
    ) -> Ballot {
        Ballot {
            kind: VoteType::Precommit,
            height,
            round,
            value,
            from,
        }
    }
}

// ---- to and from the wire form in bhram-core ----

pub fn round(r: u32) -> Round {
    Round::new(r)
}
pub fn opt_round(r: Option<u32>) -> Round {
    r.map_or(Round::Nil, Round::new)
}

pub fn ballot_to_vote(b: &Ballot, sig: &Sig) -> Option<Vote> {
    Some(Vote {
        kind: match b.kind {
            VoteType::Prevote => VoteKind::Prevote,
            VoteType::Precommit => VoteKind::Precommit,
        },
        height: b.height.0,
        round: b.round.as_u32()?,
        block: match b.value {
            NilOrVal::Nil => None,
            NilOrVal::Val(v) => Some(v),
        },
        pol_round: None,
        validator: b.from.0,
        sig: sig.0.clone(),
    })
}
pub fn proposal_to_vote(p: &Proposal, sig: &Sig) -> Option<Vote> {
    Some(Vote {
        kind: VoteKind::Proposal,
        height: p.height.0,
        round: p.round.as_u32()?,
        block: Some(p.value.id),
        pol_round: p.pol_round.as_u32(),
        validator: p.from.0,
        sig: sig.0.clone(),
    })
}
/// `None` for a proposal, which needs its block.
pub fn vote_to_ballot(v: &Vote) -> Option<mc::SignedVote<Ctx>> {
    let kind = match v.kind {
        VoteKind::Prevote => VoteType::Prevote,
        VoteKind::Precommit => VoteType::Precommit,
        VoteKind::Proposal => return None,
    };
    let b = Ballot {
        kind,
        height: Height(v.height),
        round: round(v.round),
        value: v.block.map_or(NilOrVal::Nil, NilOrVal::Val),
        from: Addr(v.validator),
    };
    Some(mc::SignedMessage::new(b, Sig(v.sig.clone())))
}
pub fn vote_to_proposal(v: &Vote, block: Arc<Sealed>) -> Option<mc::SignedProposal<Ctx>> {
    let value = Value::new(block);
    if v.kind != VoteKind::Proposal || v.block != Some(value.id) {
        return None;
    }
    let p = Proposal {
        height: Height(v.height),
        round: round(v.round),
        value,
        pol_round: opt_round(v.pol_round),
        from: Addr(v.validator),
    };
    Some(mc::SignedMessage::new(p, Sig(v.sig.clone())))
}
