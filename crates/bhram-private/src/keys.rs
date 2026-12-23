//! Private-pool keys, all from the same 24 words as the ordinary wallet
//! but under their own labels.
//!
//! * [`SpendingKey`] can spend.
//! * [`ViewingKey`] finds incoming notes and sees when they are spent,
//!   and cannot spend.
//! * [`PoolAddress`] is given to payers.

use crate::error::PoolError;
use crate::hash::{self, Digest, Role};
use bhram_core::hash::tagged_hash;
use bhram_core::Mnemonic;
use core::fmt;
use ml_kem::kem::{FromSeed, KeyExport};
use ml_kem::MlKem768;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const KEM_PUBLIC: usize = 1184;

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SpendingKey {
    pub(crate) spend: Digest,
    /// Where the one-time keys of notes come from. Not in the viewing
    /// key: whoever could name the number of such a note could sign for it.
    pub(crate) notes: Digest,
    view: ViewingKey,
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct ViewingKey {
    owner: Digest,
    pub(crate) nullifier_key: Digest,
    kem_seed: [u8; 64],
    x25519: [u8; 32],
}

/// Everything a payer needs. Nothing on chain ever contains it.
#[derive(Clone, PartialEq, Eq)]
pub struct PoolAddress {
    pub(crate) owner: Digest,
    pub(crate) kem: Box<[u8; KEM_PUBLIC]>,
    pub(crate) x25519: [u8; 32],
}

impl SpendingKey {
    pub fn from_mnemonic(phrase: &Mnemonic, passphrase: &str, account: u32) -> Self {
        Self::derive(phrase.seed(passphrase).as_slice(), account)
    }
    /// From any 32 or more secret bytes.
    fn derive(secret: &[u8], account: u32) -> Self {
        let key = |tag: &str| {
            Zeroizing::new(tagged_hash(
                "pool-key",
                &[tag.as_bytes(), &account.to_le_bytes(), secret],
            ))
        };
        let spend = *key("spend");
        let nullifier_key = *key("nullifier");
        let mut kem_seed = [0u8; 64];
        let (d, z) = kem_seed.split_at_mut(32);
        d.copy_from_slice(key("ml-kem-d").as_slice());
        z.copy_from_slice(key("ml-kem-z").as_slice());
        Self {
            view: ViewingKey {
                owner: hash::hash(Role::Owner, &hash::join(&spend, &nullifier_key)),
                nullifier_key,
                kem_seed,
                x25519: *key("x25519"),
            },
            spend,
            notes: *key("one-time notes"),
        }
    }
    pub fn viewing_key(&self) -> &ViewingKey {
        &self.view
    }
    pub fn address(&self) -> PoolAddress {
        self.view.address()
    }
}

impl ViewingKey {
    pub const BYTES: usize = 160;

    pub(crate) fn kem_secret(&self) -> ml_kem::ml_kem_768::DecapsulationKey {
        MlKem768::from_seed(&self.kem_seed.into()).0
    }
    pub(crate) fn x_secret(&self) -> StaticSecret {
        StaticSecret::from(self.x25519)
    }
    pub(crate) fn owner(&self) -> &Digest {
        &self.owner
    }
    pub fn address(&self) -> PoolAddress {
        let mut kem = Box::new([0u8; KEM_PUBLIC]);
        let public = MlKem768::from_seed(&self.kem_seed.into()).1.to_bytes();
        kem.copy_from_slice(&public);
        PoolAddress {
            owner: self.owner,
            kem,
            x25519: PublicKey::from(&self.x_secret()).to_bytes(),
        }
    }
    /// For handing to a watch-only device or an auditor. Secret: it
    /// shows every payment received.
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut v = Zeroizing::new(Vec::with_capacity(Self::BYTES));
        v.extend_from_slice(&self.owner);
        v.extend_from_slice(&self.nullifier_key);
        v.extend_from_slice(&self.kem_seed);
        v.extend_from_slice(&self.x25519);
        v
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PoolError> {
        let (owner, rest) = bytes.split_first_chunk().ok_or(PoolError::BadKey)?;
        let (nullifier_key, rest) = rest.split_first_chunk().ok_or(PoolError::BadKey)?;
        let (kem_seed, rest) = rest.split_first_chunk().ok_or(PoolError::BadKey)?;
        Ok(Self {
            owner: *owner,
            nullifier_key: *nullifier_key,
            kem_seed: *kem_seed,
            x25519: rest.try_into().map_err(|_| PoolError::BadKey)?,
        })
    }
}

/// Bytes of the check number: nobody can find other keys with the same one.
const CHECK: usize = 16;

impl PoolAddress {
    pub const BYTES: usize = 32 + KEM_PUBLIC + 32;
    const PREFIX: &'static str = "bhrp2";

    /// What a public payment into the pool names, see
    /// [`crate::state::deposit_public`].
    pub fn owner(&self) -> Digest {
        self.owner
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(Self::BYTES);
        v.extend_from_slice(&self.owner);
        v.extend_from_slice(self.kem.as_slice());
        v.extend_from_slice(&self.x25519);
        v
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PoolError> {
        let (owner, rest) = bytes.split_first_chunk().ok_or(PoolError::BadKey)?;
        let (kem, rest) = rest
            .split_first_chunk::<KEM_PUBLIC>()
            .ok_or(PoolError::BadKey)?;
        // Refuses coefficients out of range (FIPS 203, section 7.2).
        ml_kem::ml_kem_768::EncapsulationKey::new(&(*kem).into()).map_err(|_| PoolError::BadKey)?;
        Ok(Self {
            owner: *owner,
            kem: Box::new(*kem),
            x25519: rest.try_into().map_err(|_| PoolError::BadKey)?,
        })
    }
    fn check(bytes: &[u8]) -> Vec<u8> {
        tagged_hash("pool-address-2", &[bytes])
            .into_iter()
            .take(CHECK)
            .collect()
    }
    /// The check number for two people to compare: eight groups of four. It
    /// covers the owner and both encryption keys, and the text of an address
    /// begins with it. Whoever could change an address on its way can also
    /// make it whole again, so only comparing it by another way shows that.
    pub fn check_number(&self) -> String {
        let hex = bhram_core::hash::to_hex(&Self::check(&self.to_bytes()));
        let groups: Vec<_> = hex
            .as_bytes()
            .chunks(4)
            .map(String::from_utf8_lossy)
            .collect();
        groups.join(" ")
    }
}

/// `bhrp2`, the check number and all keys in hex, about 2,500 letters: a
/// post-quantum key does not fit in less. Meant for links and copy-paste.
/// The check number stands first, so comparing the first letters compares
/// all of it; it covers the network id too.
impl fmt::Display for PoolAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = self.to_bytes();
        f.write_str(Self::PREFIX)?;
        f.write_str(&bhram_core::hash::to_hex(&Self::check(&bytes)))?;
        f.write_str(&bhram_core::hash::to_hex(&bytes))
    }
}
impl fmt::Debug for PoolAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "PoolAddress({}..)",
            bhram_core::hash::to_hex(&self.owner)
        )
    }
}
impl core::str::FromStr for PoolAddress {
    type Err = PoolError;
    fn from_str(s: &str) -> Result<Self, PoolError> {
        let hex = s.strip_prefix(Self::PREFIX).ok_or(PoolError::BadKey)?;
        let bytes =
            bhram_core::hash::from_hex(hex, Self::BYTES + CHECK).map_err(|_| PoolError::BadKey)?;
        let (sum, body) = bytes.split_at_checked(CHECK).ok_or(PoolError::BadKey)?;
        if sum != Self::check(body) {
            return Err(PoolError::BadKey);
        }
        Self::from_bytes(body)
    }
}
