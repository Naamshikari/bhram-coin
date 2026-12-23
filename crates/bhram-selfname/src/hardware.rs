//! Which devices may put up a bond: only those whose own hardware says, for
//! this bond and in this epoch, that it has one of the three locks of
//! [`crate::wallet`]. A statement about that moment; nothing on the chain
//! can tell what the device does later.
//!
//! | Lock | Statement |
//! |---|---|
//! | `Guard` | a TPM's certificate for an NV index of 32 lasting bytes |
//! | `OneUse` | Android key attestation of a key that works once, enforced in hardware |
//! | `Counted` | Apple App Attest object of a new key |
//!
//! Each family is switched on in the genesis file. With none, the default,
//! no bond can be made. What must be done before one is switched on stands
//! in [`bhram_offline::attest`].

use crate::error::{Error, Result};
use crate::hash::Digest;
use bhram_core::encoding::{put_bytes, put_length, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, GenesisHash, OwnerCommit, Reader};
use bhram_offline::attest::android::google_roots;
use bhram_offline::attest::tpm::{TpmEvidence, TpmMakers};
use bhram_offline::attest::ChipSettings;

/// What a statement has to be about.
#[derive(Debug, Clone, Copy)]
pub struct Subject {
    pub genesis: GenesisHash,
    pub owner: OwnerCommit,
    pub bond: Digest,
    pub epoch: u64,
    pub now_ms: u64,
}
impl Subject {
    /// The 32 bytes the hardware signs along: `qualifyingData` of
    /// `TPM2_NV_Certify`, Android's attestation challenge, App Attest's
    /// `clientDataHash`. Good in the epoch it names and the one after.
    pub fn challenge(&self) -> [u8; 32] {
        tagged_hash(
            "selfname/attest",
            &[
                &self.genesis.0,
                &self.owner.0,
                &self.bond,
                &self.epoch.to_le_bytes(),
            ],
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    Tpm(TpmEvidence),
    /// Certificate chain of a key made with `setMaxUsageCount(1)`, leaf
    /// first. That key guards no note; it shows that the phone has such
    /// keys.
    Android { chain: Vec<Vec<u8>> },
    /// Attestation object of the App Attest key that will count.
    Apple { attestation: Vec<u8> },
}
const MAX_CERTS: usize = 6;
const MAX_PART: usize = 8 * 1024;
impl Encode for Evidence {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Tpm(e) => {
                o.push(0);
                e.encode(o);
            }
            Self::Android { chain } => {
                o.push(1);
                put_length(o, chain.len());
                chain.iter().for_each(|c| put_bytes(o, c));
            }
            Self::Apple { attestation } => {
                o.push(2);
                put_bytes(o, attestation);
            }
        }
    }
}
impl Decode for Evidence {
    const MAX_BYTES: usize = 1 + 4 + MAX_CERTS * (4 + MAX_PART);
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        let what = "evidence about hardware";
        Ok(match r.u8()? {
            0 => Self::Tpm(Decode::decode(r)?),
            1 => {
                let mut chain = Vec::new();
                for _ in 0..r.length(MAX_CERTS, what)? {
                    chain.push(r.bytes(MAX_PART, what)?);
                }
                Self::Android { chain }
            }
            2 => Self::Apple {
                attestation: r.bytes(MAX_PART, what)?,
            },
            _ => return Err(CoreError::Invalid(what)),
        })
    }
}

/// Decides whether a device has a lock. [`Hardware`] is the only one a node
/// uses.
pub trait Locks: Send + Sync {
    fn check(&self, about: &Subject, evidence: &Evidence) -> Result<()>;
}

/// The device families a network accepts. Part of its genesis file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hardware {
    pub phones: ChipSettings,
    pub tpm: Option<TpmMakers>,
}
impl Encode for Hardware {
    fn encode(&self, o: &mut Vec<u8>) {
        self.phones.encode(o);
        put_option(o, &self.tpm);
    }
}
impl Decode for Hardware {
    const MAX_BYTES: usize = bhram_ledger::module::MAX_PARAMS_BYTES;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self {
            phones: Decode::decode(r)?,
            tpm: r.option()?,
        })
    }
}
impl Locks for Hardware {
    fn check(&self, about: &Subject, evidence: &Evidence) -> Result<()> {
        let last = Subject {
            epoch: about.epoch.saturating_sub(1),
            ..*about
        };
        self.for_challenge(&about.challenge(), about.now_ms, evidence)
            .or_else(|_| self.for_challenge(&last.challenge(), about.now_ms, evidence))
            .map_err(Error::Hardware)
    }
}
impl Hardware {
    fn for_challenge(
        &self,
        challenge: &[u8; 32],
        now_ms: u64,
        evidence: &Evidence,
    ) -> bhram_offline::Result<()> {
        let off = || bhram_offline::Error::Attest("devices of this kind are not switched on");
        match evidence {
            Evidence::Tpm(e) => {
                let tpm = self.tpm.as_ref().ok_or_else(off)?;
                tpm.check(e, challenge, now_ms)
            }
            Evidence::Android { chain } => {
                let app = self.phones.android.as_ref().ok_or_else(off)?;
                app.check_one_use(chain, challenge, now_ms, &google_roots()?)
            }
            Evidence::Apple { attestation } => {
                let app = self.phones.apple.as_ref().ok_or_else(off)?;
                app.verify(attestation, challenge, now_ms).map(|_| ())
            }
        }
    }
}
