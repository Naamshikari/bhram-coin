//! The one Merkle tree, and the two block commitments built on it: over
//! the transaction ids and over the bytes of the body.
//!
//! Tree over `count` 32-byte leaves:
//! - leaf hash: `tagged_hash("merkle-leaf", [leaf])`
//! - node hash: `tagged_hash("merkle-node", [left, right])`
//! - a node without a right neighbour moves up unchanged; it is never
//!   paired with itself
//! - root: `tagged_hash("merkle-root", [tag, count as u64, top])`, where
//!   the top of an empty tree is 32 zero bytes
//!
//! Leaves and nodes have different tags, so a node cannot be shown as a
//! leaf. The count is in the root, so lists of different length never
//! share one, and it fixes the shape of every path.

use crate::encoding::{put_bytes, put_list, Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::TxHash;
use crate::hash::{tagged_hash, Hash32};
use crate::params::{BODY_CHUNK_BYTES, MAX_BLOCK_BYTES, MAX_BLOCK_TXS};
use alloc::vec::Vec;

fn leaf_hash(leaf: &[u8; 32]) -> [u8; 32] {
    tagged_hash("merkle-leaf", &[leaf])
}
fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    tagged_hash("merkle-node", &[left, right])
}
fn root_hash(tag: &str, count: u64, top: &[u8; 32]) -> Hash32 {
    Hash32(tagged_hash(
        "merkle-root",
        &[tag.as_bytes(), &count.to_le_bytes(), top],
    ))
}
fn level_up(level: &[[u8; 32]]) -> Vec<[u8; 32]> {
    level
        .chunks(2)
        .map(|pair| match pair {
            [a, b] => node_hash(a, b),
            [a] => *a,
            _ => [0; 32],
        })
        .collect()
}

pub fn merkle_root(tag: &str, leaves: &[[u8; 32]]) -> Hash32 {
    root_hash(tag, leaves.len() as u64, &merkle_top(leaves))
}
/// The hash above these leaves, before the count is sealed in.
pub fn merkle_top(leaves: &[[u8; 32]]) -> [u8; 32] {
    top_of(leaves.iter().map(leaf_hash).collect())
}
fn top_of(mut level: Vec<[u8; 32]>) -> [u8; 32] {
    while level.len() > 1 {
        level = level_up(&level);
    }
    level.first().copied().unwrap_or([0; 32])
}
/// [`merkle_root`] of `count` leaves from the tops of their equal parts of
/// 2^n leaves; only the last part may be smaller.
pub fn merkle_root_of_parts(tag: &str, count: u64, tops: &[[u8; 32]]) -> Hash32 {
    root_hash(tag, count, &top_of(tops.to_vec()))
}

/// Neighbours from leaf `index` up to the top. Levels where the node has
/// no neighbour add nothing.
pub fn merkle_path(leaves: &[[u8; 32]], index: usize) -> Result<Vec<Hash32>> {
    if index >= leaves.len() {
        return Err(CoreError::Rule("no such leaf"));
    }
    merkle_path_above(leaves.iter().map(leaf_hash).collect(), index)
}

/// The path from node `index` of one level to the top. With the tops of
/// equal parts of 2^n leaves this is the rest of a path that began inside
/// one part ([`merkle_top`]).
pub fn merkle_path_above(mut level: Vec<[u8; 32]>, index: usize) -> Result<Vec<Hash32>> {
    if index >= level.len() {
        return Err(CoreError::Rule("no such leaf"));
    }
    let mut at = index;
    let mut path = Vec::new();
    while level.len() > 1 {
        if let Some(n) = level.get(at ^ 1) {
            path.push(Hash32(*n));
        }
        level = level_up(&level);
        at /= 2;
    }
    Ok(path)
}

/// Root of the tree of `count` leaves whose leaf `index` is `leaf`. The
/// path must have exactly the length that position needs.
pub fn merkle_root_from_path(
    tag: &str,
    count: u64,
    index: u64,
    leaf: &[u8; 32],
    path: &[Hash32],
) -> Result<Hash32> {
    if index >= count {
        return Err(CoreError::Rule("no such leaf"));
    }
    let wrong = CoreError::Rule("merkle path has the wrong length");
    let (mut at, mut width) = (index, count);
    let mut hash = leaf_hash(leaf);
    let mut path = path.iter();
    while width > 1 {
        if at ^ 1 < width {
            let other = path.next().ok_or(wrong)?;
            hash = if at % 2 == 0 {
                node_hash(&hash, &other.0)
            } else {
                node_hash(&other.0, &hash)
            };
        }
        at /= 2;
        width = width.div_ceil(2);
    }
    if path.next().is_some() {
        return Err(wrong);
    }
    Ok(root_hash(tag, count, &hash))
}

/// The same tree, built leaf by leaf without keeping the leaves: one hash
/// for each whole subtree so far, the largest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MerkleFrontier {
    count: u64,
    whole: Vec<[u8; 32]>,
}
impl MerkleFrontier {
    pub fn count(&self) -> u64 {
        self.count
    }
    pub fn push(&mut self, leaf: &[u8; 32]) {
        let mut hash = leaf_hash(leaf);
        let mut done = self.count;
        while done & 1 == 1 {
            if let Some(left) = self.whole.pop() {
                hash = node_hash(&left, &hash);
            }
            done >>= 1;
        }
        self.whole.push(hash);
        self.count = self.count.saturating_add(1);
    }
    /// [`merkle_root`] of every leaf pushed so far.
    pub fn root(&self, tag: &str) -> Hash32 {
        let mut top: Option<[u8; 32]> = None;
        for left in self.whole.iter().rev() {
            top = Some(top.map_or(*left, |right| node_hash(left, &right)));
        }
        root_hash(tag, self.count, &top.unwrap_or([0; 32]))
    }
}
impl Encode for MerkleFrontier {
    fn encode(&self, out: &mut Vec<u8>) {
        self.count.encode(out);
        for h in &self.whole {
            out.extend_from_slice(h);
        }
    }
}
impl Decode for MerkleFrontier {
    const MAX_BYTES: usize = 8 + 64 * 32;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let count = r.u64()?;
        let whole = (0..count.count_ones())
            .map(|_| r.array())
            .collect::<Result<_>>()?;
        Ok(Self { count, whole })
    }
}

// ---- transactions ----------------------------------------------------

const TX_TAG: &str = "transactions";

/// Commitment to the ids of a block's transactions, in order; what
/// [`crate::BlockHeader::tx_root`] holds.
pub fn tx_root(ids: &[TxHash]) -> Hash32 {
    merkle_root(TX_TAG, &tx_leaves(ids))
}
fn tx_leaves(ids: &[TxHash]) -> Vec<[u8; 32]> {
    ids.iter().map(|id| id.0).collect()
}

/// Proof that a transaction is in a block, for someone who has only the
/// block's header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxProof {
    /// Transactions in the block.
    pub count: u32,
    pub index: u32,
    pub path: Vec<Hash32>,
}
impl TxProof {
    pub fn build(ids: &[TxHash], index: u32) -> Result<Self> {
        let at = usize::try_from(index).map_err(|_| CoreError::Rule("no such leaf"))?;
        Ok(Self {
            count: u32::try_from(ids.len()).map_err(|_| CoreError::TooLarge("block"))?,
            index,
            path: merkle_path(&tx_leaves(ids), at)?,
        })
    }
    /// `id` is transaction number `index` of the block with this root.
    pub fn verify(&self, root: &Hash32, id: &TxHash) -> Result<()> {
        let (count, index) = (u64::from(self.count), u64::from(self.index));
        if merkle_root_from_path(TX_TAG, count, index, &id.0, &self.path)? == *root {
            Ok(())
        } else {
            Err(CoreError::Rule("transaction is not in this block"))
        }
    }
}
const MAX_TX_PATH: usize = MAX_BLOCK_TXS.ilog2() as usize + 1;
impl Encode for TxProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.count.encode(out);
        self.index.encode(out);
        put_list(out, &self.path);
    }
}
impl Decode for TxProof {
    const MAX_BYTES: usize = 12 + 32 * MAX_TX_PATH;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            count: r.u32()?,
            index: r.u32()?,
            path: r.list(MAX_TX_PATH, "merkle path")?,
        })
    }
}

// ---- block body ------------------------------------------------------
//
// The body is cut into pieces of BODY_CHUNK_BYTES (the last may be
// shorter). Leaf i is tagged_hash("body-chunk", [i as u64, piece]), and
// the commitment is tagged_hash("block-body", [length as u64, root]).

fn chunk_leaf(index: u64, chunk: &[u8]) -> [u8; 32] {
    tagged_hash("body-chunk", &[&index.to_le_bytes(), chunk])
}
fn body_leaves(body: &[u8]) -> Vec<[u8; 32]> {
    (0u64..)
        .zip(body.chunks(BODY_CHUNK_BYTES))
        .map(|(i, c)| chunk_leaf(i, c))
        .collect()
}
fn seal_body(len: u64, root: &Hash32) -> Hash32 {
    Hash32(tagged_hash("block-body", &[&len.to_le_bytes(), &root.0]))
}

/// Commitment to the encoded body; what [`crate::BlockHeader::body`]
/// holds.
pub fn body_root(body: &[u8]) -> Hash32 {
    seal_body(body.len() as u64, &merkle_root("body", &body_leaves(body)))
}

/// Proof that one piece belongs to a block body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyProof {
    pub body_len: u64,
    pub index: u64,
    pub chunk: Vec<u8>,
    pub path: Vec<Hash32>,
}
impl BodyProof {
    /// Pieces in a body of `body_len` bytes; a challenge picks an index
    /// below this.
    pub fn chunk_count(body_len: u64) -> u64 {
        body_len.div_ceil(BODY_CHUNK_BYTES as u64)
    }
    pub fn build(body: &[u8], index: u64) -> Result<Self> {
        let no = CoreError::Rule("no such leaf");
        let at = usize::try_from(index).map_err(|_| no)?;
        let chunk = body.chunks(BODY_CHUNK_BYTES).nth(at).ok_or(no)?.to_vec();
        Ok(Self {
            body_len: body.len() as u64,
            index,
            chunk,
            path: merkle_path(&body_leaves(body), at)?,
        })
    }
    /// The piece at `index` of the body committed to by `body` is
    /// `chunk`, and the body has `body_len` bytes.
    pub fn verify(&self, body: &Hash32) -> Result<()> {
        let size = BODY_CHUNK_BYTES as u64;
        let before = self.index.checked_mul(size);
        let expected = before
            .and_then(|b| self.body_len.checked_sub(b))
            .map(|left| left.min(size));
        if expected != Some(self.chunk.len() as u64) || self.chunk.is_empty() {
            return Err(CoreError::Rule("body piece has the wrong length"));
        }
        let root = merkle_root_from_path(
            "body",
            Self::chunk_count(self.body_len),
            self.index,
            &chunk_leaf(self.index, &self.chunk),
            &self.path,
        )?;
        if seal_body(self.body_len, &root) == *body {
            Ok(())
        } else {
            Err(CoreError::Rule("body piece does not match the block"))
        }
    }
}
const MAX_PATH: usize = (MAX_BLOCK_BYTES / BODY_CHUNK_BYTES).ilog2() as usize + 1;
const _: () = assert!(BodyProof::MAX_BYTES <= crate::params::MAX_DUTY_ANSWER_BYTES);
impl Encode for BodyProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.body_len.encode(out);
        self.index.encode(out);
        put_bytes(out, &self.chunk);
        put_list(out, &self.path);
    }
}
impl Decode for BodyProof {
    const MAX_BYTES: usize = 24 + BODY_CHUNK_BYTES + 32 * MAX_PATH;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            body_len: r.u64()?,
            index: r.u64()?,
            chunk: r.bytes(BODY_CHUNK_BYTES, "body piece")?,
            path: r.list(MAX_PATH, "merkle path")?,
        })
    }
}
