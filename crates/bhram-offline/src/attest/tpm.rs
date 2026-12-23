//! TPM 2.0: evidence that a computer has 32 bytes in its security chip
//! that an older copy of the disk does not bring back.
//!
//! The chip's own statement is a `TPMS_ATTEST` of type
//! `TPM_ST_ATTEST_NV`, made by `TPM2_NV_Certify` over a whole NV index and
//! signed by an attestation key (AK). Such a key signs nothing that looks
//! like a statement of the chip and is not one. That it sits in a real
//! chip, and whose, stands in its certificate: extended key usage
//! `tcg-kp-AIKCertificate` and the maker's four letters. On Windows
//! Microsoft's service issues these; the root and the makers a network
//! accepts are in its genesis file.
//!
//! What this keeps out: an emulated TPM, as virtual machines have, whose
//! memory goes back with the machine's snapshot. No maker in the list
//! makes those, and `MSFT` (Hyper-V) must never be put there.
//!
//! Structures: TPM 2.0 Library, Part 2. Certificates: TCG Credential
//! Profile for TPM Family 2.0, section 3.2.

use super::x509::{check_path, Cert};
use crate::error::{Error, Result};
use bhram_core::encoding::{put_bytes, put_length};
use bhram_core::{CoreError, Decode, Encode, Reader};
use der::asn1::ObjectIdentifier;
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{ExtendedKeyUsage, SubjectAltName};

/// `TPM_GENERATED_VALUE`, "\xffTCG".
const MAGIC: u32 = 0xff54_4347;
const ST_ATTEST_NV: u16 = 0x8014;
const ALG_SHA256: u16 = 0x000b;
const ALG_RSASSA: u16 = 0x0014;
const ALG_ECDSA: u16 = 0x0018;
const AIK_CERTIFICATE: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.23.133.8.3");
const TPM_MANUFACTURER: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.23.133.2.1");

/// Bytes the index must hold: the running hash of a journal.
pub const INDEX_BYTES: u16 = 32;
/// `TPMA_NV`: which kind of index (0: plain), and two bits of an index
/// that lives in memory and forgets, at a power cut or at every start.
const NV_TYPE: u32 = 0xf0;
const NV_ORDERLY: u32 = 1 << 26;
const NV_CLEAR_STCLEAR: u32 = 1 << 27;
const NV_WRITTEN: u32 = 1 << 29;

fn bad(why: &'static str) -> Error {
    Error::Attest(why)
}
const SHAPE: Error = Error::Attest("not a statement of a TPM");

/// Big-endian, as the TPM writes.
struct Tpm<'a>(Reader<'a>);
impl<'a> Tpm<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self(Reader::new(b))
    }
    fn u16(&mut self) -> Result<u16> {
        self.0.array().map(u16::from_be_bytes).map_err(|_| SHAPE)
    }
    fn u32(&mut self) -> Result<u32> {
        self.0.array().map(u32::from_be_bytes).map_err(|_| SHAPE)
    }
    fn skip(&mut self, n: usize) -> Result<()> {
        self.0.take(n).map(|_| ()).map_err(|_| SHAPE)
    }
    /// A `TPM2B`: length and bytes.
    fn sized(&mut self) -> Result<&'a [u8]> {
        let n = self.u16()?;
        self.0.take(usize::from(n)).map_err(|_| SHAPE)
    }
    fn end(&self) -> Result<()> {
        if self.0.remaining() == 0 {
            Ok(())
        } else {
            Err(SHAPE)
        }
    }
}

/// The head of a `TPMS_ATTEST`, and the part that depends on its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attest<'a> {
    pub kind: u16,
    /// What the asker wanted signed along.
    pub extra: &'a [u8],
    pub attested: &'a [u8],
}
impl<'a> Attest<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut r = Tpm::new(bytes);
        if r.u32()? != MAGIC {
            return Err(SHAPE);
        }
        let kind = r.u16()?;
        let _signer = r.sized()?;
        let extra = r.sized()?;
        // Clock, two restart counters, a flag, firmware version.
        r.skip(8 + 4 + 4 + 1 + 8)?;
        let attested = r.0.take(r.0.remaining()).map_err(|_| SHAPE)?;
        Ok(Self {
            kind,
            extra,
            attested,
        })
    }
}

/// What a computer sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TpmEvidence {
    /// The AK's certificate, then its issuers up to the root.
    pub chain: Vec<Vec<u8>>,
    /// `TPMS_NV_PUBLIC` of the index.
    pub index: Vec<u8>,
    /// `TPMS_ATTEST` from `TPM2_NV_Certify` over all of it, with the
    /// challenge as qualifying data.
    pub attest: Vec<u8>,
    /// `TPMT_SIGNATURE` over that.
    pub signature: Vec<u8>,
}
const MAX_CERT: usize = 4 * 1024;
const MAX_PART: usize = 1024;
impl Encode for TpmEvidence {
    fn encode(&self, o: &mut Vec<u8>) {
        put_length(o, self.chain.len());
        for part in self
            .chain
            .iter()
            .chain([&self.index, &self.attest, &self.signature])
        {
            put_bytes(o, part);
        }
    }
}
impl Decode for TpmEvidence {
    const MAX_BYTES: usize = 4 + super::MAX_CERTS * (4 + MAX_CERT) + 3 * (4 + MAX_PART);
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let what = "TPM evidence";
        let mut chain = Vec::new();
        for _ in 0..r.length(super::MAX_CERTS, what)? {
            chain.push(r.bytes(MAX_CERT, what)?);
        }
        Ok(Self {
            chain,
            index: r.bytes(MAX_PART, what)?,
            attest: r.bytes(MAX_PART, what)?,
            signature: r.bytes(MAX_PART, what)?,
        })
    }
}

/// Whose chips a network accepts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TpmMakers {
    /// SHA-256 of the public keys of the roots that vouch for AKs.
    pub roots: BTreeSet<[u8; 32]>,
    /// Vendor ids from TCG's registry, `INTC` for instance.
    pub makers: BTreeSet<[u8; 4]>,
}
impl Encode for TpmMakers {
    fn encode(&self, o: &mut Vec<u8>) {
        put_length(o, self.roots.len());
        self.roots.iter().for_each(|x| o.extend_from_slice(x));
        put_length(o, self.makers.len());
        self.makers.iter().for_each(|x| o.extend_from_slice(x));
    }
}
impl Decode for TpmMakers {
    const MAX_BYTES: usize = 8 + 16 * 32 + 64 * 4;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let mut roots = Vec::new();
        for _ in 0..r.length(16, "roots")? {
            roots.push(r.array()?);
        }
        super::ascending(&roots)?;
        let mut makers = Vec::new();
        for _ in 0..r.length(64, "makers")? {
            makers.push(r.array()?);
        }
        super::ascending(&makers)?;
        Ok(Self {
            roots: roots.into_iter().collect(),
            makers: makers.into_iter().collect(),
        })
    }
}

impl TpmMakers {
    /// The evidence shows a plain, lasting index of [`INDEX_BYTES`] in a
    /// chip of a listed maker, and was made for `challenge`.
    pub fn check(&self, e: &TpmEvidence, challenge: &[u8; 32], now_ms: u64) -> Result<()> {
        let ak = self.attestation_key(&e.chain, now_ms)?;
        let a = said_by(&ak, &e.attest, &e.signature)?;
        if a.extra != challenge {
            return Err(bad("evidence was made for something else"));
        }
        if a.kind != ST_ATTEST_NV {
            return Err(bad("the TPM's statement is not about an NV index"));
        }
        let mut r = Tpm::new(a.attested);
        let name = r.sized()?;
        let offset = r.u16()?;
        let contents = r.sized()?;
        r.end()?;
        // A name is the hash of the index's public description.
        let expected = [&ALG_SHA256.to_be_bytes()[..], &Sha256::digest(&e.index)].concat();
        if name != expected {
            return Err(bad("the TPM's statement is about another index"));
        }
        let mut r = Tpm::new(&e.index);
        let _handle = r.u32()?;
        let hash = r.u16()?;
        let attributes = r.u32()?;
        let _policy = r.sized()?;
        let size = r.u16()?;
        r.end()?;
        let lasting = attributes & (NV_ORDERLY | NV_CLEAR_STCLEAR) == 0;
        if hash != ALG_SHA256
            || size != INDEX_BYTES
            || attributes & NV_TYPE != 0
            || attributes & NV_WRITTEN == 0
            || !lasting
            || offset != 0
            || contents.len() != usize::from(INDEX_BYTES)
        {
            return Err(bad("this NV index cannot guard a journal"));
        }
        Ok(())
    }

    /// The certificate says: a restricted signing key in a chip of a
    /// listed maker.
    pub fn attestation_key(&self, chain: &[Vec<u8>], now_ms: u64) -> Result<Cert> {
        if chain.len() < 2 || chain.len() > super::MAX_CERTS {
            return Err(bad("certificate chain refused"));
        }
        let mut certs = chain
            .iter()
            .map(|c| Cert::parse(c))
            .collect::<Result<Vec<_>>>()?;
        let roots: Vec<_> = self.roots.iter().copied().collect();
        check_path(&certs, &roots, now_ms)?;
        let leaf = certs.swap_remove(0);
        let t = leaf.inner.tbs_certificate();
        let usage = match t.get_extension::<ExtendedKeyUsage>() {
            Ok(Some((_, u))) => u.0.contains(&AIK_CERTIFICATE),
            _ => false,
        };
        if !usage {
            return Err(bad("not the certificate of a TPM's attestation key"));
        }
        if !maker(&leaf)?.is_some_and(|m| self.makers.contains(&m)) {
            return Err(bad("no TPM of a maker this network accepts"));
        }
        Ok(leaf)
    }
}

/// The maker in the certificate's alternative name, `id:` and four bytes
/// in hex; exactly one.
fn maker(c: &Cert) -> Result<Option<[u8; 4]>> {
    let Ok(Some((_, names))) = c.inner.tbs_certificate().get_extension::<SubjectAltName>() else {
        return Ok(None);
    };
    let mut found = Vec::new();
    for n in &names.0 {
        let GeneralName::DirectoryName(d) = n else {
            continue;
        };
        for a in d.iter().filter(|a| a.oid == TPM_MANUFACTURER) {
            found.push(a.value.value().to_vec());
        }
    }
    let [one] = found.as_slice() else {
        return Ok(None);
    };
    let text = std::str::from_utf8(one).map_err(|_| SHAPE)?;
    let hex = text.strip_prefix("id:").ok_or(SHAPE)?;
    let id = u32::from_str_radix(hex, 16).map_err(|_| SHAPE)?;
    Ok((hex.len() == 8).then_some(id.to_be_bytes()))
}

/// The statement, if `ak` signed it. SHA-256 only: Windows Hello's own
/// statements are signed over SHA-1 and are refused.
pub fn said_by<'a>(ak: &Cert, attest: &'a [u8], signature: &[u8]) -> Result<Attest<'a>> {
    let wrong = || bad("the TPM's statement is not signed by its key");
    let mut r = Tpm::new(signature);
    let (algorithm, hash) = (r.u16()?, r.u16()?);
    if hash != ALG_SHA256 {
        return Err(bad("the TPM's statement is not signed over SHA-256"));
    }
    let digest = Sha256::digest(attest);
    match algorithm {
        ALG_RSASSA => {
            use rsa::pkcs8::DecodePublicKey;
            let sig = r.sized()?;
            r.end()?;
            let k = rsa::RsaPublicKey::from_public_key_der(&ak.spki()?).map_err(|_| wrong())?;
            let s = rsa::pkcs1v15::Signature::try_from(sig).map_err(|_| wrong())?;
            rsa::pkcs1v15::VerifyingKey::<Sha256>::new(k)
                .verify_prehash(&digest, &s)
                .map_err(|_| wrong())?;
        }
        ALG_ECDSA if ak.is_p256() => {
            let (x, y) = (r.sized()?, r.sized()?);
            r.end()?;
            let k = p256::ecdsa::VerifyingKey::from_sec1_bytes(ak.key_bytes()?)
                .map_err(|_| wrong())?;
            let s = p256::ecdsa::Signature::from_scalars(wide(x)?, wide(y)?)
                .map_err(|_| wrong())?;
            k.verify_prehash(&digest, &s).map_err(|_| wrong())?;
        }
        _ => return Err(bad("the TPM's statement has an unknown signature")),
    }
    Attest::parse(attest)
}
/// Some TPMs leave out leading zeros.
fn wide(x: &[u8]) -> Result<[u8; 32]> {
    let mut o = [0u8; 32];
    let at = 32usize.checked_sub(x.len()).ok_or(SHAPE)?;
    o.get_mut(at..).ok_or(SHAPE)?.copy_from_slice(x);
    Ok(o)
}
