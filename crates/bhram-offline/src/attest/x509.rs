//! Certificate chains up to a pinned root key. Parsing and signature
//! checks are done by the RustCrypto crates; here is only the path rule.

use crate::error::{Error, Result};
use der::asn1::{ObjectIdentifier, OctetString};
use der::{Decode, Encode, Reader, SliceReader};
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use sha2::{Digest, Sha256, Sha384};
use x509_cert::ext::pkix::{BasicConstraints, KeyUsage};
use x509_cert::Certificate;

const BAD: Error = Error::Attest("certificate chain refused");

const ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");
const ECDSA_SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.3");
const RSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
const EC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const RSA_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");

/// One parsed certificate and the exact bytes its issuer signed.
pub struct Cert {
    pub inner: Certificate,
    tbs: Vec<u8>,
}
impl Cert {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let inner = Certificate::from_der(bytes).map_err(|_| BAD)?;
        let mut r = SliceReader::new(bytes).map_err(|_| BAD)?;
        let tbs = r
            .sequence(|s| -> std::result::Result<Vec<u8>, der::Error> {
                let tbs = s.tlv_bytes()?.to_vec();
                s.tlv_bytes()?;
                s.tlv_bytes()?;
                Ok(tbs)
            })
            .map_err(|_| BAD)?;
        Ok(Self { inner, tbs })
    }
    /// The subject public key, whole structure.
    pub fn spki(&self) -> Result<Vec<u8>> {
        self.inner
            .tbs_certificate()
            .subject_public_key_info()
            .to_der()
            .map_err(|_| BAD)
    }
    /// The bare public key bytes.
    pub fn key_bytes(&self) -> Result<&[u8]> {
        self.inner
            .tbs_certificate()
            .subject_public_key_info()
            .subject_public_key
            .as_bytes()
            .ok_or(BAD)
    }
    pub fn is_p256(&self) -> bool {
        let a = &self
            .inner
            .tbs_certificate()
            .subject_public_key_info()
            .algorithm;
        a.oid == EC_KEY && curve(a) == Some(P256)
    }
    /// Value of an extension that appears exactly once.
    pub fn extension(&self, oid: &str) -> Option<&OctetString> {
        let oid = ObjectIdentifier::new(oid).ok()?;
        let mut found = self
            .inner
            .tbs_certificate()
            .extensions()?
            .iter()
            .filter(|e| e.extn_id == oid);
        let first = found.next()?;
        found.next().is_none().then_some(&first.extn_value)
    }
    /// Serial number in lower-case hex without leading zeros, as in
    /// Google's status list.
    pub fn serial_hex(&self) -> String {
        let s = bhram_core::hash::to_hex(self.inner.tbs_certificate().serial_number().as_bytes());
        s.trim_start_matches('0').to_string()
    }
    fn valid_at(&self, now_ms: u64) -> bool {
        let v = self.inner.tbs_certificate().validity();
        let ms = |t: &x509_cert::time::Time| t.to_unix_duration().as_millis();
        let now = u128::from(now_ms);
        ms(&v.not_before) <= now && now <= ms(&v.not_after)
    }
    fn may_issue(&self) -> bool {
        let t = self.inner.tbs_certificate();
        let ca = matches!(
            t.get_extension::<BasicConstraints>(),
            Ok(Some((_, b))) if b.ca
        );
        let usage = match t.get_extension::<KeyUsage>() {
            Ok(Some((_, u))) => u.key_cert_sign(),
            Ok(None) => true,
            Err(_) => false,
        };
        ca && usage
    }
    fn signed_by(&self, issuer: &Self) -> Result<()> {
        let t = self.inner.tbs_certificate();
        let algorithm = self.inner.signature_algorithm();
        if t.issuer() != issuer.inner.tbs_certificate().subject() || t.signature() != algorithm {
            return Err(BAD);
        }
        let sig = self.inner.signature().as_bytes().ok_or(BAD)?;
        let hash = match algorithm.oid {
            ECDSA_SHA256 | RSA_SHA256 => Sha256::digest(&self.tbs).to_vec(),
            ECDSA_SHA384 => Sha384::digest(&self.tbs).to_vec(),
            _ => return Err(BAD),
        };
        let spki = issuer.inner.tbs_certificate().subject_public_key_info();
        let key = issuer.key_bytes()?;
        let rsa = algorithm.oid == RSA_SHA256;
        match (spki.algorithm.oid, curve(&spki.algorithm)) {
            (EC_KEY, Some(P256)) if !rsa => {
                let k = p256::ecdsa::VerifyingKey::from_sec1_bytes(key).map_err(|_| BAD)?;
                let s = p256::ecdsa::Signature::from_der(sig).map_err(|_| BAD)?;
                k.verify_prehash(&hash, &s).map_err(|_| BAD)
            }
            (EC_KEY, Some(P384)) if !rsa => {
                let k = p384::ecdsa::VerifyingKey::from_sec1_bytes(key).map_err(|_| BAD)?;
                let s = p384::ecdsa::Signature::from_der(sig).map_err(|_| BAD)?;
                k.verify_prehash(&hash, &s).map_err(|_| BAD)
            }
            (RSA_KEY, _) if rsa => {
                use rsa::pkcs8::DecodePublicKey;
                let k = rsa::PublicKey::from_public_key_der(&issuer.spki()?).map_err(|_| BAD)?;
                let s = rsa::pkcs1v15::Signature::try_from(sig).map_err(|_| BAD)?;
                rsa::pkcs1v15::VerifyingKey::<Sha256>::new(k)
                    .verify_prehash(&hash, &s)
                    .map_err(|_| BAD)
            }
            _ => Err(BAD),
        }
    }
}
fn curve(a: &x509_cert::AlgorithmIdentifier) -> Option<ObjectIdentifier> {
    a.parameters.as_ref()?.decode_as().ok()
}

/// SHA-256 of a public key structure, for pinning.
pub fn pin(spki: &[u8]) -> [u8; 32] {
    Sha256::digest(spki).into()
}

/// Leaf first, root last. Every certificate is valid now and signed by
/// the next, every issuer is a CA, and the root's key is pinned.
pub fn check_path(chain: &[Cert], roots: &[[u8; 32]], now_ms: u64) -> Result<()> {
    let root = chain.last().ok_or(BAD)?;
    if !roots.contains(&pin(&root.spki()?)) {
        return Err(Error::Attest(
            "the certificate chain ends in an unknown root",
        ));
    }
    if chain.iter().any(|c| !c.valid_at(now_ms)) {
        return Err(Error::Attest("a certificate has expired"));
    }
    for (c, issuer) in chain.iter().zip(chain.iter().skip(1)) {
        if !issuer.may_issue() {
            return Err(BAD);
        }
        c.signed_by(issuer)?;
    }
    Ok(())
}
