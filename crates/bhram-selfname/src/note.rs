//! Notes, challenges, openings and extraction (docs/SELFNAME.md, section 2).

use crate::error::{Error, Result};
use crate::hash::{self, Digest};
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, OwnerCommit};
use bhram_offline::Tier;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Pairs per note. Two different challenges differ in at least one of
/// these bits; two honest challenges are equal with chance 2^-64.
pub const PAIRS: usize = 64;
pub const OPENING_BYTES: usize = 2 * 32 * PAIRS;

/// The bond secret from the wallet seed. Its own domain: it spends
/// nothing, so publishing it after a copy hands over no money.
pub fn bond_secret(seed: &[u8]) -> Digest {
    blake3::derive_key(
        &format!("BHRAM2 {} selfname bond secret v1", bhram_core::NETWORK_ID),
        seed,
    )
}

/// What the payer keeps on the one device that armed the note. Never in
/// a backup: `x0` comes from the operating system, not from the words.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Armed {
    pub x0: Vec<Digest>,
    /// `[L(i,0), L(i,1)]`.
    pub leaves: Vec<[Digest; 2]>,
    /// `x[i,1]`, kept so an opening is a look-up.
    pub x1: Vec<Digest>,
    pub r: Digest,
}
impl Armed {
    /// `x0` must be [`PAIRS`] fresh random values.
    pub fn new(s: &Digest, x0: Vec<Digest>) -> Result<Self> {
        if x0.len() != PAIRS {
            return Err(Error::Rule("wrong number of pairs"));
        }
        let mut leaves = Vec::with_capacity(PAIRS);
        let mut x1 = Vec::with_capacity(PAIRS);
        let mut chain = *hash::Role::Chain.key();
        for (i, a) in x0.iter().enumerate() {
            let b = hash::add(a, s);
            let l = [hash::leaf(a, i as u32, 0), hash::leaf(&b, i as u32, 1)];
            chain = hash::chain_step(&chain, &l[0], &l[1]);
            leaves.push(l);
            x1.push(b);
        }
        Ok(Self {
            x0,
            leaves,
            x1,
            r: chain,
        })
    }
    /// The opening for challenge `c`. Callers must journal `c` first
    /// ([`crate::wallet::Payer::pay`] does).
    pub(crate) fn open(&self, c: u64) -> Opening {
        let mut revealed = Vec::with_capacity(PAIRS);
        let mut hidden = Vec::with_capacity(PAIRS);
        for i in 0..PAIRS {
            let bit = bit(c, i);
            let (x, l) = match (self.x0.get(i), self.x1.get(i), self.leaves.get(i)) {
                (Some(a), Some(b), Some(l)) => {
                    if bit == 0 {
                        (*a, l[1])
                    } else {
                        (*b, l[0])
                    }
                }
                _ => ([0; 32], [0; 32]),
            };
            revealed.push(x);
            hidden.push(l);
        }
        Opening { revealed, hidden }
    }
}

pub fn bit(c: u64, i: usize) -> u8 {
    ((c >> (i % 64)) & 1) as u8
}

/// What a payer sends for one challenge: `x[i, c_i]` and `L[i, 1 - c_i]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub revealed: Vec<Digest>,
    pub hidden: Vec<Digest>,
}
impl Encode for Opening {
    fn encode(&self, o: &mut Vec<u8>) {
        for d in self.revealed.iter().chain(&self.hidden) {
            o.extend_from_slice(d);
        }
    }
}
impl Decode for Opening {
    const MAX_BYTES: usize = OPENING_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        let mut revealed = Vec::with_capacity(PAIRS);
        let mut hidden = Vec::with_capacity(PAIRS);
        for _ in 0..PAIRS {
            revealed.push(r.array()?);
        }
        for _ in 0..PAIRS {
            hidden.push(r.array()?);
        }
        Ok(Self { revealed, hidden })
    }
}
impl Opening {
    /// The `R` this opening leads to under challenge `c`.
    pub fn root(&self, c: u64) -> Option<Digest> {
        if self.revealed.len() != PAIRS || self.hidden.len() != PAIRS {
            return None;
        }
        let mut chain = *hash::Role::Chain.key();
        for (i, (x, other)) in self.revealed.iter().zip(&self.hidden).enumerate() {
            let b = bit(c, i);
            let mine = hash::leaf(x, i as u32, u32::from(b));
            chain = if b == 0 {
                hash::chain_step(&chain, &mine, other)
            } else {
                hash::chain_step(&chain, other, &mine)
            };
        }
        Some(chain)
    }
    /// Whether this opening belongs to the wallet with bond secret `s`
    /// (a flag carried offline): pair 0 alone decides.
    pub fn made_with(&self, c: u64, s: &Digest) -> bool {
        let (Some(x), Some(other)) = (self.revealed.first(), self.hidden.first()) else {
            return false;
        };
        let (y, b) = if bit(c, 0) == 0 {
            (hash::add(x, s), 1)
        } else {
            (hash::sub(x, s), 0)
        };
        hash::leaf(&y, 0, b) == *other
    }
}

/// `s` from two openings for different challenges; `None` if the
/// challenges are equal. Callers check both openings first.
pub fn extract(a: &Opening, ca: u64, b: &Opening, cb: u64) -> Option<Digest> {
    let diff = ca ^ cb;
    if diff == 0 {
        return None;
    }
    let i = diff.trailing_zeros() as usize;
    let (xa, xb) = (a.revealed.get(i)?, b.revealed.get(i)?);
    Some(if bit(ca, i) == 0 {
        hash::sub(xb, xa)
    } else {
        hash::sub(xa, xb)
    })
}

/// The public record of an armed note. Its id is the note's serial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRecord {
    pub r: Digest,
    pub value: u64,
    pub tier: Tier,
    pub window: u32,
    pub tag: Digest,
    /// Commitment of the private-pool note the value goes back to if
    /// nobody claims it. Not an address: that would name the payer.
    pub refund: Digest,
}
impl Encode for NoteRecord {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.r);
        self.value.encode(o);
        self.tier.encode(o);
        self.window.encode(o);
        o.extend_from_slice(&self.tag);
        o.extend_from_slice(&self.refund);
    }
}
impl Decode for NoteRecord {
    const MAX_BYTES: usize = 32 * 3 + 8 + 1 + 4;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            r: r.array()?,
            value: Decode::decode(r)?,
            tier: Decode::decode(r)?,
            window: Decode::decode(r)?,
            tag: r.array()?,
            refund: r.array()?,
        })
    }
}
impl NoteRecord {
    pub fn id(&self) -> Digest {
        tagged_hash("selfname note", &[&self.to_bytes()])
    }
    /// Absorbed into the arming proof: the proof is good for this record
    /// on this chain only.
    pub fn context(&self, genesis: &[u8; 32]) -> Digest {
        tagged_hash("selfname context", &[genesis, &self.to_bytes()])
    }
}

/// What the payee sends after seeing the note record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub payee: OwnerCommit,
    pub nonce: [u8; 32],
    pub time_ms: u64,
}
impl Encode for Request {
    fn encode(&self, o: &mut Vec<u8>) {
        self.payee.encode(o);
        o.extend_from_slice(&self.nonce);
        self.time_ms.encode(o);
    }
}
impl Decode for Request {
    const MAX_BYTES: usize = 32 + 32 + 8;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            payee: Decode::decode(r)?,
            nonce: r.array()?,
            time_ms: Decode::decode(r)?,
        })
    }
}

/// The challenge. Always computed by whoever checks, never taken from
/// the other side.
pub fn challenge(note: &NoteRecord, req: &Request) -> u64 {
    let h = tagged_hash(
        "selfname challenge",
        &[&note.id(), &note.r, &note.value.to_le_bytes(), &req.to_bytes()],
    );
    let mut eight = [0u8; 8];
    eight.copy_from_slice(&h[..8]);
    u64::from_le_bytes(eight)
}
