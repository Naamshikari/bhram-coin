//! The backup key of a wallet or validator: SLH-DSA-SHA2-256s (FIPS 205,
//! category 5).
//!
//! Its safety rests on SHA-2 alone, so it holds even if both normal
//! signature schemes fall. An address commits to its hash; the key
//! itself and its 29,792-byte signature appear only in a recovery.

use crate::encoding::{Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, Hash32};
use crate::keys::KeyRole;
use crate::mnemonic::Mnemonic;
use crate::params::NETWORK_ID;
use alloc::{boxed::Box, vec::Vec};
use core::fmt;
use slh_dsa::{Sha2_256s, Signature, SigningKey, VerifyingKey};
use zeroize::Zeroizing;

pub const BACKUP_PUB: usize = 64;
pub const BACKUP_SIG: usize = 29_792;

fn signing_hash(digest: &[u8; 32]) -> [u8; 32] {
    tagged_hash("sign/recovery", &[digest])
}

/// Public backup key. Any 64 bytes are a well-formed key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BackupPublic(pub [u8; BACKUP_PUB]);

impl BackupPublic {
    /// What the address commits to and every normal signer shows.
    pub fn hash(&self) -> Hash32 {
        Hash32(tagged_hash("backup-key", &[&self.0]))
    }
    pub fn verify(&self, digest: &[u8; 32], sig: &BackupSig) -> Result<()> {
        let key = VerifyingKey::<Sha2_256s>::try_from(self.0.as_slice())
            .map_err(|_| CoreError::BadPublicKey)?;
        let sig = Signature::<Sha2_256s>::try_from(sig.0.as_slice())
            .map_err(|_| CoreError::BadSignature)?;
        key.try_verify_with_context(&signing_hash(digest), NETWORK_ID.as_bytes(), &sig)
            .map_err(|_| CoreError::BadSignature)
    }
}
impl fmt::Debug for BackupPublic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BackupPublic({})", self.hash())
    }
}
impl Encode for BackupPublic {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}
impl Decode for BackupPublic {
    const MAX_BYTES: usize = BACKUP_PUB;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(r.array()?))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct BackupSig(Box<[u8; BACKUP_SIG]>);

impl BackupSig {
    /// Stands in the place of the signature while it is being made.
    pub(crate) fn blank() -> Self {
        Self(Box::new([0; BACKUP_SIG]))
    }
}
impl fmt::Debug for BackupSig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackupSig(..)")
    }
}
impl Encode for BackupSig {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.0.as_slice());
    }
}
impl Decode for BackupSig {
    const MAX_BYTES: usize = BACKUP_SIG;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(Box::new(r.array()?)))
    }
}

/// Private backup key. Wiped on drop, never printed. Needed only to
/// recover; normal use holds just its public hash.
pub struct BackupKeyPair {
    key: SigningKey<Sha2_256s>,
    public: BackupPublic,
}
impl BackupKeyPair {
    /// The backup of key `index` of `role` of the same recovery phrase.
    pub fn from_mnemonic(
        phrase: &Mnemonic,
        passphrase: &str,
        role: KeyRole,
        index: u32,
    ) -> Result<Self> {
        Self::derive(phrase.seed(passphrase).as_slice(), role.tag(), index)
    }
    /// The backup of [`crate::KeyPair::from_seed`] with the same seed.
    pub fn from_seed(seed: &[u8; 32], role: KeyRole) -> Result<Self> {
        Self::derive(seed, role.raw_tag(), 0)
    }
    pub(crate) fn derive(secret: &[u8], role: &[u8], index: u32) -> Result<Self> {
        let part = |name: &str| {
            let parts: [&[u8]; 3] = [role, &index.to_le_bytes(), secret];
            Zeroizing::new(tagged_hash(name, &parts))
        };
        let key = SigningKey::<Sha2_256s>::slh_keygen_internal(
            part("key/slh-dsa/sk-seed").as_slice(),
            part("key/slh-dsa/sk-prf").as_slice(),
            part("key/slh-dsa/pk-seed").as_slice(),
        );
        let public: &VerifyingKey<Sha2_256s> = key.as_ref();
        let public = public
            .to_bytes()
            .as_slice()
            .try_into()
            .map(BackupPublic)
            .map_err(|_| CoreError::BadPublicKey)?;
        Ok(Self { key, public })
    }
    pub fn public(&self) -> &BackupPublic {
        &self.public
    }
    /// Deterministic. Takes a second or more. The result is verified
    /// before it is returned: a hardware fault while making a hash-based
    /// signature can give away the key.
    pub fn sign(&self, digest: &[u8; 32]) -> Result<BackupSig> {
        let sig = self
            .key
            .try_sign_with_context(&signing_hash(digest), NETWORK_ID.as_bytes(), None)
            .map_err(|_| CoreError::BadSignature)?;
        let bytes: Box<[u8]> = sig.to_vec().into_boxed_slice();
        let sig = BackupSig(bytes.try_into().map_err(|_| CoreError::BadSignature)?);
        self.public.verify(digest, &sig)?;
        Ok(sig)
    }
}
impl fmt::Debug for BackupKeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BackupKeyPair({:?}, secrets hidden)", self.public)
    }
}
