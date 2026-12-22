//! The verifiable random function behind the witness lottery: only the
//! key holder can compute the value for a message, anyone can check it,
//! and there is exactly one value per key and message.
//!
//! This is the Ristretto VRF of the `schnorrkel` crate. It is classical,
//! not post-quantum: whoever breaks it can foresee and bias draws, but
//! coins and votes stay behind the hybrid signatures.

use crate::encoding::{Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::tagged_hash;
use alloc::vec::Vec;
use core::fmt;
use schnorrkel::context::{attach_rng, signing_context};
use schnorrkel::vrf::{VRFPreOut, VRFProof};
use schnorrkel::{ExpansionMode, Keypair, MiniSecretKey, PublicKey};
use zeroize::{Zeroize, Zeroizing};

pub const LOTTERY_KEY: usize = 32;
pub const LOTTERY_PROOF: usize = 96;

const CONTEXT: &[u8] = b"BHRAM2 lottery";
/// In Ristretto the identity, and only it, is encoded as zeros.
const IDENTITY: [u8; 32] = [0; 32];

fn transcript(msg: &[u8; 32]) -> merlin::Transcript {
    signing_context(CONTEXT).bytes(&tagged_hash("lottery/message", &[msg]))
}

/// Public lottery key. Always a canonical point other than the identity.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LotteryKey([u8; LOTTERY_KEY]);

impl LotteryKey {
    pub fn from_array(bytes: [u8; LOTTERY_KEY]) -> Result<Self> {
        let key = Self(bytes);
        key.point().map(|_| key)
    }
    pub fn as_bytes(&self) -> &[u8; LOTTERY_KEY] {
        &self.0
    }
    fn point(&self) -> Result<PublicKey> {
        if self.0 == IDENTITY {
            return Err(CoreError::BadPublicKey);
        }
        PublicKey::from_bytes(&self.0).map_err(|_| CoreError::BadPublicKey)
    }
    /// The value of `msg` under this key, if `proof` proves it.
    ///
    /// A key holder cannot choose the value, but can choose between keys
    /// and can stay silent. So a key must be registered before the
    /// messages it will be used on can be known.
    pub fn verify(&self, msg: &[u8; 32], proof: &LotteryProof) -> Result<[u8; 32]> {
        let (pre, dleq) = proof.parts()?;
        let (value, _) = self
            .point()?
            .vrf_verify(transcript(msg), &pre, &dleq)
            .map_err(|_| CoreError::BadSignature)?;
        Ok(value.make_bytes(b"BHRAM2 lottery value"))
    }
}
impl fmt::Debug for LotteryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LotteryKey({})", crate::hash::to_hex(&self.0))
    }
}
impl Encode for LotteryKey {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}
impl Decode for LotteryKey {
    const MAX_BYTES: usize = LOTTERY_KEY;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Self::from_array(r.array()?)
    }
}

/// The value as a curve point (32 bytes) and the proof that the key
/// made it (two scalars, 64 bytes), all canonical.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LotteryProof([u8; LOTTERY_PROOF]);

impl LotteryProof {
    pub fn from_array(bytes: [u8; LOTTERY_PROOF]) -> Result<Self> {
        let proof = Self(bytes);
        let (pre, _) = proof.parts()?;
        // The value is a point like a key: canonical, not the identity.
        LotteryKey::from_array(pre.0).map_err(|_| CoreError::BadSignature)?;
        Ok(proof)
    }
    pub fn as_bytes(&self) -> &[u8; LOTTERY_PROOF] {
        &self.0
    }
    fn parts(&self) -> Result<(VRFPreOut, VRFProof)> {
        let (pre, dleq) = self.0.split_at(32);
        let pre = VRFPreOut::from_bytes(pre).map_err(|_| CoreError::BadSignature)?;
        let dleq = VRFProof::from_bytes(dleq).map_err(|_| CoreError::BadSignature)?;
        Ok((pre, dleq))
    }
}
impl fmt::Debug for LotteryProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LotteryProof({})", crate::hash::to_hex(&self.0))
    }
}
impl Encode for LotteryProof {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}
impl Decode for LotteryProof {
    const MAX_BYTES: usize = LOTTERY_PROOF;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Self::from_array(r.array()?)
    }
}

/// The private half, inside [`crate::KeyPair`].
pub(crate) struct LotterySecret {
    /// Wiped on drop by `schnorrkel`.
    pair: Keypair,
    nonce_seed: Zeroizing<[u8; 32]>,
}
impl LotterySecret {
    pub(crate) fn from_seed(seed: &[u8; 32]) -> Result<Self> {
        let pair = MiniSecretKey::from_bytes(seed)
            .map_err(|_| CoreError::BadPublicKey)?
            .expand_to_keypair(ExpansionMode::Uniform);
        Ok(Self {
            pair,
            nonce_seed: Zeroizing::new(tagged_hash("key/lottery-nonce", &[seed])),
        })
    }
    pub(crate) fn key(&self) -> LotteryKey {
        LotteryKey(self.pair.public.to_bytes())
    }
    pub(crate) fn prove(&self, msg: &[u8; 32]) -> Result<LotteryProof> {
        let rng = MessageRng {
            seed: Zeroizing::new(tagged_hash(
                "lottery/nonce",
                &[self.nonce_seed.as_slice(), msg],
            )),
            block: 0,
        };
        let extra = attach_rng(merlin::Transcript::new(b"VRF"), rng);
        let (value, dleq, _) = self.pair.vrf_sign_extra(transcript(msg), extra);
        let mut out = [0; LOTTERY_PROOF];
        let (pre, rest) = out.split_at_mut(32);
        pre.copy_from_slice(&value.to_preout().0);
        rest.copy_from_slice(&dleq.to_bytes());
        LotteryProof::from_array(out)
    }
}

/// Secret bytes fixed by the key and the message, as in Ed25519, so a
/// proof is the same every time and needs no system randomness.
/// `schnorrkel` mixes them with its own secret nonce and the statement
/// being proved.
struct MessageRng {
    seed: Zeroizing<[u8; 32]>,
    block: u64,
}
impl rand_core::RngCore for MessageRng {
    fn next_u32(&mut self) -> u32 {
        let mut b = [0; 4];
        self.fill_bytes(&mut b);
        u32::from_le_bytes(b)
    }
    fn next_u64(&mut self) -> u64 {
        let mut b = [0; 8];
        self.fill_bytes(&mut b);
        u64::from_le_bytes(b)
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        for chunk in dest.chunks_mut(32) {
            let count = self.block.to_le_bytes();
            let mut bytes = tagged_hash("lottery/nonce-block", &[self.seed.as_slice(), &count]);
            self.block = self.block.wrapping_add(1);
            for (d, b) in chunk.iter_mut().zip(bytes) {
                *d = b;
            }
            bytes.zeroize();
        }
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> core::result::Result<(), rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}
impl rand_core::CryptoRng for MessageRng {}
