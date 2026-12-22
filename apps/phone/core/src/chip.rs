//! The phone's security chip: Secure Enclave, StrongBox or the trusted part
//! of the main processor. The wallet's words can never live there, because a
//! chip only knows keys it made itself. It signs hand-overs of offline cash
//! in addition to the phone's own key.
use crate::{DeviceError, PhoneError, PhoneWallet, Result};
use bhram_core::{Decode, Encode};
use bhram_offline::attest::{Evidence, Subject};
use bhram_offline::{ChipKey, ChipSig, ChipSigner};
use bhram_wallet::WalletError;
use pollster::block_on;
use std::sync::Arc;

/// Written in Kotlin or Swift.
#[uniffi::export(with_foreign)]
pub trait SecurityChip: Send + Sync {
    /// ECDSA over P-256 with SHA-256 of `message`, in DER as both platforms
    /// give it, or pure ML-DSA-65 with an empty context (3309 bytes).
    fn sign(&self, message: Vec<u8>) -> core::result::Result<Vec<u8>, DeviceError>;
}

fn bad(t: &'static str) -> bhram_offline::Error { bhram_offline::Error::Attest(t) }

struct Signer(Arc<dyn SecurityChip>);
impl ChipSigner for Signer {
    fn sign(&self, message: &[u8]) -> bhram_offline::Result<ChipSig> {
        let s = self.0.sign(message.to_vec()).map_err(|_| bad("the security chip did not sign"))?;
        signature(s)
    }
}
fn signature(s: Vec<u8>) -> bhram_offline::Result<ChipSig> {
    match s.try_into() {
        Ok(m) => Ok(ChipSig::MlDsa65(m)),
        Err(s) => {
            let p = p256::ecdsa::Signature::from_der(&s).map_err(|_| bad("not a chip signature"))?;
            let p: [u8; 64] = p.to_bytes().as_slice().try_into().map_err(|_| bad("not a chip signature"))?;
            Ok(ChipSig::P256(p))
        }
    }
}
/// `key`: 65 bytes (uncompressed point) for P-256, 1952 for ML-DSA-65.
fn chip_key(key: &[u8]) -> bhram_offline::Result<ChipKey> {
    let mut e = Vec::new();
    if key.len() == 1952 { e.push(1); e.extend_from_slice(key); }
    else {
        let k = p256::ecdsa::VerifyingKey::from_sec1_bytes(key).map_err(|_| bad("not a chip key"))?;
        e.push(0);
        e.extend_from_slice(k.to_sec1_point(true).as_bytes());
    }
    ChipKey::from_bytes(&e).map_err(|_| bad("not a chip key"))
}

/// What an iPhone passes to App Attest as `clientDataHash`.
#[uniffi::export]
pub fn apple_client_data(challenge: Vec<u8>, enclave_key: Vec<u8>) -> Result<Vec<u8>> {
    let c: [u8; 32] = challenge.try_into().map_err(|_| bad("wrong challenge"))?;
    Ok(bhram_offline::attest::apple::client_data(&c, &chip_key(&enclave_key)?).to_vec())
}
/// Evidence for `WalletAction::OfflineRegister`.
#[uniffi::export]
pub fn apple_evidence(attestation: Vec<u8>, enclave_key: Vec<u8>) -> Result<Vec<u8>> {
    Ok(Evidence::Apple { attestation, key: chip_key(&enclave_key)? }.to_bytes())
}
/// The certificate chain Android's Keystore gives for the key, leaf first.
#[uniffi::export]
pub fn android_evidence(chain: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    let e = Evidence::Android { chain }.to_bytes();
    // Read back with the network's own limits.
    Evidence::from_bytes(&e).map_err(|_| bad("this phone's evidence is too large"))?;
    Ok(e)
}

#[uniffi::export]
impl PhoneWallet {
    /// Call after every unlock on a phone with a registered chip key.
    /// It signs only for notes that were made with it.
    pub fn use_chip(&self, chip: Option<Arc<dyn SecurityChip>>) -> Result<()> {
        *self.chip.lock().map_err(crate::broken)? = chip;
        Ok(block_on(self.w()?.set_chip(self.signer()?))?)
    }
    /// The 32 bytes the chip's evidence must contain. Changes every epoch.
    pub fn chip_challenge(&self) -> Result<Vec<u8>> {
        #[derive(serde::Deserialize)]
        struct Now { epoch: u64 }
        let r = self.link.0.get("/v1/status".into()).map_err(|_| PhoneError::from(WalletError::Offline))?;
        // A wrong epoch only makes the network refuse the evidence.
        let now: Now = serde_json::from_slice(&r.body).map_err(|_| WalletError::BadNode("status".into()))?;
        let owner = |a: &str| a.parse::<bhram_core::Address>().map(|a| a.commit()).map_err(|e| PhoneError::from(WalletError::BadAddress(e.to_string())));
        let mut w = self.w()?;
        let (me, device) = (w.info()?.address, block_on(w.offline_info())?.device);
        let s = Subject { genesis: self.genesis, owner: owner(&me)?, device: owner(&device)?, epoch: now.epoch, now_ms: 0 };
        Ok(s.challenge(now.epoch).to_vec())
    }
}

impl PhoneWallet {
    pub(crate) fn signer(&self) -> Result<Option<Box<dyn ChipSigner>>> {
        Ok(self.chip.lock().map_err(crate::broken)?.clone().map(|c| Box::new(Signer(c)) as Box<dyn ChipSigner>))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Signer as _, Signature, SigningKey};

    #[test]
    fn a_der_signature_from_a_phone_is_what_the_network_checks() {
        let k = SigningKey::from_slice(&[7; 32]).unwrap();
        let public = k.verifying_key().to_sec1_point(false);
        let digest = [9; 32];
        let s: Signature = k.sign(&bhram_offline::chip_message(&digest));
        let sig = signature(s.to_der().as_bytes().to_vec()).unwrap();
        chip_key(public.as_bytes()).unwrap().verify(&digest, &sig).unwrap();
        assert!(chip_key(public.as_bytes()).unwrap().verify(&[8; 32], &sig).is_err());
        assert!(signature(vec![0x30; 70]).is_err() && chip_key(&[4; 65]).is_err());
        let d = apple_client_data(vec![1; 32], public.as_bytes().to_vec()).unwrap();
        assert_ne!(d, apple_client_data(vec![2; 32], public.as_bytes().to_vec()).unwrap());
        assert!(apple_client_data(vec![1; 31], public.as_bytes().to_vec()).is_err());
        assert!(android_evidence(vec![vec![0; 900]; 4]).is_ok() && android_evidence(vec![vec![0; 900]; 7]).is_err());
    }
}
