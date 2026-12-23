//! Hybrid keys: Ed25519 and ML-DSA, always both, and a commitment to a
//! hash-based backup key. Wallets use ML-DSA-87; validators ML-DSA-65,
//! which keeps votes small.
//!
//! There is no single-signature form anywhere in the types, so a
//! message stripped of its post-quantum half cannot be expressed.

use crate::backup::BackupKeyPair;
use crate::chain::ChainSecret;
use crate::encoding::{Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, Hash32, OwnerCommit};
use crate::mnemonic::Mnemonic;
use crate::params::NETWORK_ID;
use crate::Address;
use alloc::{boxed::Box, vec::Vec};
use core::fmt;
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use ml_dsa::{EncodedVerifyingKey, Keypair as _, MlDsa65, MlDsa87, MlDsaParams};
use zeroize::{Zeroize, Zeroizing};

pub const ED_PUB: usize = 32;
pub const ED_SIG: usize = 64;
pub const ML87_PUB: usize = 2592;
pub const ML87_SIG: usize = 4627;
pub const ML65_PUB: usize = 1952;
pub const ML65_SIG: usize = 3309;
const WALLET: u8 = 0;
const VALIDATOR: u8 = 1;

/// What a key is for. Wallet and validator keys from one phrase are
/// unrelated, so a leaked validator key does not open the wallet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRole {
    Wallet,
    Validator,
}
impl KeyRole {
    pub(crate) fn tag(self) -> &'static [u8] {
        match self {
            Self::Wallet => b"wallet",
            Self::Validator => b"validator",
        }
    }
    pub(crate) fn raw_tag(self) -> &'static [u8] {
        match self {
            Self::Wallet => b"raw-seed/wallet",
            Self::Validator => b"raw-seed/validator",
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
    /// A member's vote on online payments (bhram-vote).
    Echo,
    /// A numbered list of payments in a member's stream (bhram-vote).
    Packet,
    /// A bond key gives itself a new vote key (bhram-vote).
    Bond,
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
            Self::Echo => "sign/echo",
            Self::Packet => "sign/packet",
            Self::Bond => "sign/bond",
        }
    }
}

/// The 32 bytes both halves sign: purpose, network, the signer's own
/// commitment (which covers both public keys) and the message digest.
/// Naming both keys stops one half being reused under another partner.
fn signing_hash(purpose: SigPurpose, signer: &OwnerCommit, digest: &[u8; 32]) -> [u8; 32] {
    tagged_hash(purpose.tag(), &[&signer.0, digest])
}

#[derive(Clone, PartialEq, Eq)]
enum MlPublic {
    Wallet(Box<[u8; ML87_PUB]>),
    Validator(Box<[u8; ML65_PUB]>),
}

/// The public keys of one signer. Construction checks the Ed25519 half:
/// canonical encoding, on the curve, and not one of the small-order
/// points whose signatures anyone can make.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicKeys {
    ed: VerifyingKey,
    ml: MlPublic,
    backup: Hash32,
}

fn ed_key(ed: &[u8; ED_PUB]) -> Result<VerifyingKey> {
    let key = VerifyingKey::from_bytes(ed).map_err(|_| CoreError::BadPublicKey)?;
    if key.is_weak() || key.to_edwards().compress().as_bytes() != ed {
        return Err(CoreError::BadPublicKey);
    }
    Ok(key)
}

impl PublicKeys {
    /// `backup` is [`crate::BackupPublic::hash`].
    pub fn wallet(ed: &[u8; ED_PUB], ml: &[u8; ML87_PUB], backup: Hash32) -> Result<Self> {
        Ok(Self {
            ed: ed_key(ed)?,
            ml: MlPublic::Wallet(Box::new(*ml)),
            backup,
        })
    }
    /// `backup` is [`crate::BackupPublic::hash`] of the validator's own
    /// backup key, for a release that has to replace broken vote keys.
    pub fn validator(ed: &[u8; ED_PUB], ml: &[u8; ML65_PUB], backup: Hash32) -> Result<Self> {
        Ok(Self {
            ed: ed_key(ed)?,
            ml: MlPublic::Validator(Box::new(*ml)),
            backup,
        })
    }
    pub fn role(&self) -> KeyRole {
        match self.ml {
            MlPublic::Wallet(_) => KeyRole::Wallet,
            MlPublic::Validator(_) => KeyRole::Validator,
        }
    }
    pub fn ed25519(&self) -> &[u8; ED_PUB] {
        self.ed.as_bytes()
    }
    /// ML-DSA-87 for a wallet, ML-DSA-65 for a validator.
    pub fn ml_dsa(&self) -> &[u8] {
        match &self.ml {
            MlPublic::Wallet(ml) => ml.as_slice(),
            MlPublic::Validator(ml) => ml.as_slice(),
        }
    }
    /// Hash of the backup key.
    pub fn backup(&self) -> &Hash32 {
        &self.backup
    }
    /// Hash of the two normal keys alone, which a recovery shows in
    /// their place.
    pub fn normal_hash(&self) -> Hash32 {
        Hash32(tagged_hash(
            "normal-keys",
            &[self.ed.as_bytes(), self.ml_dsa()],
        ))
    }
    /// Can a backup key speak for this one? See [`KeyPair::device`].
    pub fn has_backup(&self) -> bool {
        self.backup != no_backup()
    }
    pub fn commit(&self) -> OwnerCommit {
        let normal = self.normal_hash();
        match &self.ml {
            MlPublic::Wallet(_) => wallet_commit(&normal, &self.backup),
            MlPublic::Validator(_) => {
                OwnerCommit(tagged_hash("validator", &[&normal.0, &self.backup.0]))
            }
        }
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
        match (&self.ml, &sig.ml) {
            (MlPublic::Wallet(ml), MlSig::Wallet(sig)) => {
                verify_ml::<MlDsa87>(ml.as_slice(), &msg, sig.as_slice())
            }
            (MlPublic::Validator(ml), MlSig::Validator(sig)) => {
                verify_ml::<MlDsa65>(ml.as_slice(), &msg, sig.as_slice())
            }
            _ => Err(CoreError::BadSignature),
        }
    }
}

/// Stands where the hash of a backup key would. It is the hash of a name
/// under another tag, so nobody can show a key for it.
fn no_backup() -> Hash32 {
    Hash32(tagged_hash("no-backup-key", &[]))
}

/// The owner commitment of a wallet, from the hashes of its normal keys
/// and of its backup key.
pub(crate) fn wallet_commit(normal: &Hash32, backup: &Hash32) -> OwnerCommit {
    OwnerCommit(tagged_hash("owner", &[&normal.0, &backup.0]))
}

fn verify_ml<P: MlDsaParams>(key: &[u8], msg: &[u8; 32], sig: &[u8]) -> Result<()> {
    let key = EncodedVerifyingKey::<P>::try_from(key).map_err(|_| CoreError::BadPublicKey)?;
    let key = ml_dsa::VerifyingKey::<P>::decode(&key);
    let sig = ml_dsa::Signature::<P>::try_from(sig).map_err(|_| CoreError::BadSignature)?;
    if key.verify_with_context(msg, NETWORK_ID.as_bytes(), &sig) {
        Ok(())
    } else {
        Err(CoreError::BadSignature)
    }
}
fn sign_ml<P: MlDsaParams, const N: usize>(
    key: &ml_dsa::SigningKey<P>,
    msg: &[u8; 32],
) -> Result<Box<[u8; N]>> {
    let sig = key
        .expanded_key()
        .sign_deterministic(msg, NETWORK_ID.as_bytes())
        .map_err(|_| CoreError::BadSignature)?;
    let bytes = sig.encode().as_slice().try_into();
    Ok(Box::new(bytes.map_err(|_| CoreError::BadSignature)?))
}
/// The private key of a 32-byte seed and its encoded public key.
fn ml_pair<P: MlDsaParams, const N: usize>(
    seed: &[u8; 32],
) -> Result<(Box<ml_dsa::SigningKey<P>>, [u8; N])> {
    let mut seed = (*seed).into();
    let key = Box::new(ml_dsa::SigningKey::<P>::from_seed(&seed));
    seed.zeroize();
    let public = key.verifying_key().encode().as_slice().try_into();
    Ok((key, public.map_err(|_| CoreError::BadPublicKey)?))
}

impl fmt::Debug for PublicKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKeys({:?}, {:?})", self.role(), self.address())
    }
}
impl Encode for PublicKeys {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(match self.role() {
            KeyRole::Wallet => WALLET,
            KeyRole::Validator => VALIDATOR,
        });
        out.extend_from_slice(self.ed.as_bytes());
        out.extend_from_slice(self.ml_dsa());
        self.backup.encode(out);
    }
}
impl Decode for PublicKeys {
    const MAX_BYTES: usize = 1 + ED_PUB + ML87_PUB + 32;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        match r.u8()? {
            WALLET => Self::wallet(&r.array()?, &r.array()?, Decode::decode(r)?),
            VALIDATOR => Self::validator(&r.array()?, &r.array()?, Decode::decode(r)?),
            _ => Err(CoreError::Invalid("key type")),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum MlSig {
    Wallet(Box<[u8; ML87_SIG]>),
    Validator(Box<[u8; ML65_SIG]>),
}

/// An Ed25519 and an ML-DSA signature over the same bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct HybridSig {
    ed: [u8; ED_SIG],
    ml: MlSig,
}
impl HybridSig {
    pub const WALLET_BYTES: usize = 1 + ED_SIG + ML87_SIG;
    pub const VALIDATOR_BYTES: usize = 1 + ED_SIG + ML65_SIG;

    pub fn role(&self) -> KeyRole {
        match self.ml {
            MlSig::Wallet(_) => KeyRole::Wallet,
            MlSig::Validator(_) => KeyRole::Validator,
        }
    }
    /// For votes, which only validator keys make.
    pub(crate) fn decode_validator(r: &mut Reader<'_>) -> Result<Self> {
        let sig = Self::decode(r)?;
        match sig.role() {
            KeyRole::Validator => Ok(sig),
            KeyRole::Wallet => Err(CoreError::Invalid("vote signature")),
        }
    }
}
impl fmt::Debug for HybridSig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HybridSig({:?}, ..)", self.role())
    }
}
impl Encode for HybridSig {
    fn encode(&self, out: &mut Vec<u8>) {
        let (role, ml) = match &self.ml {
            MlSig::Wallet(ml) => (WALLET, ml.as_slice()),
            MlSig::Validator(ml) => (VALIDATOR, ml.as_slice()),
        };
        out.push(role);
        out.extend_from_slice(&self.ed);
        out.extend_from_slice(ml);
    }
}
impl Decode for HybridSig {
    const MAX_BYTES: usize = Self::WALLET_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let role = r.u8()?;
        let ed = r.array()?;
        let ml = match role {
            WALLET => MlSig::Wallet(Box::new(r.array()?)),
            VALIDATOR => MlSig::Validator(Box::new(r.array()?)),
            _ => return Err(CoreError::Invalid("signature type")),
        };
        Ok(Self { ed, ml })
    }
}

enum MlSecret {
    Wallet(Box<ml_dsa::SigningKey<MlDsa87>>),
    Validator(Box<ml_dsa::SigningKey<MlDsa65>>),
}

/// The private signing keys and the leader chain seed. Wiped on drop,
/// never printed. The backup key is not in here, only the hash of its
/// public half; see [`BackupKeyPair`].
pub struct KeyPair {
    ed: SigningKey,
    ml: MlSecret,
    chain_seed: Zeroizing<[u8; 32]>,
    public: PublicKeys,
}

impl KeyPair {
    /// Key number `index` of `role` from a recovery phrase.
    /// `passphrase` is the optional BIP39 extra word (`""` for none).
    ///
    /// A wallet key takes much longer than a validator key, because its
    /// address needs the public backup key: keep it, do not derive it
    /// again for every use.
    pub fn from_mnemonic(
        phrase: &Mnemonic,
        passphrase: &str,
        role: KeyRole,
        index: u32,
    ) -> Result<Self> {
        let seed = phrase.seed(passphrase);
        Self::derive(seed.as_slice(), role, role.tag(), index)
    }

    /// From one 32-byte secret, for tests and simulators. Wallets and
    /// validators use [`KeyPair::from_mnemonic`].
    pub fn from_seed(seed: &[u8; 32], role: KeyRole) -> Result<Self> {
        Self::derive(seed, role, role.raw_tag(), 0)
    }

    /// A key that lives in one device and dies with it: for one offline
    /// note, a phone's chip, a keeper. It has no backup key, so no
    /// recovery can ever name it and it can do nothing under the
    /// emergency lock. Quick to make: the backup key is the slow part.
    /// Not for a wallet: whoever loses the seed loses what it owns.
    ///
    /// Never the same key as [`KeyPair::from_seed`] of the same seed.
    pub fn device(seed: &[u8; 32], role: KeyRole) -> Result<Self> {
        let tag: &[u8] = match role {
            KeyRole::Wallet => b"device-wallet",
            KeyRole::Validator => b"device-validator",
        };
        Self::with_backup(seed, role, tag, 0, no_backup())
    }

    fn derive(secret: &[u8], role: KeyRole, tag: &[u8], index: u32) -> Result<Self> {
        let backup = BackupKeyPair::derive(secret, tag, index)?.public().hash();
        Self::with_backup(secret, role, tag, index, backup)
    }

    /// Independent secrets from one, so no scheme learns anything about
    /// another's key.
    fn with_backup(
        secret: &[u8],
        role: KeyRole,
        tag: &[u8],
        index: u32,
        backup: Hash32,
    ) -> Result<Self> {
        let part =
            |alg: &str| Zeroizing::new(tagged_hash(alg, &[tag, &index.to_le_bytes(), secret]));
        let ed = SigningKey::from_bytes(&part("key/ed25519"));
        let ed_pub = *ed.verifying_key().as_bytes();
        let (ml, public) = match role {
            KeyRole::Wallet => {
                let (ml, ml_pub) = ml_pair(&part("key/ml-dsa-87"))?;
                (
                    MlSecret::Wallet(ml),
                    PublicKeys::wallet(&ed_pub, &ml_pub, backup)?,
                )
            }
            KeyRole::Validator => {
                let (ml, ml_pub) = ml_pair(&part("key/ml-dsa-65"))?;
                (
                    MlSecret::Validator(ml),
                    PublicKeys::validator(&ed_pub, &ml_pub, backup)?,
                )
            }
        };
        Ok(Self {
            ed,
            ml,
            chain_seed: part("key/leader-chain"),
            public,
        })
    }

    pub fn role(&self) -> KeyRole {
        self.public.role()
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

    /// Leader chain `number` from `first_height`, for registration with
    /// a bond or [`crate::Payload::RegisterChain`]. About a second of
    /// work; keep it. Always the same for the same words and numbers.
    pub fn leader_chain(&self, number: u32, first_height: u64) -> ChainSecret {
        ChainSecret::new(self.commit(), &self.chain_seed, number, first_height)
    }

    /// Sign a 32-byte digest. Deterministic: the same call gives the
    /// same bytes, so a resend is identical.
    pub fn sign(&self, purpose: SigPurpose, digest: &[u8; 32]) -> Result<HybridSig> {
        let msg = signing_hash(purpose, &self.commit(), digest);
        Ok(HybridSig {
            ed: self.ed.sign(&msg).to_bytes(),
            ml: match &self.ml {
                MlSecret::Wallet(key) => MlSig::Wallet(sign_ml(key, &msg)?),
                MlSecret::Validator(key) => MlSig::Validator(sign_ml(key, &msg)?),
            },
        })
    }
}
impl fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyPair({:?}, secrets hidden)", self.address())
    }
}
