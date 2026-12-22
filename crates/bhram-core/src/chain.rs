//! Leader chains: the internal randomness of the witness lottery, from
//! hashes alone.
//!
//! A validator registers the end of a hash chain. The leader of block
//! `h` shows the chain element for `h`; anyone checks it by hashing it
//! back to the last element already known. Only the key holder can make
//! the element, there is exactly one per height, and a quantum computer
//! gains nothing but the square-root speed-up of hashing.
//!
//! Elements `x_0 ..= x_N`, `N` = [`CHAIN_LEN`]: `x_N` comes from the
//! validator's secret, `x_(i-1) = step(i, x_i)`, and `x_0` is the
//! registered end. Height `first_height + i - 1` reveals `x_i`. The step
//! names the validator, the chain number, its first height and the
//! position, so no element is valid in another place.

use crate::encoding::{Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, Hash32, OwnerCommit};
use alloc::vec::Vec;
use sha3::{Digest, Sha3_256};
use zeroize::Zeroizing;

/// Heights one registration covers: about 12 days at one block a second.
pub const CHAIN_LEN: u32 = 1 << 20;
/// Most heights one check may cover: about 0.1 s of hashing. A validator
/// that led less often than this keeps its chain usable with
/// [`crate::Payload::ChainCatchUp`].
pub const CHAIN_MAX_GAP: u32 = 1 << 16;
/// A node keeps every this-many-th element: 32 KiB, and at most this
/// many hashes to make any element.
pub const CHAIN_CHECKPOINT: u32 = 1 << 10;

/// What a validator registers on chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaderChain {
    /// Counts up per validator; the ledger refuses a number used before.
    pub number: u32,
    /// The height position 1 is for.
    pub first_height: u64,
    /// `x_0`.
    pub end: Hash32,
}

/// The last element of a chain the ledger has checked. Starts at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainPoint {
    pub position: u32,
    pub value: Hash32,
}

/// Names one chain; every step hashes it in.
fn chain_key(who: &OwnerCommit, number: u32, first: u64) -> [u8; 32] {
    tagged_hash(
        "leader-chain",
        &[&who.0, &number.to_le_bytes(), &first.to_le_bytes()],
    )
}
/// One SHA3 block per step: `"BHRAM2-chain" || key || position || x`.
/// The prefix differs from every [`tagged_hash`] input in its 7th byte.
fn step(key: &[u8; 32], position: u32, x: &[u8; 32]) -> [u8; 32] {
    Sha3_256::new()
        .chain_update(b"BHRAM2-chain")
        .chain_update(key)
        .chain_update(position.to_le_bytes())
        .chain_update(x)
        .finalize()
        .into()
}

impl LeaderChain {
    /// Position of `height` in this chain, if it covers it.
    pub fn position(&self, height: u64) -> Option<u32> {
        let p = height.checked_sub(self.first_height)?.checked_add(1)?;
        u32::try_from(p).ok().filter(|p| *p <= CHAIN_LEN)
    }
    /// Last height covered.
    pub fn last_height(&self) -> u64 {
        self.first_height.saturating_add(u64::from(CHAIN_LEN) - 1)
    }
    pub fn start(&self) -> ChainPoint {
        ChainPoint {
            position: 0,
            value: self.end,
        }
    }
    /// Is `value` the element of `validator`'s chain for `height`?
    /// `known` is the last checked element. Costs one hash per height
    /// between the two, at most [`CHAIN_MAX_GAP`]. Returns the new point.
    pub fn verify(
        &self,
        validator: &OwnerCommit,
        known: &ChainPoint,
        height: u64,
        value: &Hash32,
    ) -> Result<ChainPoint> {
        let p = self
            .position(height)
            .ok_or(CoreError::Rule("height is outside this leader chain"))?;
        if p <= known.position {
            return Err(CoreError::Rule("this chain element was already shown"));
        }
        if p - known.position > CHAIN_MAX_GAP {
            return Err(CoreError::Rule("too far since the last checked element"));
        }
        let key = chain_key(validator, self.number, self.first_height);
        let mut x = value.0;
        for i in (known.position + 1..=p).rev() {
            x = step(&key, i, &x);
        }
        if x == known.value.0 {
            Ok(ChainPoint {
                position: p,
                value: *value,
            })
        } else {
            Err(CoreError::BadSignature)
        }
    }
}
impl Encode for LeaderChain {
    fn encode(&self, out: &mut Vec<u8>) {
        self.number.encode(out);
        self.first_height.encode(out);
        self.end.encode(out);
    }
}
impl Decode for LeaderChain {
    const MAX_BYTES: usize = 44;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            number: r.u32()?,
            first_height: r.u64()?,
            end: Decode::decode(r)?,
        })
    }
}
impl Encode for ChainPoint {
    fn encode(&self, out: &mut Vec<u8>) {
        self.position.encode(out);
        self.value.encode(out);
    }
}
impl Decode for ChainPoint {
    const MAX_BYTES: usize = 36;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let point = Self {
            position: r.u32()?,
            value: Decode::decode(r)?,
        };
        if point.position > CHAIN_LEN {
            return Err(CoreError::Invalid("chain position"));
        }
        Ok(point)
    }
}

/// The secret side, from [`crate::KeyPair::leader_chain`]. Holds
/// checkpoints only; the same words always give the same elements, so a
/// node restored from a backup shows exactly what it would have shown.
pub struct ChainSecret {
    key: [u8; 32],
    public: LeaderChain,
    /// `x_0, x_1024, x_2048, ..., x_N`. Wiped on drop.
    marks: Zeroizing<Vec<[u8; 32]>>,
}
impl ChainSecret {
    /// Makes all `CHAIN_LEN` elements once: a second or so.
    pub(crate) fn new(who: OwnerCommit, seed: &[u8; 32], number: u32, first_height: u64) -> Self {
        let top = tagged_hash(
            "leader-chain/top",
            &[seed, &number.to_le_bytes(), &first_height.to_le_bytes()],
        );
        let count = (CHAIN_LEN / CHAIN_CHECKPOINT) as usize + 1;
        let mut marks = Zeroizing::new(Vec::with_capacity(count));
        marks.push(top);
        let key = chain_key(&who, number, first_height);
        let mut x = top;
        for i in (1..=CHAIN_LEN).rev() {
            x = step(&key, i, &x);
            if (i - 1) % CHAIN_CHECKPOINT == 0 {
                marks.push(x);
            }
        }
        marks.reverse();
        let public = LeaderChain {
            number,
            first_height,
            end: Hash32(x),
        };
        Self { key, public, marks }
    }
    pub fn public(&self) -> &LeaderChain {
        &self.public
    }
    /// The element to show as leader of `height`.
    pub fn reveal(&self, height: u64) -> Result<Hash32> {
        let p = self
            .public
            .position(height)
            .ok_or(CoreError::Rule("height is outside this leader chain"))?;
        let mark = p.div_ceil(CHAIN_CHECKPOINT);
        let mut x = *self
            .marks
            .get(mark as usize)
            .ok_or(CoreError::Rule("height is outside this leader chain"))?;
        for i in (p + 1..=mark * CHAIN_CHECKPOINT).rev() {
            x = step(&self.key, i, &x);
        }
        Ok(Hash32(x))
    }
}
impl core::fmt::Debug for ChainSecret {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "ChainSecret({:?}, secrets hidden)", self.public)
    }
}
