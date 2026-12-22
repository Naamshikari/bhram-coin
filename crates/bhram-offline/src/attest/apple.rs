//! Apple App Attest, following Apple's published steps for the server
//! side ("Validating apps that connect to your server").
//!
//! App Attest speaks for the app and for its own key. Hops are signed by
//! a second key, made by the app in the Secure Enclave; the app puts it
//! into the attested data. So the chain of trust is: Apple says this is
//! the genuine app on a genuine device, the app says this key is in the
//! enclave. That key may be ML-DSA-65 (preferred, iOS 26 and later) or
//! P-256; Apple's own certificates are elliptic-curve either way.

use super::x509::{check_path, Cert};
use crate::error::{Error, Result};
use crate::types::ChipKey;
use bhram_core::Encode as _;
use der::asn1::{ContextSpecific, OctetString};
use der::Decode;
use sha2::{Digest, Sha256};

/// "Apple App Attestation Root CA", from Apple's certificate authority
/// page. SHA-256 of its public key.
const ROOT_PEM: &str = include_str!("roots/apple-app-attestation-root.pem");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleApp {
    /// `TEAMID.bundle.id`
    pub app_id: String,
    /// Accept keys of development builds. Never in a release.
    pub development: bool,
}

fn bad(why: &'static str) -> Error {
    Error::Attest(why)
}

struct Object<'a> {
    auth: &'a [u8],
    certs: Vec<&'a [u8]>,
}
fn parse(bytes: &[u8]) -> Result<Object<'_>> {
    let e = |_| bad("not an App Attest object");
    let mut d = minicbor::Decoder::new(bytes);
    let (mut auth, mut certs, mut fmt) = (None, Vec::new(), false);
    let n = d.map().map_err(e)?.filter(|n| *n == 3);
    for _ in 0..n.ok_or(bad("not an App Attest object"))? {
        match d.str().map_err(e)? {
            "fmt" => fmt = d.str().map_err(e)? == "apple-appattest",
            "authData" => auth = Some(d.bytes().map_err(e)?),
            "attStmt" => {
                for _ in 0..d.map().map_err(e)?.filter(|n| *n <= 4).unwrap_or(0) {
                    if d.str().map_err(e)? == "x5c" {
                        certs.clear();
                        for _ in 0..d.array().map_err(e)?.filter(|n| *n <= 4).unwrap_or(0) {
                            certs.push(d.bytes().map_err(e)?);
                        }
                    } else {
                        d.skip().map_err(e)?;
                    }
                }
            }
            _ => return Err(bad("not an App Attest object")),
        }
    }
    if !fmt || d.position() != bytes.len() || certs.len() != 2 {
        return Err(bad("not an App Attest object"));
    }
    Ok(Object {
        auth: auth.ok_or(bad("not an App Attest object"))?,
        certs,
    })
}

impl AppleApp {
    /// Returns the attested App Attest key (uncompressed point).
    pub fn verify(
        &self,
        attestation: &[u8],
        client_data_hash: &[u8; 32],
        now_ms: u64,
    ) -> Result<Vec<u8>> {
        let o = parse(attestation)?;
        // 1. Chain to the pinned root, which the object does not carry.
        let mut chain = Vec::new();
        for c in &o.certs {
            chain.push(Cert::parse(c)?);
        }
        let root = root()?;
        let pin = super::x509::pin(&root.spki()?);
        chain.push(root);
        check_path(&chain, &[pin], now_ms)?;
        let leaf = chain.first().ok_or(bad("no certificate"))?;
        // 2 to 4. The certificate was made for exactly this data.
        let nonce: [u8; 32] = Sha256::new()
            .chain_update(o.auth)
            .chain_update(client_data_hash)
            .finalize()
            .into();
        let ext = leaf
            .extension("1.2.840.113635.100.8.2")
            .ok_or(bad("no nonce in the certificate"))?;
        let inner = Vec::<ContextSpecific<OctetString>>::from_der(ext.as_bytes())
            .map_err(|_| bad("no nonce in the certificate"))?;
        let got = match inner.as_slice() {
            [one] if one.tag_number.value() == 1 => one.value.as_bytes(),
            _ => return Err(bad("no nonce in the certificate")),
        };
        if got != nonce {
            return Err(bad("evidence was made for something else"));
        }
        // 5 to 9. Authenticator data.
        let key = leaf.key_bytes()?;
        let key_id: [u8; 32] = Sha256::digest(key).into();
        let mut r = bhram_core::Reader::new(o.auth);
        let app: [u8; 32] = r.array()?;
        let _flags = r.u8()?;
        let counter: [u8; 4] = r.array()?;
        let aaguid: [u8; 16] = r.array()?;
        let id_len: [u8; 2] = r.array()?;
        let id = r.take(usize::from(u16::from_be_bytes(id_len)))?;
        if app != <[u8; 32]>::from(Sha256::digest(self.app_id.as_bytes())) {
            return Err(bad("evidence is about another app"));
        }
        if counter != [0; 4] {
            return Err(bad("the key was used before"));
        }
        let production = aaguid == *b"appattest\0\0\0\0\0\0\0";
        let development =
            aaguid == *b"appattestdevelop" && self.development && cfg!(feature = "testnet");
        if !production && !development {
            return Err(bad("evidence from a development build"));
        }
        if id != key_id || !leaf.is_p256() {
            return Err(bad("evidence is about another key"));
        }
        Ok(key.to_vec())
    }

    pub fn check(
        &self,
        attestation: &[u8],
        enclave_key: &ChipKey,
        challenge: &[u8; 32],
        now_ms: u64,
    ) -> Result<ChipKey> {
        self.verify(attestation, &client_data(challenge, enclave_key), now_ms)?;
        Ok(enclave_key.clone())
    }
}
/// What the app passes to `attestKey` as `clientDataHash`.
pub fn client_data(challenge: &[u8; 32], enclave_key: &ChipKey) -> [u8; 32] {
    Sha256::new()
        .chain_update(challenge)
        .chain_update(enclave_key.to_bytes())
        .finalize()
        .into()
}

fn root() -> Result<Cert> {
    let (_, der) = der::pem::decode_vec(ROOT_PEM.as_bytes()).map_err(|_| bad("bad root"))?;
    Cert::parse(&der)
}
