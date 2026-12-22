//! The wallet file.
//!
//! One JSON object: a readable header and one sealed box. The box holds the
//! 32-byte recovery secret followed by the wallet state. The header (format,
//! network, address, key-stretching settings) is bound to the box, so changing
//! any of it makes the file unreadable instead of quietly different.
//!
//! Password -> Argon2id (64 MiB, 3 rounds) -> XChaCha20-Poly1305 key. Every
//! save uses a new random 24-byte nonce.
use crate::error::{Result, WalletError};
use crate::words::{random, Secret};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

pub const FORMAT: u32 = 1;
pub const MIN_PASSWORD_CHARS: usize = 8;
const MAX_PASSWORD_BYTES: usize = 4096;
const M_KIB: u32 = 64 * 1024;
const T: u32 = 3;
const P: u32 = 1;
/// A file may ask for more work than we would, but not for all the memory.
const MAX_M_KIB: u32 = 256 * 1024;
const MAX_T: u32 = 10;
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose { Wallet, Backup }
impl Purpose {
    fn tag(self) -> &'static str { match self { Self::Wallet => "wallet", Self::Backup => "backup" } }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
struct Kdf { name: String, m_kib: u32, t: u32, p: u32, salt: String }

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
struct Header {
    bhram_wallet: u32,
    kind: String,
    network: String,
    address: String,
    created_ms: u64,
    kdf: Kdf,
    cipher: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File { #[serde(flatten)] header: serde_json::Value, nonce: String, sealed: String }

/// An unlocked file: the derived key and the header it belongs to.
pub struct Vault { header: Header, key: Zeroizing<[u8; 32]> }

/// What a locked file may show without the password.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Label { pub network: String, pub address: String, pub created_ms: u64, pub is_backup: bool }

fn password_bytes(password: &str) -> Zeroizing<Vec<u8>> {
    // The same typed password can arrive in different Unicode forms on a
    // Mac and a PC.
    let mut out = Zeroizing::new(Vec::with_capacity(password.len().saturating_mul(4)));
    let mut buf = [0u8; 4];
    for c in password.nfkc() { out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()); }
    out
}

pub fn check_new_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(WalletError::PasswordTooShort { min: MIN_PASSWORD_CHARS });
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(WalletError::NotAllowed("the password is too long".into()));
    }
    Ok(())
}

fn stretch(password: &str, k: &Kdf) -> Result<Zeroizing<[u8; 32]>> {
    let bad = WalletError::BadFile("unknown key settings");
    if k.name != "argon2id" || k.p != P || !(M_KIB..=MAX_M_KIB).contains(&k.m_kib)
        || !(T..=MAX_T).contains(&k.t) || password.len() > MAX_PASSWORD_BYTES {
        return Err(bad);
    }
    let salt = hex::decode(&k.salt).map_err(|_| bad.clone())?;
    if salt.len() != 16 { return Err(bad); }
    let params = Params::new(k.m_kib, k.t, k.p, Some(32)).map_err(|_| bad.clone())?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(&password_bytes(password), &salt, key.as_mut())
        .map_err(|_| WalletError::Internal("key stretching (is 64 MiB of memory free?)"))?;
    Ok(key)
}

fn parse(bytes: &[u8]) -> Result<(Header, Vec<u8>, Vec<u8>)> {
    if bytes.len() > MAX_FILE_BYTES { return Err(WalletError::BadFile("too large")); }
    let mut v: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| WalletError::BadFile("not readable"))?;
    let o = v.as_object_mut().ok_or(WalletError::BadFile("not readable"))?;
    // Say "newer version" before complaining about fields we do not know.
    match o.get("bhram_wallet").and_then(serde_json::Value::as_u64) {
        Some(n) if n == u64::from(FORMAT) => {}
        Some(n) if n > u64::from(FORMAT) =>
            return Err(WalletError::NewerFormat(u32::try_from(n).unwrap_or(u32::MAX))),
        _ => return Err(WalletError::BadFile("no format number")),
    }
    let mut take = |name: &str| -> Result<Vec<u8>> {
        let s = o.remove(name).ok_or(WalletError::BadFile("incomplete"))?;
        hex::decode(s.as_str().unwrap_or("?")).map_err(|_| WalletError::BadFile("incomplete"))
    };
    let (nonce, sealed) = (take("nonce")?, take("sealed")?);
    if nonce.len() != 24 { return Err(WalletError::BadFile("incomplete")); }
    let header: Header = serde_json::from_value(v).map_err(|_| WalletError::BadFile("bad header"))?;
    if header.cipher != "xchacha20poly1305" || !matches!(header.kind.as_str(), "wallet" | "backup") {
        return Err(WalletError::BadFile("unknown kind"));
    }
    Ok((header, nonce, sealed))
}

fn bound(header: &Header) -> Result<Vec<u8>> {
    serde_json::to_vec(&("bhram-wallet-file", header)).map_err(|_| WalletError::Internal("header"))
}

pub fn label(bytes: &[u8]) -> Result<Label> {
    let (h, _, _) = parse(bytes)?;
    Ok(Label { is_backup: h.kind == "backup", network: h.network, address: h.address,
        created_ms: h.created_ms })
}

/// A sealed box opened with a password.
pub struct Opened { pub vault: Vault, pub secret: Secret, pub state: Zeroizing<Vec<u8>> }

impl Vault {
    pub fn create(password: &str, network: &str, address: &str, created_ms: u64) -> Result<Self> {
        Self::create_for(Purpose::Wallet, password, network, address, created_ms)
    }

    pub fn create_for(purpose: Purpose, password: &str, network: &str, address: &str,
        created_ms: u64) -> Result<Self> {
        check_new_password(password)?;
        let kdf = Kdf { name: "argon2id".into(), m_kib: M_KIB, t: T, p: P,
            salt: hex::encode(random::<16>()?) };
        let key = stretch(password, &kdf)?;
        Ok(Self { key, header: Header { bhram_wallet: FORMAT, kind: purpose.tag().into(),
            network: network.into(), address: address.into(), created_ms, kdf,
            cipher: "xchacha20poly1305".into() } })
    }

    pub fn open(bytes: &[u8], password: &str) -> Result<Opened> {
        let (header, _, _) = parse(bytes)?;
        let key = stretch(password, &header.kdf)?;
        Self { header, key }.reopen(bytes)
    }

    /// Open a newer copy of the same file with the key already in memory.
    /// Fails if the password was changed in the meantime.
    pub fn reopen(self, bytes: &[u8]) -> Result<Opened> {
        let (secret, state) = self.unseal(bytes)?;
        Ok(Opened { vault: self, secret, state })
    }

    pub fn unseal(&self, bytes: &[u8]) -> Result<(Secret, Zeroizing<Vec<u8>>)> {
        let (header, nonce, sealed) = parse(bytes)?;
        let nonce = XNonce::try_from(nonce.as_slice()).map_err(|_| WalletError::BadFile("incomplete"))?;
        // A wrong password and a damaged box look the same from here.
        let plain = Zeroizing::new(XChaCha20Poly1305::new(&Key::from(*self.key))
            .decrypt(&nonce, Payload { msg: &sealed, aad: &bound(&header)? })
            .map_err(|_| WalletError::WrongPassword)?);
        let (secret, state) = plain.split_at_checked(32).ok_or(WalletError::BadFile("too short"))?;
        let mut s = Zeroizing::new([0u8; 32]);
        s.copy_from_slice(secret);
        Ok((Secret::from_bytes(*s), Zeroizing::new(state.to_vec())))
    }

    /// The bytes to store. Different every time.
    pub fn seal(&self, secret: &Secret, state: &[u8]) -> Result<Vec<u8>> {
        let mut plain = Zeroizing::new(Vec::with_capacity(state.len().saturating_add(32)));
        plain.extend_from_slice(secret.bytes());
        plain.extend_from_slice(state);
        let nonce = random::<24>()?;
        let sealed = XChaCha20Poly1305::new(&Key::from(*self.key))
            .encrypt(&XNonce::from(nonce), Payload { msg: &plain, aad: &bound(&self.header)? })
            .map_err(|_| WalletError::Internal("sealing"))?;
        let header = serde_json::to_value(&self.header).map_err(|_| WalletError::Internal("header"))?;
        let mut out = serde_json::to_vec(&File { header, nonce: hex::encode(nonce),
            sealed: hex::encode(sealed) }).map_err(|_| WalletError::Internal("file"))?;
        out.push(b'\n');
        Ok(out)
    }

    /// Asked again before showing the words or changing the password.
    pub fn check_password(&self, password: &str) -> Result<()> {
        let key = stretch(password, &self.header.kdf)?;
        if bool::from(key.ct_eq(self.key.as_ref())) { Ok(()) } else { Err(WalletError::WrongPassword) }
    }

    pub fn network(&self) -> &str { &self.header.network }
    pub fn address(&self) -> &str { &self.header.address }
    pub fn created_ms(&self) -> u64 { self.header.created_ms }
}

/// Wrong-password counter, stored next to the file. It slows down someone
/// at the keyboard; someone who copied the file is slowed by Argon2id only.
#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct Guard { pub failures: u32, pub last_ms: u64 }

impl Guard {
    pub fn from_bytes(b: Option<&[u8]>) -> Self {
        match b {
            None => Self::default(),
            // An unreadable counter must not become a free pass.
            Some(b) => serde_json::from_slice(b).unwrap_or(Self { failures: 8, last_ms: 0 }),
        }
    }
    pub fn to_bytes(self) -> Vec<u8> {
        format!("{{\"failures\":{},\"last_ms\":{}}}", self.failures, self.last_ms).into_bytes()
    }
    /// 0 for the first three mistakes, then 5 s doubling up to an hour.
    pub fn delay_ms(self) -> u64 {
        match self.failures.checked_sub(3) {
            None => 0,
            Some(n) => 5_000u64.saturating_mul(1u64 << n.min(10)).min(3_600_000),
        }
    }
    pub fn check(self, now_ms: u64) -> Result<()> {
        let delay = self.delay_ms();
        // A clock set back does not shorten the wait, or stretch it past
        // one full delay.
        let waited = now_ms.saturating_sub(self.last_ms);
        if waited >= delay { return Ok(()); }
        Err(WalletError::TryLater { wait_seconds: delay.saturating_sub(waited).div_ceil(1000) })
    }
    pub fn failed(self, now_ms: u64) -> Self {
        Self { failures: self.failures.saturating_add(1), last_ms: now_ms }
    }
}

/// A box for data that stays on this device: nonce, then XChaCha20-Poly1305.
/// `about` is bound to it.
pub fn seal_local(key: &[u8; 32], about: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    let nonce = random::<24>()?;
    let mut out = nonce.to_vec();
    out.extend(XChaCha20Poly1305::new(&Key::from(*key)).encrypt(&XNonce::from(nonce), Payload { msg: plain, aad: about })
        .map_err(|_| WalletError::Internal("sealing"))?);
    Ok(out)
}
pub fn open_local(key: &[u8; 32], about: &[u8], bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (nonce, sealed) = bytes.split_at_checked(24)?;
    XChaCha20Poly1305::new(&Key::from(*key)).decrypt(&XNonce::try_from(nonce).ok()?, Payload { msg: sealed, aad: about })
        .ok().map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PW: &str = "correct horse";

    fn sample() -> (Secret, Vec<u8>) {
        let s = Secret::generate().unwrap();
        let v = Vault::create(PW, "net", "addr", 7).unwrap();
        let f = v.seal(&s, b"{\"a\":1}").unwrap();
        (s, f)
    }

    #[test]
    fn opens_with_the_password_only() {
        let (s, f) = sample();
        let o = Vault::open(&f, PW).unwrap();
        assert_eq!((o.secret.bytes(), o.state.as_slice()), (s.bytes(), &b"{\"a\":1}"[..]));
        assert_eq!(Vault::open(&f, "correct hors").err(), Some(WalletError::WrongPassword));
        assert!(o.vault.check_password(PW).is_ok());
        assert_eq!(o.vault.check_password("no").err(), Some(WalletError::WrongPassword));
        assert_eq!(label(&f).unwrap().address, "addr");
        let text = String::from_utf8(f).unwrap();
        assert!(text.contains("\"m_kib\":65536") && text.contains("\"t\":3"));
        assert!(!text.contains(&hex::encode(s.bytes())));
    }

    #[test]
    fn every_header_change_is_noticed() {
        let (_, f) = sample();
        let text = String::from_utf8(f).unwrap();
        for (a, b) in [("\"net\"", "\"nex\""), ("\"addr\"", "\"addx\""), ("\"wallet\"", "\"backup\""),
            ("\"created_ms\":7", "\"created_ms\":8"), ("\"t\":3", "\"t\":4")] {
            assert!(text.contains(a), "{a}");
            assert!(Vault::open(text.replacen(a, b, 1).as_bytes(), PW).is_err(), "{a}");
        }
    }

    #[test]
    fn damaged_and_hostile_files_are_refused_not_fatal() {
        let (_, f) = sample();
        let text = String::from_utf8(f.clone()).unwrap();
        for bad in ["", "{}", "[]", "null", "{\"bhram_wallet\":1}", "{\"bhram_wallet\":-1}"] {
            assert!(label(bad.as_bytes()).is_err());
        }
        assert_eq!(label(b"{\"bhram_wallet\":9}").err(), Some(WalletError::NewerFormat(9)));
        assert!(label(&f[..f.len() / 2]).is_err());
        assert!(label(text.replacen("{", "{\"extra\":1,", 1).as_bytes()).is_err());
        // A file cannot ask for weak or absurd key stretching.
        for m in ["8", "4294967295"] {
            let t = text.replace("\"m_kib\":65536", &format!("\"m_kib\":{m}"));
            assert!(matches!(Vault::open(t.as_bytes(), PW), Err(WalletError::BadFile(_))));
        }
    }

    #[test]
    fn saves_never_repeat_and_unicode_forms_match() {
        let s = Secret::generate().unwrap();
        let v = Vault::create("caf\u{e9} cafe", "n", "a", 0).unwrap();
        let (a, b) = (v.seal(&s, b"x").unwrap(), v.seal(&s, b"x").unwrap());
        assert_ne!(a, b);
        assert!(Vault::open(&a, "cafe\u{301} cafe").is_ok());
        assert_eq!(Vault::create("short", "n", "a", 0).err(),
            Some(WalletError::PasswordTooShort { min: 8 }));
    }

    #[test]
    fn delay_grows_and_ignores_clock_tricks() {
        let mut g = Guard::default();
        for _ in 0..3 { assert!(g.check(1_000).is_ok()); g = g.failed(1_000); }
        assert_eq!(g.check(1_000).err(), Some(WalletError::TryLater { wait_seconds: 5 }));
        assert!(g.check(6_000).is_ok());
        let g = g.failed(6_000);
        assert_eq!(g.check(0).err(), Some(WalletError::TryLater { wait_seconds: 10 }));
        assert_eq!(Guard { failures: u32::MAX, last_ms: 0 }.delay_ms(), 3_600_000);
        assert_eq!(Guard::from_bytes(Some(&g.to_bytes())), g);
        assert!(Guard::from_bytes(Some(b"junk")).check(0).is_err());
    }
}
