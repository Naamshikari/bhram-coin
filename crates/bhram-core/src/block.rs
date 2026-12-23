//! Blocks, votes and commits. How many votes make a quorum, and who may
//! vote, is decided by the ledger and consensus crates.

use crate::encoding::{put_list, put_option, Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, BlockHash, GenesisHash, Hash32, OwnerCommit, TxHash};
use crate::keys::{HybridSig, KeyPair, KeyRole, PublicKeys, SigPurpose};
use crate::lock::strictly_ascending;
use crate::merkle::{body_root, tx_root, TxProof};
use crate::params::*;
use crate::tx::Tx;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockHeader {
    pub genesis: GenesisHash,
    pub height: u64,
    pub parent: BlockHash,
    /// Unix milliseconds; the only clock the ledger knows.
    pub time_ms: u64,
    pub proposer: OwnerCommit,
    /// [`Block::body_hash`] of the parent commit and the transactions.
    pub body: Hash32,
    /// [`Block::tx_root`] of the same transactions.
    pub tx_root: Hash32,
    /// Ledger state after this block.
    pub state_root: Hash32,
    /// Validator set for the next height.
    pub next_validators: Hash32,
    /// The proposer's element of its leader chain for this height: its
    /// share of the randomness. Checked by the ledger with
    /// [`crate::LeaderChain::verify`].
    pub reveal: Hash32,
}

/// Closes a vote epoch. The reports, counts and the body it names do not
/// stand in the block: nobody votes for the block without having them, and
/// everybody else needs the body only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordNote {
    /// The epoch it closes.
    pub epoch: u64,
    /// Members whose reports it rests on, strictly ascending by vote key.
    pub reporters: Vec<OwnerCommit>,
    /// Merkle root of those reports, in the same order.
    pub reports: Hash32,
    /// Hash of what follows from them.
    pub body: Hash32,
}
impl Encode for RecordNote {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        put_list(out, &self.reporters);
        self.reports.encode(out);
        self.body.encode(out);
    }
}
impl Decode for RecordNote {
    const MAX_BYTES: usize = 8 + 4 + 32 * MAX_VALIDATORS + 64;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            epoch: r.u64()?,
            reporters: r.list(MAX_VALIDATORS, "reporters")?,
            reports: Decode::decode(r)?,
            body: Decode::decode(r)?,
        })
    }
}
impl BlockHeader {
    pub fn hash(&self) -> BlockHash {
        BlockHash(tagged_hash("block", &[&self.to_bytes()]))
    }
}
impl Encode for BlockHeader {
    fn encode(&self, out: &mut Vec<u8>) {
        PROTOCOL_VERSION.encode(out);
        self.genesis.encode(out);
        self.height.encode(out);
        self.parent.encode(out);
        self.time_ms.encode(out);
        self.proposer.encode(out);
        self.body.encode(out);
        self.tx_root.encode(out);
        self.state_root.encode(out);
        self.next_validators.encode(out);
        self.reveal.encode(out);
    }
}
impl Decode for BlockHeader {
    const MAX_BYTES: usize = 2 + 8 + 8 + 8 * 32;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        if r.u16()? != PROTOCOL_VERSION {
            return Err(CoreError::Invalid("block version"));
        }
        Ok(Self {
            genesis: Decode::decode(r)?,
            height: r.u64()?,
            parent: Decode::decode(r)?,
            time_ms: r.u64()?,
            proposer: Decode::decode(r)?,
            body: Decode::decode(r)?,
            tx_root: Decode::decode(r)?,
            state_root: Decode::decode(r)?,
            next_validators: Decode::decode(r)?,
            reveal: Decode::decode(r)?,
        })
    }
}

/// Decoding refuses a block whose header does not match its contents.
///
/// The signatures that finalised the parent are not part of the block,
/// only their hash is. They travel beside it as [`CommitSigs`] and can be
/// deleted later without changing any block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub header: BlockHeader,
    /// What finalised the parent; `None` only in block 1.
    pub parent_commit: Option<ParentCommit>,
    /// Closes a vote epoch.
    pub record: Option<RecordNote>,
    pub txs: Vec<Tx>,
}
impl Block {
    pub fn hash(&self) -> BlockHash {
        self.header.hash()
    }
    pub fn body_hash(
        parent_commit: &Option<ParentCommit>,
        record: &Option<RecordNote>,
        txs: &[Tx],
    ) -> Hash32 {
        body_root(&Self::body_bytes(parent_commit, record, txs))
    }
    /// What the body commits to: the parent commit, the record and each
    /// transaction's [`Tx::committed_bytes`], in which a module proof
    /// stands as its hash. [`crate::BodyProof`] proves pieces of it, so
    /// duty answers still work after raw proofs were dropped.
    pub fn body_bytes(
        parent_commit: &Option<ParentCommit>,
        record: &Option<RecordNote>,
        txs: &[Tx],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        put_option(&mut out, parent_commit);
        put_option(&mut out, record);
        u32::try_from(txs.len())
            .unwrap_or(u32::MAX)
            .encode(&mut out);
        for tx in txs {
            out.extend_from_slice(&tx.committed_bytes());
        }
        out
    }
    /// The same block with every raw module proof replaced by its hash.
    /// Same id, header and body; only for serving history, since no
    /// ledger can apply it.
    pub fn pruned(&self) -> Self {
        let mut b = self.clone();
        for tx in &mut b.txs {
            tx.proof = tx.proof.pruned();
        }
        b
    }
    pub fn tx_root(txs: &[Tx]) -> Hash32 {
        tx_root(&Self::ids(txs))
    }
    fn ids(txs: &[Tx]) -> Vec<TxHash> {
        txs.iter().map(Tx::hash).collect()
    }
    /// Proof for wallets that transaction `index` is in this block; they
    /// check it with [`TxProof::verify`] against the header's `tx_root`.
    pub fn prove_tx(&self, index: u32) -> Result<TxProof> {
        TxProof::build(&Self::ids(&self.txs), index)
    }
    /// The parent's complete commit, if `sigs` are the very signatures
    /// this block names. They are not verified here: that is
    /// [`Commit::verify_signatures`], with the validators' keys.
    pub fn check_parent_sigs(&self, sigs: &CommitSigs) -> Result<Commit> {
        self.parent_commit
            .as_ref()
            .ok_or(CoreError::Rule("this block has no parent commit"))?
            .join(sigs)
    }
    /// Header, commit and transactions belong together. Whether the
    /// commit has a quorum and the transactions apply is the ledger's.
    pub fn check_shape(&self) -> Result<()> {
        let rule = |ok: bool, why| {
            if ok {
                Ok(())
            } else {
                Err(CoreError::Rule(why))
            }
        };
        if self.txs.len() > MAX_BLOCK_TXS {
            return Err(CoreError::TooLarge("block"));
        }
        rule(self.header.height > 0, "block height 0 is genesis")?;
        rule(
            self.header.body == Self::body_hash(&self.parent_commit, &self.record, &self.record, &self.txs)
                && self.header.tx_root == Self::tx_root(&self.txs),
            "block body does not match its header",
        )?;
        match &self.parent_commit {
            None => rule(self.header.height == 1, "parent commit is missing"),
            Some(c) => rule(
                c.block == self.header.parent
                    && c.height > 0
                    && c.height.checked_add(1) == Some(self.header.height),
                "parent commit is for another block",
            ),
        }
    }
}
impl Encode for Block {
    fn encode(&self, out: &mut Vec<u8>) {
        self.header.encode(out);
        put_option(out, &self.parent_commit);
        put_option(out, &self.record);
        put_list(out, &self.txs);
    }
}
impl Decode for Block {
    const MAX_BYTES: usize = MAX_BLOCK_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let block = Self {
            header: Decode::decode(r)?,
            parent_commit: r.option()?,
            record: r.option()?,
            txs: r.list(MAX_BLOCK_TXS, "transactions")?,
        };
        block.check_shape()?;
        Ok(block)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum VoteKind {
    Proposal = 0,
    Prevote = 1,
    Precommit = 2,
}
impl VoteKind {
    fn purpose(self) -> SigPurpose {
        match self {
            Self::Proposal => SigPurpose::Proposal,
            Self::Prevote => SigPurpose::Prevote,
            Self::Precommit => SigPurpose::Precommit,
        }
    }
}

/// One validator's signed consensus message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vote {
    pub kind: VoteKind,
    pub height: u64,
    pub round: u32,
    /// `None` is a nil vote; a proposal always names a block.
    pub block: Option<BlockHash>,
    /// Proposals only: the earlier round whose prevotes support this
    /// block again.
    pub pol_round: Option<u32>,
    pub validator: OwnerCommit,
    pub sig: HybridSig,
}

/// The only definition of what a consensus signature covers. The kind is
/// in the signature purpose.
fn vote_digest(
    genesis: &GenesisHash,
    height: u64,
    round: u32,
    block: &Option<BlockHash>,
    pol_round: &Option<u32>,
) -> [u8; 32] {
    let mut bytes = Vec::new();
    genesis.encode(&mut bytes);
    height.encode(&mut bytes);
    round.encode(&mut bytes);
    put_option(&mut bytes, block);
    put_option(&mut bytes, pol_round);
    tagged_hash("vote", &[&bytes])
}

impl Vote {
    pub fn sign(
        key: &KeyPair,
        genesis: &GenesisHash,
        kind: VoteKind,
        height: u64,
        round: u32,
        block: Option<BlockHash>,
        pol_round: Option<u32>,
    ) -> Result<Self> {
        if key.role() != KeyRole::Validator {
            return Err(CoreError::Rule("only a validator key votes"));
        }
        let digest = vote_digest(genesis, height, round, &block, &pol_round);
        let vote = Self {
            kind,
            height,
            round,
            block,
            pol_round,
            validator: key.commit(),
            sig: key.sign(kind.purpose(), &digest)?,
        };
        vote.check_shape()?;
        Ok(vote)
    }
    fn check_shape(&self) -> Result<()> {
        let ok = match self.kind {
            VoteKind::Proposal => {
                self.block.is_some() && self.pol_round.is_none_or(|p| p < self.round)
            }
            VoteKind::Prevote | VoteKind::Precommit => self.pol_round.is_none(),
        };
        if ok {
            Ok(())
        } else {
            Err(CoreError::Invalid("vote"))
        }
    }
    /// The vote was made on this chain by `keys`, and `keys` is the
    /// validator it names.
    pub fn verify(&self, genesis: &GenesisHash, keys: &PublicKeys) -> Result<()> {
        self.check_shape()?;
        if keys.commit() != self.validator {
            return Err(CoreError::BadSignature);
        }
        let digest = vote_digest(
            genesis,
            self.height,
            self.round,
            &self.block,
            &self.pol_round,
        );
        keys.verify(self.kind.purpose(), &digest, &self.sig)
    }
    /// Do these votes prove cheating, in the one order evidence uses?
    /// Same validator, kind, height and round, different block. Votes of
    /// different kinds or rounds are normal and never evidence. The
    /// signatures still have to be verified with the validator's keys.
    pub fn check_conflict(a: &Self, b: &Self) -> Result<()> {
        if a.validator != b.validator
            || a.kind != b.kind
            || a.height != b.height
            || a.round != b.round
        {
            return Err(CoreError::Rule("these votes do not conflict"));
        }
        if a.block >= b.block {
            return Err(CoreError::Rule(
                "evidence votes must differ and be in order",
            ));
        }
        Ok(())
    }
    /// The complete proof of cheating: [`Vote::check_conflict`] and both
    /// hybrid signatures, against the validator's public keys.
    pub fn verify_conflict(
        a: &Self,
        b: &Self,
        genesis: &GenesisHash,
        keys: &PublicKeys,
    ) -> Result<()> {
        Self::check_conflict(a, b)?;
        a.verify(genesis, keys)?;
        b.verify(genesis, keys)
    }
    /// Names the act of voting twice, whichever two votes prove it. A
    /// cheater can sign many versions, and so cause many different
    /// evidence transactions: punish once per offence id, not per hash.
    pub fn offence_id(&self) -> Hash32 {
        Hash32(tagged_hash(
            "offence",
            &[
                &self.validator.0,
                &[self.kind as u8],
                &self.height.to_le_bytes(),
                &self.round.to_le_bytes(),
            ],
        ))
    }
}
impl Encode for Vote {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.kind as u8);
        self.height.encode(out);
        self.round.encode(out);
        put_option(out, &self.block);
        put_option(out, &self.pol_round);
        self.validator.encode(out);
        self.sig.encode(out);
    }
}
impl Decode for Vote {
    const MAX_BYTES: usize = 1 + 8 + 4 + 33 + 5 + 32 + HybridSig::VALIDATOR_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let vote = Self {
            kind: match r.u8()? {
                0 => VoteKind::Proposal,
                1 => VoteKind::Prevote,
                2 => VoteKind::Precommit,
                _ => return Err(CoreError::Invalid("vote kind")),
            },
            height: r.u64()?,
            round: r.u32()?,
            block: r.option()?,
            pol_round: r.option()?,
            validator: Decode::decode(r)?,
            sig: HybridSig::decode_validator(r)?,
        };
        vote.check_shape()?;
        Ok(vote)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSig {
    pub validator: OwnerCommit,
    pub sig: HybridSig,
}
impl Encode for CommitSig {
    fn encode(&self, out: &mut Vec<u8>) {
        self.validator.encode(out);
        self.sig.encode(out);
    }
}
impl Decode for CommitSig {
    const MAX_BYTES: usize = 32 + HybridSig::VALIDATOR_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            validator: Decode::decode(r)?,
            sig: HybridSig::decode_validator(r)?,
        })
    }
}

/// Precommits for one block. Decoding refuses unsorted or repeated
/// validators. This type does not know what a quorum is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub height: u64,
    pub round: u32,
    pub block: BlockHash,
    /// Strictly ascending by validator.
    pub sigs: Vec<CommitSig>,
}
impl Commit {
    /// Collect precommits; every vote must be for this block.
    pub fn from_votes(
        height: u64,
        round: u32,
        block: BlockHash,
        votes: impl IntoIterator<Item = Vote>,
    ) -> Result<Self> {
        let mut sigs = Vec::new();
        for v in votes {
            if v.kind != VoteKind::Precommit
                || v.height != height
                || v.round != round
                || v.block != Some(block)
            {
                return Err(CoreError::Rule("vote is not a precommit for this block"));
            }
            sigs.push(CommitSig {
                validator: v.validator,
                sig: v.sig,
            });
        }
        sigs.sort_by_key(|s| s.validator);
        let commit = Self {
            height,
            round,
            block,
            sigs,
        };
        commit.check_order()?;
        Ok(commit)
    }
    fn check_order(&self) -> Result<()> {
        let ids: Vec<&OwnerCommit> = self.sigs.iter().map(|s| &s.validator).collect();
        if strictly_ascending(&ids) {
            Ok(())
        } else {
            Err(CoreError::Rule(
                "commit signers must be distinct and sorted",
            ))
        }
    }
    /// The part a block keeps, and the signatures that go beside it.
    pub fn split(&self) -> (ParentCommit, CommitSigs) {
        let sigs = CommitSigs(self.sigs.iter().map(|s| s.sig.clone()).collect());
        let kept = ParentCommit {
            height: self.height,
            round: self.round,
            block: self.block,
            signers: self.sigs.iter().map(|s| s.validator).collect(),
            sigs: sigs.hash(),
        };
        (kept, sigs)
    }
    /// Every signature is a valid precommit by a validator `keys_of`
    /// knows. Returns how many there are, each validator once. The
    /// caller compares that with its quorum; zero is a valid answer.
    pub fn verify_signatures<'k>(
        &self,
        genesis: &GenesisHash,
        keys_of: impl Fn(&OwnerCommit) -> Option<&'k PublicKeys>,
    ) -> Result<usize> {
        self.check_order()?;
        let digest = vote_digest(genesis, self.height, self.round, &Some(self.block), &None);
        for s in &self.sigs {
            let keys = keys_of(&s.validator)
                .filter(|k| k.commit() == s.validator)
                .ok_or(CoreError::Rule("commit signer is not a validator"))?;
            keys.verify(SigPurpose::Precommit, &digest, &s.sig)?;
        }
        Ok(self.sigs.len())
    }
}
impl Encode for Commit {
    fn encode(&self, out: &mut Vec<u8>) {
        self.height.encode(out);
        self.round.encode(out);
        self.block.encode(out);
        put_list(out, &self.sigs);
    }
}
impl Decode for Commit {
    const MAX_BYTES: usize = 48 + MAX_VALIDATORS * CommitSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let commit = Self {
            height: r.u64()?,
            round: r.u32()?,
            block: Decode::decode(r)?,
            sigs: r.list(MAX_VALIDATORS, "commit signatures")?,
        };
        commit.check_order()?;
        Ok(commit)
    }
}

/// What a block says about how its parent was finalised: everything in a
/// [`Commit`] but the signatures, which it names by hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentCommit {
    pub height: u64,
    pub round: u32,
    pub block: BlockHash,
    /// Strictly ascending.
    pub signers: Vec<OwnerCommit>,
    /// [`CommitSigs::hash`].
    pub sigs: Hash32,
}
impl ParentCommit {
    /// Put the signatures back. Refuses any but the ones named here.
    pub fn join(&self, sigs: &CommitSigs) -> Result<Commit> {
        if sigs.0.len() != self.signers.len() || sigs.hash() != self.sigs {
            return Err(CoreError::Rule("these are not the parent's signatures"));
        }
        let pairs = self.signers.iter().zip(&sigs.0);
        let commit = Commit {
            height: self.height,
            round: self.round,
            block: self.block,
            sigs: pairs
                .map(|(validator, sig)| CommitSig {
                    validator: *validator,
                    sig: sig.clone(),
                })
                .collect(),
        };
        commit.check_order()?;
        Ok(commit)
    }
}
impl Encode for ParentCommit {
    fn encode(&self, out: &mut Vec<u8>) {
        self.height.encode(out);
        self.round.encode(out);
        self.block.encode(out);
        put_list(out, &self.signers);
        self.sigs.encode(out);
    }
}
impl Decode for ParentCommit {
    const MAX_BYTES: usize = 80 + MAX_VALIDATORS * 32;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let kept = Self {
            height: r.u64()?,
            round: r.u32()?,
            block: Decode::decode(r)?,
            signers: r.list(MAX_VALIDATORS, "commit signers")?,
            sigs: Decode::decode(r)?,
        };
        if strictly_ascending(&kept.signers) {
            Ok(kept)
        } else {
            Err(CoreError::Rule(
                "commit signers must be distinct and sorted",
            ))
        }
    }
}

/// The signatures of a commit alone, in the order of its signers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSigs(pub Vec<HybridSig>);
impl CommitSigs {
    pub fn hash(&self) -> Hash32 {
        Hash32(tagged_hash("commit-sigs", &[&self.to_bytes()]))
    }
}
impl Encode for CommitSigs {
    fn encode(&self, out: &mut Vec<u8>) {
        put_list(out, &self.0);
    }
}
impl Decode for CommitSigs {
    const MAX_BYTES: usize = 4 + MAX_VALIDATORS * HybridSig::VALIDATOR_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let sigs: Vec<HybridSig> = r.list(MAX_VALIDATORS, "commit signatures")?;
        if sigs.iter().any(|s| s.role() != KeyRole::Validator) {
            return Err(CoreError::Invalid("vote signature"));
        }
        Ok(Self(sigs))
    }
}
