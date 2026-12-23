//! Evidence that a phone's key sits in a security chip and that the
//! program asking it to sign is the real app.
//!
//! What a chip stops: taking the key out of the phone and signing on a
//! second one. What it does not stop: a changed app, or a real app on a
//! broken-into phone, asking the same chip to sign twice. The chip signs
//! whatever it is given. So evidence about the app and the system is
//! required together with the evidence about the key, and even both are
//! a statement about the moment they were made, not about later. That is
//! why a phone with a chip still puts up a bond.
//!
//! The chip tier is switched on by the genesis settings of the network
//! ([`ChipSettings`]), one phone family at a time. A phone without
//! accepted evidence registers without it and gets the limits of a phone
//! without a chip. Before a family is switched on, this is needed:
//!
//! Both: a security review, and a run with our own app on real phones.
//! Apple: our team and bundle id; one production attestation made by our
//! app with a Secure Enclave key in its client data. (The checks here
//! pass on a published production attestation of another app.)
//! Android: our package name and signing certificate digest; one real
//! hardware chain (only made-up chains could be tested, and one published
//! chain that must be refused); and a way for the chain to learn Google's
//! revocation list. Google serves it unsigned over HTTPS, so validators
//! would have to vote on it. The genesis
//! file has room for a few serial numbers only. Without votes, Android
//! evidence stops being accepted seven days after the list in the genesis file was made.

pub mod android;
pub mod apple;
pub mod tpm;
pub mod x509;

use crate::error::{Error, Result};
use crate::params::MAX_ATTESTATION_BYTES;
use crate::types::ChipKey;
use bhram_core::encoding::{put_bytes, put_length, Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, GenesisHash, OwnerCommit};

/// What the evidence has to be about.
#[derive(Debug, Clone, Copy)]
pub struct Subject {
    pub genesis: GenesisHash,
    pub owner: OwnerCommit,
    pub device: OwnerCommit,
    pub epoch: u64,
    pub now_ms: u64,
}
impl Subject {
    /// The challenge the phone puts into its attestation. It changes with
    /// every epoch; evidence for this epoch and the last is taken.
    pub fn challenge(&self, epoch: u64) -> [u8; 32] {
        tagged_hash(
            "offline/attest",
            &[
                &self.genesis.0,
                &self.owner.0,
                &self.device.0,
                &epoch.to_le_bytes(),
            ],
        )
    }
    fn any_challenge(&self, ok: impl Fn(&[u8; 32]) -> Result<ChipKey>) -> Result<ChipKey> {
        ok(&self.challenge(self.epoch)).or_else(|e| match self.epoch.checked_sub(1) {
            Some(last) => ok(&self.challenge(last)),
            None => Err(e),
        })
    }
}

/// Decides whether a key counts as a chip key.
pub trait Attestor: Send + Sync {
    fn check(&self, about: &Subject, evidence: &Evidence) -> Result<ChipKey>;
}

/// Which phones may use the chip limits. Part of the genesis file; the
/// default, with both families missing, keeps the chip tier off.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChipSettings {
    pub apple: Option<apple::AppleApp>,
    pub android: Option<android::AndroidApp>,
}
impl Attestor for ChipSettings {
    fn check(&self, about: &Subject, evidence: &Evidence) -> Result<ChipKey> {
        let off = Error::Attest("chips of this phone family are not switched on");
        about.any_challenge(|c| match evidence {
            Evidence::Apple { attestation, key } => {
                self.apple
                    .as_ref()
                    .ok_or(off.clone())?
                    .check(attestation, key, c, about.now_ms)
            }
            Evidence::Android { chain } => {
                self.android
                    .as_ref()
                    .ok_or(off.clone())?
                    .check(chain, c, about.now_ms)
            }
        })
    }
}
const MAX_NAME: usize = 256;
const MAX_REVOKED: usize = 200;
fn text(r: &mut Reader<'_>, max: usize) -> std::result::Result<String, CoreError> {
    String::from_utf8(r.bytes(max, "text")?).map_err(|_| CoreError::Invalid("text"))
}
fn ascending<T: Ord>(v: &[T]) -> std::result::Result<(), CoreError> {
    if v.windows(2).all(|w| matches!(w, [a, b] if a < b)) {
        Ok(())
    } else {
        Err(CoreError::Invalid("order"))
    }
}
impl Encode for ChipSettings {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(u8::from(self.apple.is_some()));
        if let Some(a) = &self.apple {
            put_bytes(o, a.app_id.as_bytes());
            o.push(u8::from(a.development));
        }
        o.push(u8::from(self.android.is_some()));
        if let Some(a) = &self.android {
            put_bytes(o, a.package.as_bytes());
            put_length(o, a.signers.len());
            for s in &a.signers {
                o.extend_from_slice(s);
            }
            a.min_version.encode(o);
            a.min_patch.encode(o);
            put_length(o, a.revoked.len());
            for s in &a.revoked {
                put_bytes(o, s.as_bytes());
            }
            a.revoked_as_of_ms.encode(o);
        }
    }
}
impl Decode for ChipSettings {
    const MAX_BYTES: usize = bhram_ledger::module::MAX_PARAMS_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let mut out = Self::default();
        if r.bool()? {
            out.apple = Some(apple::AppleApp {
                app_id: text(r, MAX_NAME)?,
                development: r.bool()?,
            });
        }
        if r.bool()? {
            let package = text(r, MAX_NAME)?;
            let mut signers = Vec::new();
            for _ in 0..r.length(16, "signers")? {
                signers.push(r.array::<32>()?);
            }
            ascending(&signers)?;
            let (min_version, min_patch) = (r.u64()?, r.u64()?);
            let mut revoked = Vec::new();
            for _ in 0..r.length(MAX_REVOKED, "revoked")? {
                revoked.push(text(r, 64)?);
            }
            ascending(&revoked)?;
            out.android = Some(android::AndroidApp {
                package,
                signers: signers.into_iter().collect(),
                min_version,
                min_patch,
                revoked: revoked.into_iter().collect(),
                revoked_as_of_ms: r.u64()?,
            });
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    /// App Attest object and the Secure Enclave key the app will sign
    /// hops with. The app vouches for `key` inside the attested data;
    /// Apple vouches for the app.
    Apple { attestation: Vec<u8>, key: ChipKey },
    /// Key attestation chain, leaf first. The leaf's key signs hops.
    Android { chain: Vec<Vec<u8>> },
}
const MAX_CERTS: usize = 6;
impl Encode for Evidence {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Apple { attestation, key } => {
                o.push(0);
                put_bytes(o, attestation);
                key.encode(o);
            }
            Self::Android { chain } => {
                o.push(1);
                put_length(o, chain.len());
                for c in chain {
                    put_bytes(o, c);
                }
            }
        }
    }
}
impl Decode for Evidence {
    const MAX_BYTES: usize = MAX_ATTESTATION_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let what = "attestation";
        Ok(match r.u8()? {
            0 => Self::Apple {
                attestation: r.bytes(MAX_ATTESTATION_BYTES, what)?,
                key: Decode::decode(r)?,
            },
            1 => {
                let n = r.length(MAX_CERTS, what)?;
                let mut chain = Vec::new();
                for _ in 0..n {
                    chain.push(r.bytes(8 * 1024, what)?);
                }
                Self::Android { chain }
            }
            _ => return Err(CoreError::Invalid(what)),
        })
    }
}
