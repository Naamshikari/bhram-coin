//! Hybrid keys: Ed25519 and ML-DSA-65, always both.
//!
//! There is no single-signature form anywhere in the types, so a
//! message stripped of its post-quantum half cannot be expressed.

use crate::encoding::{Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, OwnerCommit};
use crate::lottery::{LotteryKey, LotteryProof, LotterySecret};
use crate::mnemonic::Mnemonic;
use crate::params::NETWORK_ID;
use crate::Address;
use alloc::{boxed::Box, vec::Vec};
use core::fmt;
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use ml_dsa::{EncodedVerifyingKey, Keypair as _, MlDsa65};
use zeroize::{Zeroize, Zeroizing};

pub const ED_PUB: usize = 32;
pub const ED_SIG: usize = 64;
pub const ML_PUB: usize = 1952;
pub const ML_SIG: usize = 3309;

/// What a key is for. Wallet and validator keys from one phrase are
/// unrelated, so a leaked validator key does not open the wallet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRole {
    Wallet,
    Validator,
}
impl KeyRole {
    fn tag(self) -> &'static [u8] {
        match self {
            Self::Wallet => b"wallet",
            Self::Validator => b"validator",
        }
    }
}

/// What is being signed. Part of the signed bytes, so a signature made
/// for one purpose is never valid for another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SigPurpose {
    Transaction,
    Proposal,
    Prevote,
    Precommit,
    /// Peer network handshake.
    Handshake,
    /// Offline cash: hops, invitations, session messages.
    Offline,
}
impl SigPurpose {
    fn tag(self) -> &'static str {
        match self {
            Self::Transaction => "sign/transaction",
            Self::Proposal => "sign/proposal",
            Self::Prevote => "sign/prevote",
            Self::Precommit => "sign/precommit",
            Self::Handshake => "sign/handshake",
            Self::Offline => "sign/offline",
        }
    }
}

/// The 32 bytes both halves sign: purpose, network, the signer's own
/// commitment (which covers both public keys) and the message digest.
/// Naming both keys stops one half being reused under another partner.
fn signing_hash(purpose: SigPurpose, signer: &OwnerCommit, digest: &[u8; 32]) -> [u8; 32] {
    tagged_hash(purpose.tag(), &[&signer.0, digest])
}

/// Both public keys. Construction checks the Ed25519 half: canonical
/// encoding, on the curve, and not one of the small-order points whose
/// signatures anyone can make.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicKeys {
    ed: VerifyingKey,
    ml: Box<[u8; ML_PUB]>,
}

impl PublicKeys {
    pub fn new(ed: &[u8; ED_PUB], ml: &[u8; ML_PUB]) -> Result<Self> {
        let key = VerifyingKey::from_bytes(ed).map_err(|_| CoreError::BadPublicKey)?;
        if key.is_weak() || key.to_edwards().compress().as_bytes() != ed {
            return Err(CoreError::BadPublicKey);
        }
        Ok(Self {
            ed: key,
            ml: Box::new(*ml),
        })
    }
    pub fn ed25519(&self) -> &[u8; ED_PUB] {
        self.ed.as_bytes()
    }
    pub fn ml_dsa(&self) -> &[u8; ML_PUB] {
        &self.ml
    }
    pub fn commit(&self) -> OwnerCommit {
        OwnerCommit(tagged_hash(
            "owner",
            &[self.ed.as_bytes(), self.ml.as_slice()],
        ))
    }
    pub fn address(&self) -> Address {
        Address(self.commit())
    }
    /// Both halves must verify. Ed25519 uses the strict rule (no
    /// small-order points, reduced `s`), so nobody but the signer can
    /// turn a valid signature into another, and all nodes agree.
    pub fn verify(&self, purpose: SigPurpose, digest: &[u8; 32], sig: &HybridSig) -> Result<()> {
        let msg = signing_hash(purpose, &self.commit(), digest);
        let ed_sig = ed25519_dalek::Signature::from_bytes(&sig.ed);
        self.ed
            .verify_strict(&msg, &ed_sig)
            .map_err(|_| CoreError::BadSignature)?;
        let enc = EncodedVerifyingKey::<MlDsa65>::try_from(self.ml.as_slice())
            .map_err(|_| CoreError::BadPublicKey)?;
        let key = ml_dsa::VerifyingKey::<MlDsa65>::decode(&enc);
        let ml_sig = ml_dsa::Signature::<MlDsa65>::try_from(sig.ml.as_slice())
            .map_err(|_| CoreError::BadSignature)?;
        if key.verify_with_context(&msg, NETWORK_ID.as_bytes(), &ml_sig) {
            Ok(())
        } else {
            Err(CoreError::BadSignature)
        }
    }
}
impl fmt::Debug for PublicKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKeys({:?})", self.address())
    }
}
impl Encode for PublicKeys {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.ed.as_bytes());
        out.extend_from_slice(self.ml.as_slice());
    }
}
impl Decode for PublicKeys {
    const MAX_BYTES: usize = ED_PUB + ML_PUB;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let ed = r.array()?;
        let ml = r.array()?;
        Self::new(&ed, &ml)
    }
}

/// An Ed25519 and an ML-DSA-65 signature over the same bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct HybridSig {
    ed: [u8; ED_SIG],
    ml: Box<[u8; ML_SIG]>,
}
impl HybridSig {
    pub const BYTES: usize = ED_SIG + ML_SIG;
}
impl fmt::Debug for HybridSig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridSig(..)")
    }
}
impl Encode for HybridSig {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.ed);
        out.extend_from_slice(self.ml.as_slice());
    }
}
impl Decode for HybridSig {
    const MAX_BYTES: usize = Self::BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            ed: r.array()?,
            ml: Box::new(r.array()?),
        })
    }
}

/// Both private signing keys and the lottery key. Wiped on drop, never
/// printed.
pub struct KeyPair {
    ed: SigningKey,
    ml: Box<ml_dsa::SigningKey<MlDsa65>>,
    lottery: LotterySecret,
    public: PublicKeys,
}

impl KeyPair {
    /// Key number `index` of `role` from a recovery phrase.
    /// `passphrase` is the optional BIP39 extra word (`""` for none).
    pub fn from_mnemonic(
        phrase: &Mnemonic,
        passphrase: &str,
        role: KeyRole,
        index: u32,
    ) -> Result<Self> {
        Self::derive(phrase.seed(passphrase).as_slice(), role.tag(), index)
    }

    /// From one 32-byte secret, for tests and simulators. Wallets and
    /// validators use [`KeyPair::from_mnemonic`].
    pub fn from_seed(seed: &[u8; 32]) -> Result<Self> {
        Self::derive(seed, b"raw-seed", 0)
    }

    /// Independent secrets from one, so no scheme learns anything about
    /// another's key.
    fn derive(secret: &[u8], role: &[u8], index: u32) -> Result<Self> {
        let half =
            |alg: &str| Zeroizing::new(tagged_hash(alg, &[role, &index.to_le_bytes(), secret]));
        let ed = SigningKey::from_bytes(&half("key/ed25519"));
        let mut ml_seed = (*half("key/ml-dsa-65")).into();
        let ml = Box::new(ml_dsa::SigningKey::<MlDsa65>::from_seed(&ml_seed));
        ml_seed.zeroize();
        let ml_pub: [u8; ML_PUB] = ml
            .verifying_key()
            .encode()
            .as_slice()
            .try_into()
            .map_err(|_| CoreError::BadPublicKey)?;
        let public = PublicKeys::new(ed.verifying_key().as_bytes(), &ml_pub)?;
        Ok(Self {
            ed,
            ml,
            lottery: LotterySecret::from_seed(&half("key/lottery"))?,
            public,
        })
    }

    pub fn public(&self) -> &PublicKeys {
        &self.public
    }
    pub fn commit(&self) -> OwnerCommit {
        self.public.commit()
    }
    pub fn address(&self) -> Address {
        self.public.address()
    }

    /// Registered with a bond; see [`LotteryKey::verify`].
    pub fn lottery_key(&self) -> LotteryKey {
        self.lottery.key()
    }
    /// This key's lottery value for `msg`, with its proof. Deterministic.
    pub fn lottery_prove(&self, msg: &[u8; 32]) -> Result<LotteryProof> {
        self.lottery.prove(msg)
    }

    /// Sign a 32-byte digest. Deterministic: the same call gives the
    /// same bytes, so a resend is identical.
    pub fn sign(&self, purpose: SigPurpose, digest: &[u8; 32]) -> Result<HybridSig> {
        let msg = signing_hash(purpose, &self.commit(), digest);
        let ml = self
            .ml
            .expanded_key()
            .sign_deterministic(&msg, NETWORK_ID.as_bytes())
            .map_err(|_| CoreError::BadSignature)?;
        Ok(HybridSig {
            ed: self.ed.sign(&msg).to_bytes(),
            ml: Box::new(
                ml.encode()
                    .as_slice()
                    .try_into()
                    .map_err(|_| CoreError::BadSignature)?,
            ),
        })
    }
}
impl fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyPair({:?}, secrets hidden)", self.address())
    }
}
