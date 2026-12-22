//! The duty challenge: once per epoch a staker shows one kilobyte of
//! one old block.
//!
//! - Which kilobyte depends on the hash of the block that opened the
//!   epoch, so it cannot be known or answered earlier.
//! - The answer carries a tag over that hash, the stake and the piece,
//!   so the bytes in one staker's transaction are never valid for
//!   another stake.
//! - The proof is checked against state alone, so replay stays pure and
//!   nobody has to read old blocks to apply a new one.
//!
//! What it proves: the staker had access to that piece of history during
//! the epoch. It does not prove a separate stored copy: the piece may
//! have been fetched from another node, and one disk can serve many
//! stakes.

use crate::error::{Error, Result};
use bhram_core::encoding::put_list;
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_path, merkle_root, merkle_root_from_path};
use bhram_core::{BlockHash, BodyProof, CoreError, Decode, Encode, Hash32, Reader};

const EPOCH_TREE: &str = "epoch-bodies";
/// Enough for 2^20 blocks in one epoch; the shortest block gap and the
/// longest epoch allow 86,400.
const MAX_EPOCH_PATH: usize = 20;

/// The sealed blocks of one closed epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpochRecord {
    pub epoch: u64,
    pub first_height: u64,
    /// Time of its first block.
    pub opened_ms: u64,
    pub blocks: u64,
    /// Merkle root over `BlockHeader::body` of the epoch's blocks.
    pub root: Hash32,
    /// Merkle root over the blocks' own hashes, see [`crate::BlockProof`].
    pub hashes: Hash32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Challenge {
    pub stake: Hash32,
    pub epoch: u64,
    /// Block to answer from, and the closed epoch it lies in.
    pub height: u64,
    pub record: EpochRecord,
    seed: BlockHash,
    piece: u64,
}

impl Challenge {
    /// `record_of` finds the closed epoch a height lies in.
    pub(crate) fn draw(
        seed: BlockHash,
        stake: Hash32,
        epoch: u64,
        closed_blocks: u64,
        record_of: impl Fn(u64) -> Option<EpochRecord>,
    ) -> Option<Self> {
        let h = tagged_hash("duty-draw", &[&seed.0, &stake.0]);
        let (a, rest) = h.split_first_chunk::<8>()?;
        let (b, _) = rest.split_first_chunk::<8>()?;
        let height = u64::from_le_bytes(*a)
            .checked_rem(closed_blocks)?
            .checked_add(1)?;
        Some(Self {
            stake,
            epoch,
            height,
            record: record_of(height)?,
            seed,
            piece: u64::from_le_bytes(*b),
        })
    }

    fn tag(&self, chunk: &[u8]) -> Hash32 {
        Hash32(tagged_hash(
            "duty-tag",
            &[&self.seed.0, &self.stake.0, chunk],
        ))
    }

    /// Build the answer from stored history: `Block::body_bytes` of the
    /// challenged block and `BlockHeader::body` of every block of
    /// `record`, in order.
    pub fn answer(&self, body: &[u8], epoch_bodies: &[Hash32]) -> Option<Vec<u8>> {
        let count = BodyProof::chunk_count(body.len() as u64);
        let proof = BodyProof::build(body, self.piece.checked_rem(count)?).ok()?;
        let at = usize::try_from(self.height.checked_sub(self.record.first_height)?).ok()?;
        let mut out = Vec::new();
        self.tag(&proof.chunk).encode(&mut out);
        epoch_bodies.get(at)?.encode(&mut out);
        proof.encode(&mut out);
        put_list(&mut out, &merkle_path(&raw(epoch_bodies), at).ok()?);
        self.check(&out).ok()?;
        Some(out)
    }

    pub fn check(&self, answer: &[u8]) -> Result<()> {
        let bad = || Error::Duty("answer does not match history");
        let r = &mut Reader::new(answer);
        let tag = Hash32::decode(r)?;
        let body = Hash32::decode(r)?;
        let proof = BodyProof::decode(r)?;
        let path: Vec<Hash32> = r.list(MAX_EPOCH_PATH, "epoch path")?;
        let asked = self
            .piece
            .checked_rem(BodyProof::chunk_count(proof.body_len));
        if r.remaining() != 0 || asked != Some(proof.index) || tag != self.tag(&proof.chunk) {
            return Err(bad());
        }
        proof.verify(&body)?;
        let at = self
            .height
            .checked_sub(self.record.first_height)
            .ok_or_else(bad)?;
        let root = merkle_root_from_path(EPOCH_TREE, self.record.blocks, at, &body.0, &path)?;
        if root == self.record.root {
            Ok(())
        } else {
            Err(bad())
        }
    }
}

fn raw(h: &[Hash32]) -> Vec<[u8; 32]> {
    h.iter().map(|h| h.0).collect()
}
pub(crate) fn epoch_root(bodies: &[Hash32]) -> Hash32 {
    merkle_root(EPOCH_TREE, &raw(bodies))
}

impl EpochRecord {
    /// Its key in the ledger's table of epochs.
    pub(crate) fn key(&self) -> Hash32 {
        Hash32(tagged_hash("epoch-record", &[&self.epoch.to_le_bytes()]))
    }
}
impl Encode for EpochRecord {
    fn encode(&self, o: &mut Vec<u8>) {
        self.epoch.encode(o);
        self.first_height.encode(o);
        self.opened_ms.encode(o);
        self.blocks.encode(o);
        self.root.encode(o);
        self.hashes.encode(o);
    }
}
impl Decode for EpochRecord {
    const MAX_BYTES: usize = 96;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            epoch: r.u64()?,
            first_height: r.u64()?,
            opened_ms: r.u64()?,
            blocks: r.u64()?,
            root: Hash32::decode(r)?,
            hashes: Hash32::decode(r)?,
        })
    }
}
