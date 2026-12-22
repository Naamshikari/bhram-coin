//! Canaries: public keys whose secrets nobody knows, made from a public
//! rule anybody can recheck. A valid signature under one is public proof
//! that its scheme can be broken in practice. See docs/KEYS.md.
//!
//! - Ed25519: a point of prime order found by hashing. Its discrete
//!   logarithm is unknown to everyone, so a signature shows that
//!   discrete logarithms can be taken, which is what a quantum computer
//!   running Shor's algorithm does.
//! - ML-DSA 44, 65 and 87: a public matrix seed and a `t1` filled by
//!   hashing. Such a key almost surely has no short secret at all, so a
//!   signature needs a forgery that works without one. A break that only
//!   recovers secrets from real keys does NOT open these canaries.

use crate::encoding::{put_bytes, Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, OwnerCommit};
use crate::keys::{ED_SIG, ML65_PUB, ML65_SIG, ML87_PUB, ML87_SIG};
use crate::params::NETWORK_ID;
use alloc::vec::Vec;
use ed25519_dalek::VerifyingKey;
use ml_dsa::{EncodedVerifyingKey, MlDsa44, MlDsa65, MlDsa87, MlDsaParams};
use sha3::digest::{ExtendableOutput, Update, XofReader};

pub const ML44_PUB: usize = 1312;
pub const ML44_SIG: usize = 2420;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum CanaryScheme {
    Ed25519 = 0,
    MlDsa44 = 1,
    MlDsa65 = 2,
    MlDsa87 = 3,
}
impl CanaryScheme {
    pub const ALL: [Self; 4] = [Self::Ed25519, Self::MlDsa44, Self::MlDsa65, Self::MlDsa87];
    fn sig_len(self) -> usize {
        match self {
            Self::Ed25519 => ED_SIG,
            Self::MlDsa44 => ML44_SIG,
            Self::MlDsa65 => ML65_SIG,
            Self::MlDsa87 => ML87_SIG,
        }
    }
    fn pub_len(self) -> usize {
        match self {
            Self::Ed25519 => 32,
            Self::MlDsa44 => ML44_PUB,
            Self::MlDsa65 => ML65_PUB,
            Self::MlDsa87 => ML87_PUB,
        }
    }
    fn name(self) -> &'static [u8] {
        match self {
            Self::Ed25519 => b"ed25519",
            Self::MlDsa44 => b"ml-dsa-44",
            Self::MlDsa65 => b"ml-dsa-65",
            Self::MlDsa87 => b"ml-dsa-87",
        }
    }
}

/// One canary. Several per scheme can exist; the ledger says which count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Canary {
    pub scheme: CanaryScheme,
    pub index: u32,
}

impl Canary {
    /// The public key, by the public rule.
    pub fn public_key(&self) -> Result<Vec<u8>> {
        match self.scheme {
            CanaryScheme::Ed25519 => self.ed25519().map(|k| k.as_bytes().to_vec()),
            s => {
                let mut out = alloc::vec![0; s.pub_len()];
                let seed = tagged_hash("canary", &[s.name(), &self.index.to_le_bytes()]);
                let mut xof = sha3::Shake256::default();
                xof.update(b"BHRAM2 canary key");
                xof.update(&seed);
                xof.finalize_xof().read(&mut out);
                Ok(out)
            }
        }
    }
    /// Hash to a point, times the cofactor, until it is of prime order.
    fn ed25519(&self) -> Result<VerifyingKey> {
        for counter in 0u32..256 {
            let bytes = tagged_hash(
                "canary",
                &[
                    b"ed25519",
                    &self.index.to_le_bytes(),
                    &counter.to_le_bytes(),
                ],
            );
            let Ok(point) = VerifyingKey::from_bytes(&bytes) else {
                continue;
            };
            let key = VerifyingKey::from(point.to_edwards().mul_by_cofactor());
            if !key.is_weak() {
                return Ok(key);
            }
        }
        Err(CoreError::BadPublicKey)
    }
    /// What a claimant has the canary sign: it names who is paid, so a
    /// copy of the claim seen on the network is worth nothing to anyone
    /// else.
    pub fn message(&self, claimant: &OwnerCommit) -> [u8; 32] {
        tagged_hash(
            "canary/claim",
            &[&[self.scheme as u8], &self.index.to_le_bytes(), &claimant.0],
        )
    }
    /// Is `sig` a valid signature by this canary for `claimant`?
    pub fn verify(&self, claimant: &OwnerCommit, sig: &[u8]) -> Result<()> {
        let public = self.public_key()?;
        verify_scheme(self.scheme, &public, &self.message(claimant), sig)
    }
}

/// The check every canary uses, for any key of the scheme.
pub(crate) fn verify_scheme(
    scheme: CanaryScheme,
    public: &[u8],
    msg: &[u8; 32],
    sig: &[u8],
) -> Result<()> {
    let ctx = NETWORK_ID.as_bytes();
    fn ml<P: MlDsaParams>(public: &[u8], msg: &[u8], ctx: &[u8], sig: &[u8]) -> Result<()> {
        let key =
            EncodedVerifyingKey::<P>::try_from(public).map_err(|_| CoreError::BadPublicKey)?;
        let key = ml_dsa::VerifyingKey::<P>::decode(&key);
        let sig = ml_dsa::Signature::<P>::try_from(sig).map_err(|_| CoreError::BadSignature)?;
        if key.verify_with_context(msg, ctx, &sig) {
            Ok(())
        } else {
            Err(CoreError::BadSignature)
        }
    }
    match scheme {
        CanaryScheme::Ed25519 => {
            let key: [u8; 32] = public.try_into().map_err(|_| CoreError::BadPublicKey)?;
            let key = VerifyingKey::from_bytes(&key).map_err(|_| CoreError::BadPublicKey)?;
            let sig: [u8; ED_SIG] = sig.try_into().map_err(|_| CoreError::BadSignature)?;
            key.verify_strict(msg, &ed25519_dalek::Signature::from_bytes(&sig))
                .map_err(|_| CoreError::BadSignature)
        }
        CanaryScheme::MlDsa44 => ml::<MlDsa44>(public, msg, ctx, sig),
        CanaryScheme::MlDsa65 => ml::<MlDsa65>(public, msg, ctx, sig),
        CanaryScheme::MlDsa87 => ml::<MlDsa87>(public, msg, ctx, sig),
    }
}

impl Encode for Canary {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.scheme as u8);
        self.index.encode(out);
    }
}
impl Decode for Canary {
    const MAX_BYTES: usize = 5;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let scheme = match r.u8()? {
            0 => CanaryScheme::Ed25519,
            1 => CanaryScheme::MlDsa44,
            2 => CanaryScheme::MlDsa65,
            3 => CanaryScheme::MlDsa87,
            _ => return Err(CoreError::Invalid("canary scheme")),
        };
        Ok(Self {
            scheme,
            index: r.u32()?,
        })
    }
}

/// A claim that a canary was opened. See [`crate::Payload::CanaryClaim`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanaryClaim {
    pub canary: Canary,
    /// Who is paid the reward.
    pub claimant: OwnerCommit,
    pub sig: Vec<u8>,
}
impl Encode for CanaryClaim {
    fn encode(&self, out: &mut Vec<u8>) {
        self.canary.encode(out);
        self.claimant.encode(out);
        put_bytes(out, &self.sig);
    }
}
impl Decode for CanaryClaim {
    const MAX_BYTES: usize = 5 + 32 + 4 + ML87_SIG;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let canary: Canary = Decode::decode(r)?;
        let claimant = Decode::decode(r)?;
        let sig = r.bytes(ML87_SIG, "canary signature")?;
        if sig.len() != canary.scheme.sig_len() {
            return Err(CoreError::Invalid("canary signature"));
        }
        Ok(Self {
            canary,
            claimant,
            sig,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyPair, KeyRole};
    use ml_dsa::Keypair as _;

    /// The check accepts a real signature, so a canary that is opened is
    /// recognised. Shown with keys whose secret is known.
    #[test]
    fn the_check_accepts_what_a_secret_holder_signs() {
        let msg = [5; 32];
        let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
        let ed = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
        use ed25519_dalek::Signer as _;
        let sig = ed.sign(&msg).to_bytes();
        verify_scheme(
            CanaryScheme::Ed25519,
            ed.verifying_key().as_bytes(),
            &msg,
            &sig,
        )
        .unwrap();
        assert!(verify_scheme(CanaryScheme::Ed25519, k.public().ed25519(), &msg, &sig).is_err());
        let pair = ml_dsa::SigningKey::<MlDsa44>::from_seed(&[4; 32].into());
        let sig = pair
            .expanded_key()
            .sign_deterministic(&msg, NETWORK_ID.as_bytes())
            .unwrap()
            .encode();
        let public = pair.verifying_key().encode();
        verify_scheme(
            CanaryScheme::MlDsa44,
            public.as_slice(),
            &msg,
            sig.as_slice(),
        )
        .unwrap();
        let other = [6; 32];
        assert!(verify_scheme(
            CanaryScheme::MlDsa44,
            public.as_slice(),
            &other,
            sig.as_slice()
        )
        .is_err());
    }
}
