//! Messages between nodes. Canonical, bounded, no trailing bytes.

use bhram_core::encoding::{put_list, put_option};
use bhram_core::error::Result;
use bhram_core::hash::tagged_hash;
use bhram_core::params::{MAX_BLOCK_BYTES, MAX_VALIDATORS};
use bhram_core::{
    Block, BlockHash, Commit, CommitSigs, CoreError, Decode, Encode, GenesisHash, HybridSig,
    ModuleProof, OwnerCommit, Reader, Vote,
};
use bhram_ledger::{RecordBody, MAX_RECORD_BYTES};
use crate::app::Stored;
use crate::votes::Gossip;
use std::sync::Arc;

/// Most blocks in one sync answer; the byte limit usually comes first.
pub const MAX_SYNC_BLOCKS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// A signed proposal and the block it names.
    Proposal(Vote, Arc<Sealed>),
    /// A prevote or precommit.
    Vote(Vote),
    /// Prevotes by a quorum for one block: lets a peer accept a block
    /// proposed again from an earlier round.
    Polka(Votes),
    /// Votes that justify entering a later round.
    Round {
        precommits: bool,
        votes: Votes,
    },
    /// "My last final block is this high." Whoever is ahead answers
    /// with `Blocks`; whoever is behind answers with its own `Status`.
    Status {
        height: u64,
    },
    /// Final blocks in order. One whose commit was dropped is proved by
    /// the next that has one; the last always has.
    Blocks {
        tip: u64,
        blocks: Vec<Stored>,
    },
    /// A validator that just started asks what others know of it.
    Probe {
        validator: OwnerCommit,
        nonce: [u8; 32],
    },
    ProbeReply(ProbeReply),
    /// "I stand in this round and do not vote in it."
    Here(Here),
    /// To a validator that asks: a vote of its own, from a node that has
    /// no voice itself. The signature in it is proof enough.
    Yours(Vote),
    /// About payments; [`crate::votes::Votes`] takes these, not the engine.
    Pay(Gossip),
}

/// A validator that must not vote yet says where it stands, so the
/// others need not wait for its vote to go on to the next round. Not a
/// vote: it supports nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    pub height: u64,
    pub round: u32,
    pub validator: OwnerCommit,
    pub sig: HybridSig,
}
impl Here {
    pub fn digest(genesis: &GenesisHash, height: u64, round: u32) -> [u8; 32] {
        tagged_hash(
            "standing-here",
            &[&genesis.0, &height.to_le_bytes(), &round.to_le_bytes()],
        )
    }
}

/// Something a validator signed in a round: it stood there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trace {
    Vote(Vote),
    Here(Here),
}
impl Trace {
    pub fn who(&self) -> OwnerCommit {
        match self {
            Trace::Vote(v) => v.validator,
            Trace::Here(h) => h.validator,
        }
    }
    pub fn at(&self) -> (u64, u32) {
        match self {
            Trace::Vote(v) => (v.height, v.round),
            Trace::Here(h) => (h.height, h.round),
        }
    }
}

/// A block without its raw module proofs keeps its hash but cannot be
/// checked. Taken from a peer, a good block would look like a bad one, and
/// a final one like the end of this node. So it is refused at the door.
fn complete(b: &Block) -> Result<()> {
    if b.txs
        .iter()
        .any(|t| matches!(t.proof, ModuleProof::Pruned(_)))
    {
        return Err(CoreError::Rule("a block without its module proofs"));
    }
    Ok(())
}

/// A proposed block with the signatures that finalised its parent. They
/// are not part of the block and can be thrown away once it is final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub block: Block,
    pub sigs: Option<CommitSigs>,
}
impl Sealed {
    pub fn hash(&self) -> BlockHash {
        self.block.hash()
    }
    /// The signatures are the ones the block names, or it has no parent.
    pub fn fits(&self) -> bool {
        match (&self.block.parent_commit, &self.sigs) {
            (None, None) => true,
            (Some(_), Some(s)) => self.block.check_parent_sigs(s).is_ok(),
            _ => false,
        }
    }
}
impl Encode for Sealed {
    fn encode(&self, o: &mut Vec<u8>) {
        self.block.encode(o);
        put_option(o, &self.sigs);
    }
}
impl Decode for Sealed {
    const MAX_BYTES: usize = MAX_BLOCK_BYTES + 1 + CommitSigs::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let s = Self {
            block: Decode::decode(r)?,
            sigs: r.option()?,
        };
        complete(&s.block)?;
        if s.fits() {
            Ok(s)
        } else {
            Err(CoreError::Rule("not the parent's signatures"))
        }
    }
}

/// Votes of one height, at most one per validator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Votes(pub Vec<Vote>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReply {
    pub nonce: [u8; 32],
    pub from: OwnerCommit,
    /// Its last final block.
    pub height: u64,
    /// The highest round it ever signed anything in at the next height,
    /// from its own log.
    pub round: Option<u32>,
    /// The latest vote of the asking validator this node has seen.
    pub seen: Option<Vote>,
    pub sig: HybridSig,
    /// For a round above 0: what others signed that let it get there.
    pub proof: Vec<Trace>,
}
impl ProbeReply {
    pub fn digest(
        genesis: &GenesisHash,
        nonce: &[u8; 32],
        asker: &OwnerCommit,
        height: u64,
        round: Option<u32>,
        seen: &Option<Vote>,
    ) -> [u8; 32] {
        let mut s = Vec::new();
        put_option(&mut s, &round);
        put_option(&mut s, seen);
        tagged_hash(
            "probe-reply",
            &[&genesis.0, nonce, &asker.0, &height.to_le_bytes(), &s],
        )
    }
}

impl Encode for Stored {
    fn encode(&self, o: &mut Vec<u8>) {
        self.block.encode(o);
        put_option(o, &self.commit);
        o.push(u8::from(self.body.is_some()));
        if let Some(b) = &self.body {
            b.encode(o);
        }
    }
}
impl Decode for Stored {
    const MAX_BYTES: usize = MAX_BLOCK_BYTES + 2 + Commit::MAX_BYTES + MAX_RECORD_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (b, c) = (Block::decode(r)?, r.option::<Commit>()?);
        complete(&b)?;
        let fits = |c: &Commit| c.block == b.hash() && c.height == b.header.height;
        if !c.as_ref().is_none_or(fits) {
            return Err(CoreError::Rule("commit is for another block"));
        }
        let body = r.option::<RecordBody>()?.map(Arc::new);
        // Checked at the door: a true block with a false body would else
        // look like a final block that cannot be applied, and stop us.
        if body.as_ref().map(|b| b.hash()) != b.record.as_ref().map(|r| r.body) {
            return Err(CoreError::Rule("a record and its body belong together"));
        }
        Ok(Self {
            block: Arc::new(b),
            body,
            commit: c,
        })
    }
}

impl Encode for Here {
    fn encode(&self, o: &mut Vec<u8>) {
        self.height.encode(o);
        self.round.encode(o);
        self.validator.encode(o);
        self.sig.encode(o);
    }
}
impl Decode for Here {
    const MAX_BYTES: usize = 44 + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            height: r.u64()?,
            round: r.u32()?,
            validator: Decode::decode(r)?,
            sig: Decode::decode(r)?,
        })
    }
}
impl Encode for Trace {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Trace::Vote(v) => {
                o.push(0);
                v.encode(o);
            }
            Trace::Here(h) => {
                o.push(1);
                h.encode(o);
            }
        }
    }
}
impl Decode for Trace {
    const MAX_BYTES: usize = 1 + Vote::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Trace::Vote(Decode::decode(r)?),
            1 => Trace::Here(Decode::decode(r)?),
            _ => return Err(CoreError::Invalid("trace")),
        })
    }
}

impl Encode for Votes {
    fn encode(&self, o: &mut Vec<u8>) {
        put_list(o, &self.0);
    }
}
impl Decode for Votes {
    const MAX_BYTES: usize = 4 + MAX_VALIDATORS * Vote::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.list(MAX_VALIDATORS, "votes").map(Self)
    }
}

impl Encode for Msg {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Msg::Proposal(v, b) => {
                o.push(0);
                v.encode(o);
                b.encode(o);
            }
            Msg::Vote(v) => {
                o.push(1);
                v.encode(o);
            }
            Msg::Polka(v) => {
                o.push(2);
                v.encode(o);
            }
            Msg::Round { precommits, votes } => {
                o.push(3);
                o.push(u8::from(*precommits));
                votes.encode(o);
            }
            Msg::Status { height } => {
                o.push(4);
                height.encode(o);
            }
            Msg::Blocks { tip, blocks } => {
                o.push(5);
                tip.encode(o);
                put_list(o, blocks);
            }
            Msg::Probe { validator, nonce } => {
                o.push(6);
                validator.encode(o);
                o.extend_from_slice(nonce);
            }
            Msg::ProbeReply(p) => {
                o.push(7);
                o.extend_from_slice(&p.nonce);
                p.from.encode(o);
                p.height.encode(o);
                put_option(o, &p.round);
                put_option(o, &p.seen);
                p.sig.encode(o);
                put_list(o, &p.proof);
            }
            Msg::Here(h) => {
                o.push(8);
                h.encode(o);
            }
            Msg::Yours(v) => {
                o.push(9);
                v.encode(o);
            }
            Msg::Pay(g) => {
                o.push(10);
                g.encode(o);
            }
        }
    }
}
impl Decode for Msg {
    /// One block over the limit fits a sync answer: the first block is
    /// always sent, however large.
    const MAX_BYTES: usize = 64 + 2 * Stored::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => {
                let v = Vote::decode(r)?;
                let b = Sealed::decode(r)?;
                if v.kind != bhram_core::VoteKind::Proposal || v.block != Some(b.hash()) {
                    return Err(CoreError::Invalid("proposal"));
                }
                Msg::Proposal(v, Arc::new(b))
            }
            1 => {
                let v = Vote::decode(r)?;
                if v.kind == bhram_core::VoteKind::Proposal {
                    return Err(CoreError::Invalid("vote kind"));
                }
                Msg::Vote(v)
            }
            2 => Msg::Polka(Decode::decode(r)?),
            3 => Msg::Round {
                precommits: r.bool()?,
                votes: Decode::decode(r)?,
            },
            4 => Msg::Status { height: r.u64()? },
            5 => Msg::Blocks {
                tip: r.u64()?,
                blocks: r
                    .list(MAX_SYNC_BLOCKS, "blocks")?,
            },
            6 => Msg::Probe {
                validator: Decode::decode(r)?,
                nonce: r.array()?,
            },
            7 => Msg::ProbeReply(ProbeReply {
                nonce: r.array()?,
                from: Decode::decode(r)?,
                height: r.u64()?,
                round: r.option()?,
                seen: r.option()?,
                sig: Decode::decode(r)?,
                proof: r.list(MAX_VALIDATORS, "proof")?,
            }),
            8 => Msg::Here(Decode::decode(r)?),
            9 => Msg::Yours(Decode::decode(r)?),
            10 => Msg::Pay(Decode::decode(r)?),
            _ => return Err(CoreError::Invalid("message kind")),
        })
    }
}

/// All votes agree on height, round and block; used for polkas.
pub(crate) fn same_target(v: &[Vote]) -> Option<(u64, u32, BlockHash)> {
    let first = v.first()?;
    let target = (first.height, first.round, first.block?);
    v.iter()
        .all(|x| (x.height, x.round, x.block) == (target.0, target.1, Some(target.2)))
        .then_some(target)
}
