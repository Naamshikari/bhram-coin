//! Notes, challenges, openings and extraction (docs/SELFNAME.md, section 2).

use crate::error::{Error, Result};
use crate::hash::{self, Digest};
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::keys::{HybridSig, KeyPair, KeyRole, PublicKeys, SigPurpose};
use bhram_core::{CoreError, OwnerCommit};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Pairs per note, one challenge bit each. A cheat who paid a shop for
/// challenge `c` can try requests of a friend until one also gives `c`:
/// the one opening then serves both, and nobody is named. So the number of
/// challenges must be out of reach of a search that lasts as long as a
/// note can be claimed. 35 pairs (an earlier version) are 2^35 hashes,
/// seconds on a graphics card. 77 is what fits in 256 compressions
/// (tests/findings.rs, `s8_...`).
pub const PAIRS: usize = 77;
const _: () = assert!(PAIRS >= 64 && PAIRS < 128);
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
        Ok(Self::new_any(s, x0))
    }
    /// Any number of pairs, for comparing with the circuit's smaller
    /// shapes.
    #[doc(hidden)]
    pub fn new_any(s: &Digest, x0: Vec<Digest>) -> Self {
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
        Self {
            x0,
            leaves,
            x1,
            r: chain,
        }
    }
    /// The opening for challenge `c`. Callers must journal `c` first
    /// ([`crate::wallet::Payer::pay`] does).
    pub(crate) fn open(&self, c: u128) -> Opening {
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

pub fn bit(c: u128, i: usize) -> u8 {
    (c.checked_shr(i as u32).unwrap_or(0) & 1) as u8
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
    pub fn root(&self, c: u128) -> Option<Digest> {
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
    pub fn made_with(&self, c: u128, s: &Digest) -> bool {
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
pub fn extract(a: &Opening, ca: u128, b: &Opening, cb: u128) -> Option<Digest> {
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

/// The public record of an armed note. Its id is the note's serial. The
/// ledger adds the time of issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRecord {
    pub r: Digest,
    pub value: u64,
    pub epoch: u32,
    pub tag: Digest,
    /// Commitment to a key pair made for this note alone. It signs the
    /// one request the note is paid to. It has nothing to do with `s`, so
    /// whoever learns `s` after a copy still cannot make a payment look
    /// like the payer's.
    pub tap_key: OwnerCommit,
    /// Owner part of a private-pool address used for this note alone. If
    /// nobody claims the note, the pool itself makes the refund from this
    /// owner and the note's public value. A finished commitment would not
    /// do: nobody could see what it is worth.
    pub refund_owner: Digest,
}
impl Encode for NoteRecord {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.r);
        self.value.encode(o);
        self.epoch.encode(o);
        o.extend_from_slice(&self.tag);
        self.tap_key.encode(o);
        o.extend_from_slice(&self.refund_owner);
    }
}
impl Decode for NoteRecord {
    const MAX_BYTES: usize = 32 * 4 + 8 + 4;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            r: r.array()?,
            value: Decode::decode(r)?,
            epoch: Decode::decode(r)?,
            tag: r.array()?,
            tap_key: Decode::decode(r)?,
            refund_owner: r.array()?,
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
    /// Public, so the payer's wallet can rebuild the refund from the
    /// chain; the pool does not need it secret.
    pub fn refund_blinding(&self) -> [u8; 24] {
        let h = tagged_hash("selfname refund", &[&self.id()]);
        let mut b = [0u8; 24];
        b.copy_from_slice(&h[..24]);
        b
    }
}

/// What the payee sends after seeing the note record. A claim is signed
/// by `payee` and paid to `payee`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub payee: OwnerCommit,
    pub nonce: [u8; 32],
    pub time_ms: u64,
}
impl Request {
    /// The nonce of a request that is to be paid to the owner part `into`
    /// of a pool address, a new one for every note. The payer signs and
    /// opens for this request only, so nobody can turn the payment to
    /// another address, also when signatures do not count any more.
    pub fn nonce_for(into: &Digest) -> [u8; 32] {
        tagged_hash("selfname into", &[into])
    }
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

/// The challenge: [`PAIRS`] bits. Always computed by whoever checks,
/// never taken from the other side.
pub fn challenge(note: &NoteRecord, req: &Request) -> u128 {
    let h = tagged_hash("selfname challenge", &[&note.id(), &req.to_bytes()]);
    let mut low = [0u8; 16];
    low.copy_from_slice(&h[..16]);
    u128::from_le_bytes(low) & ((1 << PAIRS) - 1)
}

/// The payment itself: the opening for the request's challenge, and the
/// note's own key signing that request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tap {
    pub opening: Opening,
    pub keys: PublicKeys,
    pub sig: HybridSig,
}
fn tap_digest(note: &NoteRecord, req: &Request) -> [u8; 32] {
    tagged_hash("selfname tap", &[&note.id(), &req.to_bytes()])
}
impl Tap {
    /// Callers journal `req` first ([`crate::wallet::Payer::pay`]).
    pub(crate) fn make(
        note: &NoteRecord,
        armed: &Armed,
        key: &KeyPair,
        req: &Request,
    ) -> Result<Self> {
        Ok(Self {
            opening: armed.open(challenge(note, req)),
            keys: key.public().clone(),
            sig: key.sign(SigPurpose::Offline, &tap_digest(note, req))?,
        })
    }
    /// Whether this pays `note` to `req`. Returns the challenge.
    pub fn check(&self, note: &NoteRecord, req: &Request) -> Result<u128> {
        let c = challenge(note, req);
        if self.opening.root(c) != Some(note.r) {
            return Err(Error::BadOpening);
        }
        if self.keys.commit() != note.tap_key || self.keys.role() != KeyRole::Wallet {
            return Err(Error::BadTapKey);
        }
        self.keys
            .verify(SigPurpose::Offline, &tap_digest(note, req), &self.sig)
            .map_err(|_| Error::BadTapKey)?;
        Ok(c)
    }
}
impl Encode for Tap {
    fn encode(&self, o: &mut Vec<u8>) {
        self.opening.encode(o);
        self.keys.encode(o);
        self.sig.encode(o);
    }
}
impl Decode for Tap {
    const MAX_BYTES: usize = OPENING_BYTES + PublicKeys::MAX_BYTES + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            opening: Decode::decode(r)?,
            keys: Decode::decode(r)?,
            sig: Decode::decode(r)?,
        })
    }
}
