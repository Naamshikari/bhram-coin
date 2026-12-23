//! Notes encrypted to their receiver.
//!
//! ML-KEM-768 and X25519 together: reading a note takes breaking both.
//! The one-byte view tag comes from the ML-KEM secret alone, so a wallet
//! skips X25519 and the cipher for 255 of 256 notes that are not its
//! own, and a quantum computer that breaks X25519 learns nothing from it.

use crate::error::PoolError;
use crate::hash::{self, Digest, Role};
use crate::keys::{PoolAddress, ViewingKey};
use bhram_core::hash::tagged_hash;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::ChaCha20Poly1305;
use ml_kem::kem::{Decapsulate, Encapsulate};
use rand_core::CryptoRng;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const KEM_CIPHERTEXT: usize = 1088;
const BOX: usize = 32 + 16;

/// The secret part of a note.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct NoteSecret {
    pub value: u64,
    pub blinding: [u8; 24],
}

impl NoteSecret {
    pub fn commitment(&self, owner: &Digest) -> Digest {
        hash::hash(
            Role::Note,
            &hash::note_block(owner, self.value, &self.blinding),
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Sealed(pub(crate) Box<[u8; Sealed::BYTES]>);

impl core::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Sealed(..)")
    }
}

struct Parts<'a> {
    kem: &'a [u8; KEM_CIPHERTEXT],
    ephemeral: &'a [u8; 32],
    tag: u8,
    boxed: &'a [u8],
}

fn view_tag(kem_secret: &[u8], commitment: &Digest) -> u8 {
    tagged_hash("pool-view-tag", &[kem_secret, commitment])[0]
}

/// Both secrets and everything public, so the key is bound to this note
/// and this receiver. Used for one message only.
fn note_key(
    kem_secret: &[u8],
    x_secret: &[u8; 32],
    kem_ciphertext: &[u8],
    ephemeral: &[u8; 32],
    receiver_x: &[u8; 32],
    commitment: &Digest,
) -> ChaCha20Poly1305 {
    let key = Zeroizing::new(tagged_hash(
        "pool-note-key",
        &[
            kem_secret,
            x_secret,
            kem_ciphertext,
            ephemeral,
            receiver_x,
            commitment,
        ],
    ));
    ChaCha20Poly1305::new(&(*key).into())
}

impl Sealed {
    pub const BYTES: usize = KEM_CIPHERTEXT + 32 + 1 + BOX;

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_slice()
    }

    pub(crate) fn seal(
        to: &PoolAddress,
        note: &NoteSecret,
        rng: &mut impl CryptoRng,
    ) -> Result<Self, PoolError> {
        let commitment = note.commitment(&to.owner);
        let kem = ml_kem::ml_kem_768::EncapsulationKey::new(&(*to.kem).into())
            .map_err(|_| PoolError::BadKey)?;
        let (kem_ct, kem_secret) = kem.encapsulate_with_rng(rng);
        let kem_secret = Zeroizing::new(kem_secret);

        let mut secret = Zeroizing::new([0u8; 32]);
        rng.fill_bytes(secret.as_mut_slice());
        let secret = StaticSecret::from(*secret);
        let ephemeral = PublicKey::from(&secret).to_bytes();
        let shared = secret.diffie_hellman(&PublicKey::from(to.x25519));
        if !shared.was_contributory() {
            return Err(PoolError::BadKey);
        }

        let mut plain = Zeroizing::new([0u8; 32]);
        let (v, b) = plain.split_at_mut(8);
        v.copy_from_slice(&note.value.to_le_bytes());
        b.copy_from_slice(&note.blinding);
        let boxed = note_key(
            kem_secret.as_slice(),
            shared.as_bytes(),
            &kem_ct,
            &ephemeral,
            &to.x25519,
            &commitment,
        )
        .encrypt(&[0u8; 12].into(), plain.as_slice())
        .map_err(|_| PoolError::BadKey)?;

        let mut all = Vec::with_capacity(Self::BYTES);
        all.extend_from_slice(&kem_ct);
        all.extend_from_slice(&ephemeral);
        all.push(view_tag(kem_secret.as_slice(), &commitment));
        all.extend_from_slice(&boxed);
        Self::from_bytes(&all)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PoolError> {
        let all: [u8; Self::BYTES] = bytes.try_into().map_err(|_| PoolError::BadKey)?;
        Ok(Self(Box::new(all)))
    }

    fn parts(&self) -> Option<Parts<'_>> {
        let (kem, rest) = self.0.split_first_chunk()?;
        let (ephemeral, rest) = rest.split_first_chunk()?;
        let (tag, boxed) = rest.split_first()?;
        Some(Parts {
            kem,
            ephemeral,
            tag: *tag,
            boxed,
        })
    }
}

/// Opens many notes with one key; preparing the key costs as much as
/// opening several notes.
pub struct Scanner {
    owner: Digest,
    kem: ml_kem::ml_kem_768::DecapsulationKey,
    x25519: StaticSecret,
    x_public: [u8; 32],
}

impl Scanner {
    pub fn new(key: &ViewingKey) -> Self {
        let x25519 = key.x_secret();
        Self {
            owner: *key.owner(),
            kem: key.kem_secret(),
            x_public: PublicKey::from(&x25519).to_bytes(),
            x25519,
        }
    }

    /// The note, if it is for this key. It is checked against the
    /// commitment on chain: a payer who seals one amount and commits to
    /// another has paid nothing, and this returns `None`.
    pub fn open(&self, commitment: &Digest, sealed: &Sealed) -> Option<NoteSecret> {
        self.unseal(commitment, sealed)
            .filter(|n| n.commitment(&self.owner) == *commitment)
    }

    /// What the payer sealed. It may not be what the commitment holds: the
    /// caller compares.
    pub(crate) fn unseal(&self, commitment: &Digest, sealed: &Sealed) -> Option<NoteSecret> {
        let p = sealed.parts()?;
        let kem_secret = Zeroizing::new(self.kem.decapsulate(&(*p.kem).into()));
        if view_tag(kem_secret.as_slice(), commitment) != p.tag {
            return None;
        }
        let shared = self.x25519.diffie_hellman(&PublicKey::from(*p.ephemeral));
        let plain = Zeroizing::new(
            note_key(
                kem_secret.as_slice(),
                shared.as_bytes(),
                p.kem,
                p.ephemeral,
                &self.x_public,
                commitment,
            )
            .decrypt(&[0u8; 12].into(), p.boxed)
            .ok()?,
        );
        let (value, blinding) = plain.split_first_chunk()?;
        Some(NoteSecret {
            value: u64::from_le_bytes(*value),
            blinding: blinding.try_into().ok()?,
        })
    }
}
