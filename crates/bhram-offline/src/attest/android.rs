//! Android key attestation (KeyMint / Keymaster), following
//! source.android.com "Key and ID attestation".
//!
//! Requires: chain to Google's root key, no revoked certificate, key and
//! attestation both from the trusted environment or StrongBox, made on
//! the device, for signing with P-256 only, bootloader locked with the
//! maker's system, and our app's name and signing certificate. Then the
//! operating system's word about which app asked is worth something.

// Android names an ML-DSA variant in its newest attestation format, but
// it is not confirmed here which phones attest such keys and with what
// algorithm number, so only P-256 keys are taken for now.

use super::x509::{check_path, pin, Cert};
use crate::error::{Error, Result};
use crate::types::ChipKey;
use der::asn1::{AnyRef, OctetStringRef};
use der::{Decode, Reader, Tag, Tagged};
use std::collections::BTreeSet;

const KEY_DESCRIPTION: &str = "1.3.6.1.4.1.11129.2.1.17";
const RSA_ROOT_PEM: &str = include_str!("roots/google-hardware-attestation-root.crt");
const EC_ROOT_PEM: &str = include_str!("roots/google-key-attestation-ca1.crt");
/// A status list older than this is not trusted.
const STATUS_MS: u64 = 7 * 24 * 3_600_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidApp {
    pub package: String,
    /// SHA-256 of the app's signing certificates.
    pub signers: BTreeSet<[u8; 32]>,
    pub min_version: u64,
    /// Oldest accepted system patch level, `YYYYMM`.
    pub min_patch: u64,
    /// Serial numbers from Google's status list, lower-case hex without
    /// leading zeros, and when the list was fetched.
    pub revoked: BTreeSet<String>,
    pub revoked_as_of_ms: u64,
}

/// What the attestation certificate says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Description {
    pub attestation_level: u32,
    pub key_level: u32,
    pub challenge: Vec<u8>,
    pub hardware: Authorizations,
    pub software: Authorizations,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Authorizations {
    pub purposes: Vec<u64>,
    pub algorithm: Option<u64>,
    pub curve: Option<u64>,
    pub origin: Option<u64>,
    pub os_patch: Option<u64>,
    /// How often the key can ever be used.
    pub uses: Option<u64>,
    /// bootloader locked, boot state
    pub boot: Option<(bool, u32)>,
    pub application: Option<Vec<u8>>,
}

fn bad(why: &'static str) -> Error {
    Error::Attest(why)
}
type Der<T> = std::result::Result<T, der::Error>;

fn small(a: AnyRef<'_>) -> Der<u64> {
    let v = a.value();
    if !matches!(a.tag(), Tag::Integer | Tag::Enumerated) || v.is_empty() || v.len() > 8 {
        return Err(der::ErrorKind::Failed.into());
    }
    Ok(v.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
}
fn authorizations(a: AnyRef<'_>) -> Der<Authorizations> {
    let mut out = Authorizations::default();
    if a.tag() != Tag::Sequence {
        return Err(der::ErrorKind::Failed.into());
    }
    let mut r = der::SliceReader::new(a.value())?;
    while !r.is_finished() {
        let field: AnyRef<'_> = r.decode()?;
        let Tag::ContextSpecific { number, .. } = field.tag() else {
            return Err(der::ErrorKind::Failed.into());
        };
        let inner = || AnyRef::from_der(field.value());
        match number.value() {
            1 => {
                let set = inner()?;
                let mut s = der::SliceReader::new(set.value())?;
                while !s.is_finished() {
                    out.purposes.push(small(s.decode()?)?);
                }
            }
            2 => out.algorithm = Some(small(inner()?)?),
            405 => out.uses = Some(small(inner()?)?),
            10 => out.curve = Some(small(inner()?)?),
            702 => out.origin = Some(small(inner()?)?),
            706 => out.os_patch = Some(small(inner()?)?),
            704 => {
                let mut s = der::SliceReader::new(field.value())?;
                out.boot = Some(s.sequence(|s| -> Der<(bool, u32)> {
                    let _key: &OctetStringRef = s.decode()?;
                    let locked: bool = s.decode()?;
                    let state = small(s.decode()?)?;
                    s.drain(s.remaining_len())?;
                    Ok((locked, u32::try_from(state).unwrap_or(u32::MAX)))
                })?);
            }
            709 => {
                let o = inner()?;
                out.application = Some(o.decode_as::<&OctetStringRef>()?.as_bytes().to_vec());
            }
            _ => {}
        }
    }
    Ok(out)
}
/// Reads the attestation extension.
pub fn describe(ext: &[u8]) -> Result<Description> {
    let mut r = der::SliceReader::new(ext).map_err(|_| bad("bad key description"))?;
    let d = r
        .sequence(|s| -> Der<Description> {
            let _version = small(s.decode()?)?;
            let level = |n: u64| u32::try_from(n).unwrap_or(0);
            let attestation_level = level(small(s.decode()?)?);
            let _km_version = small(s.decode()?)?;
            let key_level = level(small(s.decode()?)?);
            let challenge = s.decode::<&OctetStringRef>()?.as_bytes().to_vec();
            let _unique: &OctetStringRef = s.decode()?;
            let software = authorizations(s.decode()?)?;
            let hardware = authorizations(s.decode()?)?;
            Ok(Description {
                attestation_level,
                key_level,
                challenge,
                hardware,
                software,
            })
        })
        .map_err(|_| bad("bad key description"))?;
    r.finish().map_err(|_| bad("bad key description"))?;
    Ok(d)
}

/// Packages with versions, and signer digests.
type Application = (Vec<(Vec<u8>, u64)>, Vec<Vec<u8>>);
fn application(bytes: &[u8]) -> Result<Application> {
    let mut r = der::SliceReader::new(bytes).map_err(|_| bad("bad app id"))?;
    r.sequence(|s| -> Der<Application> {
        let (mut packages, mut signers) = (Vec::new(), Vec::new());
        let set: AnyRef<'_> = s.decode()?;
        let mut p = der::SliceReader::new(set.value())?;
        while !p.is_finished() {
            packages.push(p.sequence(|q| -> Der<_> {
                let name = q.decode::<&OctetStringRef>()?.as_bytes().to_vec();
                Ok((name, small(q.decode()?)?))
            })?);
        }
        let set: AnyRef<'_> = s.decode()?;
        let mut p = der::SliceReader::new(set.value())?;
        while !p.is_finished() {
            signers.push(p.decode::<&OctetStringRef>()?.as_bytes().to_vec());
        }
        Ok((packages, signers))
    })
    .map_err(|_| bad("bad app id"))
}

/// Google's pinned root keys: the RSA key of all older roots and the
/// newer P-384 one.
pub fn google_roots() -> Result<Vec<[u8; 32]>> {
    [RSA_ROOT_PEM, EC_ROOT_PEM]
        .iter()
        .map(|p| {
            let (_, der) = der::pem::decode_vec(p.as_bytes()).map_err(|_| bad("bad root"))?;
            Ok(pin(&Cert::parse(&der)?.spki()?))
        })
        .collect()
}

impl AndroidApp {
    pub fn check(&self, chain: &[Vec<u8>], challenge: &[u8; 32], now_ms: u64) -> Result<ChipKey> {
        self.check_with_roots(chain, challenge, now_ms, &google_roots()?)
    }
    /// For tests, which cannot sign as Google.
    pub fn check_with_roots(
        &self,
        chain: &[Vec<u8>],
        challenge: &[u8; 32],
        now_ms: u64,
        roots: &[[u8; 32]],
    ) -> Result<ChipKey> {
        let (leaf, _) = self.attested(chain, challenge, now_ms, roots)?;
        ChipKey::from_sec1(leaf.key_bytes()?).ok_or(bad("the key is not P-256"))
    }
    /// The chip itself says that this phone can make keys which work once
    /// (`setMaxUsageCount(1)`), and that no copy of the disk brings one
    /// back: the limit is in the hardware's list. The software's list would
    /// only repeat what the system wrote on the disk.
    pub fn check_one_use(
        &self,
        chain: &[Vec<u8>],
        challenge: &[u8; 32],
        now_ms: u64,
        roots: &[[u8; 32]],
    ) -> Result<()> {
        let (_, d) = self.attested(chain, challenge, now_ms, roots)?;
        if d.hardware.uses == Some(1) {
            Ok(())
        } else {
            Err(bad("the hardware does not limit how often a key is used"))
        }
    }
    fn attested(
        &self,
        chain: &[Vec<u8>],
        challenge: &[u8; 32],
        now_ms: u64,
        roots: &[[u8; 32]],
    ) -> Result<(Cert, Description)> {
        if now_ms.saturating_sub(self.revoked_as_of_ms) > STATUS_MS {
            return Err(bad("the revocation list is too old"));
        }
        if chain.len() < 2 || chain.len() > super::MAX_CERTS {
            return Err(bad("certificate chain refused"));
        }
        let mut certs = chain
            .iter()
            .map(|c| Cert::parse(c))
            .collect::<Result<Vec<_>>>()?;
        check_path(&certs, roots, now_ms)?;
        if certs.iter().any(|c| self.revoked.contains(&c.serial_hex())) {
            return Err(bad("a certificate was revoked"));
        }
        let leaf = certs.first().ok_or(bad("no certificate"))?;
        // An attested key could be used to sign a further certificate;
        // only the leaf may carry a description.
        if certs
            .iter()
            .skip(1)
            .any(|c| c.extension(KEY_DESCRIPTION).is_some())
        {
            return Err(bad("the description is not in the first certificate"));
        }
        let ext = leaf
            .extension(KEY_DESCRIPTION)
            .ok_or(bad("no key description"))?;
        let d = describe(ext.as_bytes())?;
        self.judge(&d, challenge)?;
        if !leaf.is_p256() {
            return Err(bad("the key is not P-256"));
        }
        Ok((certs.swap_remove(0), d))
    }

    fn judge(&self, d: &Description, challenge: &[u8; 32]) -> Result<()> {
        if d.challenge != challenge {
            return Err(bad("evidence was made for something else"));
        }
        // 1 trusted environment, 2 StrongBox.
        let chip = |level| level == 1 || level == 2;
        if !chip(d.attestation_level) || !chip(d.key_level) {
            return Err(bad("the key is not in a chip"));
        }
        let hw = &d.hardware;
        // Purpose 2 sign, algorithm 3 EC, curve 1 P-256, origin 0 made
        // on the device.
        if hw.purposes != [2]
            || hw.algorithm != Some(3)
            || hw.curve != Some(1)
            || hw.origin != Some(0)
        {
            return Err(bad("the key can do more than sign, or came from outside"));
        }
        if hw.boot != Some((true, 0)) {
            return Err(bad("the phone's system is unlocked or changed"));
        }
        if hw.os_patch.is_none_or(|p| p < self.min_patch) {
            return Err(bad("the phone's system is too old"));
        }
        let app = d.software.application.as_ref().or(hw.application.as_ref());
        let (packages, signers) = application(app.ok_or(bad("no app named"))?)?;
        let ours = match packages.as_slice() {
            [(name, version)] => name == self.package.as_bytes() && *version >= self.min_version,
            _ => false,
        };
        let signed = !signers.is_empty()
            && signers
                .iter()
                .all(|s| self.signers.iter().any(|x| x.as_slice() == s));
        if ours && signed {
            Ok(())
        } else {
            Err(bad("evidence is about another app"))
        }
    }
}
