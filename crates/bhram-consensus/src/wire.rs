//! Messages between nodes. Canonical, bounded, no trailing bytes.

use bhram_core::encoding::{put_list, put_option};
use bhram_core::error::Result;
use bhram_core::hash::tagged_hash;
use bhram_core::params::{MAX_BLOCK_BYTES, MAX_VALIDATORS};
use bhram_core::{
    Block, BlockHash, Commit, CoreError, Decode, Encode, GenesisHash, HybridSig, OwnerCommit,
    Reader, Vote,
};
use std::sync::Arc;

/// Most blocks in one sync answer; the byte limit usually comes first.
pub const MAX_SYNC_BLOCKS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// A signed proposal and the block it names.
    Proposal(Vote, Arc<Block>),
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
    /// Final blocks with their commits, in order.
    Blocks {
        tip: u64,
        blocks: Vec<(Arc<Block>, Commit)>,
    },
    /// A validator that just started asks what others know of it.
    Probe {
        validator: OwnerCommit,
        nonce: [u8; 32],
    },
    ProbeReply(ProbeReply),
}

/// Votes of one height, at most one per validator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Votes(pub Vec<Vote>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReply {
    pub nonce: [u8; 32],
    pub from: OwnerCommit,
    pub height: u64,
    /// The latest vote of the asking validator this node has seen.
    pub seen: Option<Vote>,
    pub sig: HybridSig,
}
impl ProbeReply {
    pub fn digest(
        genesis: &GenesisHash,
        nonce: &[u8; 32],
        asker: &OwnerCommit,
        height: u64,
        seen: &Option<Vote>,
    ) -> [u8; 32] {
        let mut s = Vec::new();
        put_option(&mut s, seen);
        tagged_hash(
            "probe-reply",
            &[&genesis.0, nonce, &asker.0, &height.to_le_bytes(), &s],
        )
    }
}

struct Final(Arc<Block>, Commit);
impl Encode for Final {
    fn encode(&self, o: &mut Vec<u8>) {
        self.0.encode(o);
        self.1.encode(o);
    }
}
impl Decode for Final {
    const MAX_BYTES: usize = MAX_BLOCK_BYTES + Commit::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (b, c) = (Block::decode(r)?, Commit::decode(r)?);
        if c.block != b.hash() || c.height != b.header.height {
            return Err(CoreError::Rule("commit is for another block"));
        }
        Ok(Self(Arc::new(b), c))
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
                let list: Vec<Final> = blocks
                    .iter()
                    .map(|(b, c)| Final(b.clone(), c.clone()))
                    .collect();
                put_list(o, &list);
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
                put_option(o, &p.seen);
                p.sig.encode(o);
            }
        }
    }
}
impl Decode for Msg {
    /// One block over the limit fits a sync answer: the first block is
    /// always sent, however large.
    const MAX_BYTES: usize = 64 + 2 * Final::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => {
                let v = Vote::decode(r)?;
                let b = Block::decode(r)?;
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
                    .list::<Final>(MAX_SYNC_BLOCKS, "blocks")?
                    .into_iter()
                    .map(|f| (f.0, f.1))
                    .collect(),
            },
            6 => Msg::Probe {
                validator: Decode::decode(r)?,
                nonce: r.array()?,
            },
            7 => Msg::ProbeReply(ProbeReply {
                nonce: r.array()?,
                from: Decode::decode(r)?,
                height: r.u64()?,
                seen: r.option()?,
                sig: Decode::decode(r)?,
            }),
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
